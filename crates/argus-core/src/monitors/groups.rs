//! Groups of a monitor's readings arranged by hand. A monitor that has none
//! groups its readings by device as it draws them; one that has shows what
//! they hold, in their order, whichever devices that mixes. `metrics` keeps
//! naming every reading shown, for versions that know no groups.
use serde::{Deserialize, Serialize};

use super::{Rate, Reading};

/// Readings shown together.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MonitorGroup {
    /// What its settings are kept under (`DesktopMonitor::graphs` and the
    /// like): that of the device it was at first, or one of its own.
    pub id: String,
    #[serde(deserialize_with = "lenient_items")]
    pub readings: Vec<Reading>,
}

impl MonitorGroup {
    pub fn new(id: impl Into<String>, readings: Vec<Reading>) -> Self {
        Self {
            id: id.into(),
            readings,
        }
    }
}

/// A group's readings as saved: ones this version does not know go.
fn lenient_items<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<Reading>, D::Error> {
    let saved = serde_json::Value::deserialize(d)?;
    let texts = saved.as_array().into_iter().flatten();
    Ok(texts
        .filter_map(|text| Reading::parse(text.as_str()?))
        .collect())
}

/// `readings` whole, each once, in their order: what `metrics` holds.
pub fn whole_readings(readings: impl IntoIterator<Item = Reading>) -> Vec<Reading> {
    let mut whole = Vec::new();
    for reading in readings {
        let reading = reading.whole();
        if !whole.contains(&reading) {
            whole.push(reading);
        }
    }
    whole
}

/// What `groups` show, or `metrics` where nothing was grouped by hand.
pub fn shown_readings(metrics: &[Reading], groups: &[MonitorGroup]) -> Vec<Reading> {
    if groups.is_empty() {
        return metrics.to_vec();
    }
    groups
        .iter()
        .flat_map(|group| group.readings.iter().cloned())
        .collect()
}

/// An id no group of `groups` has: `wanted`, or it after a number, which no
/// device's has before it.
pub fn free_id(groups: &[MonitorGroup], wanted: &str) -> String {
    let taken = |id: &str| groups.iter().any(|group| group.id == id);
    if !wanted.is_empty() && !taken(wanted) {
        return wanted.to_owned();
    }
    let wanted = numbered(wanted).unwrap_or(wanted);
    (2..)
        .map(|number| format!("{number}:{wanted}"))
        .find(|id| !taken(id))
        .unwrap_or_default()
}

/// What follows the number of an id that `free_id` made; none for a
/// device's.
pub fn numbered(id: &str) -> Option<&str> {
    let (number, rest) = id.split_once(':')?;
    (!number.is_empty() && number.bytes().all(|digit| digit.is_ascii_digit())).then_some(rest)
}

/// `groups` with every reading at most once (a pair of rates whole or in its
/// halves), without the empty ones, each under an id of its own; the two
/// rates of a pair next to each other in one group are the pair, but for a
/// pair the other way round, which stays in its halves until
/// `MonitorGroup`'s owner turns it (`joined`).
pub fn tidy(groups: Vec<MonitorGroup>) -> Vec<MonitorGroup> {
    let mut seen: Vec<Reading> = Vec::new();
    let mut kept: Vec<MonitorGroup> = Vec::new();
    for group in groups {
        let mut readings: Vec<Reading> = Vec::new();
        for reading in group.readings {
            let halves = reading.halves();
            if halves.iter().any(|half| seen.contains(half)) {
                continue;
            }
            seen.extend(halves);
            let pair = readings.last().is_some_and(|last| {
                last.rate == Some(Rate::In)
                    && reading.rate == Some(Rate::Out)
                    && last.whole() == reading.whole()
            });
            if pair {
                readings.pop();
                readings.push(reading.whole());
            } else {
                readings.push(reading);
            }
        }
        if !readings.is_empty() {
            let id = free_id(&kept, &group.id);
            kept.push(MonitorGroup { id, readings });
        }
    }
    kept
}

/// `groups` once the monitor shows `metrics` and nothing else: what it no
/// longer shows goes, and what is new goes to the last group with nothing
/// but its device in it, after the others, or into one of its own at the
/// end.
pub fn regrouped(groups: &[MonitorGroup], metrics: &[Reading]) -> Vec<MonitorGroup> {
    if groups.is_empty() {
        return Vec::new();
    }
    let mut kept = groups
        .iter()
        .map(|group| MonitorGroup {
            id: group.id.clone(),
            readings: group
                .readings
                .iter()
                .filter(|reading| metrics.contains(&reading.whole()))
                .cloned()
                .collect(),
        })
        .filter(|group| !group.readings.is_empty())
        .collect::<Vec<_>>();
    for reading in metrics {
        let there = |group: &MonitorGroup| group.readings.iter().any(|of| of.whole() == *reading);
        if kept.iter().any(there) {
            continue;
        }
        let device = reading.device_key();
        let own = kept
            .iter_mut()
            .rev()
            .find(|group| group.readings.iter().all(|of| of.device_key() == device));
        match own {
            Some(group) => group.readings.push(reading.clone()),
            None => {
                let id = free_id(&kept, &device);
                kept.push(MonitorGroup::new(id, vec![reading.clone()]));
            }
        }
    }
    kept
}

/// `groups` as `metrics` has their readings in turn: the groups by the first
/// of their readings, and the readings in each. What `metrics` does not name
/// goes last.
pub fn in_order(groups: &[MonitorGroup], metrics: &[Reading]) -> Vec<MonitorGroup> {
    let rank = |reading: &Reading| {
        let whole = reading.whole();
        metrics.iter().position(|of| *of == whole)
    };
    let rank = |reading: &Reading| rank(reading).unwrap_or(usize::MAX);
    let mut groups = groups.to_vec();
    for group in &mut groups {
        group.readings.sort_by_key(rank);
    }
    groups.sort_by_key(|group| group.readings.first().map_or(usize::MAX, rank));
    groups
}

#[cfg(test)]
mod tests {
    use super::{MonitorGroup, Reading, in_order, regrouped, shown_readings, tidy, whole_readings};

    fn readings(texts: &[&str]) -> Vec<Reading> {
        texts
            .iter()
            .map(|text| Reading::parse(text).unwrap())
            .collect()
    }

    fn group(id: &str, texts: &[&str]) -> MonitorGroup {
        MonitorGroup::new(id, readings(texts))
    }

    #[test]
    fn the_rates_of_a_pair_are_saved_apart_and_join_again() {
        for text in ["in:network", "out:disk@disk:a@b", "network@nic:Wi-Fi|WLAN"] {
            assert_eq!(Reading::parse(text).unwrap().text(), text);
        }
        assert!(Reading::parse("in:cpu").is_none());
        let apart = tidy(vec![
            group("network", &["in:network"]),
            group("network", &["cpu", "out:network"]),
        ]);
        assert_eq!(apart[1].id, "2:network");
        assert_eq!(
            whole_readings(shown_readings(&[], &apart)),
            readings(&["network", "cpu"])
        );
        let joined = tidy(vec![group("a", &["in:network", "out:network", "cpu"])]);
        assert_eq!(joined, [group("a", &["network", "cpu"])]);
        // The other way round, whoever keeps the pair turns it.
        let turned = [group("a", &["out:network", "in:network"])];
        assert_eq!(tidy(turned.to_vec()), turned);
    }

    #[test]
    fn a_reading_is_in_one_group_and_no_group_is_empty() {
        let tidied = tidy(vec![
            group("a", &["cpu", "cpu", "network"]),
            group("b", &["in:network", "cpu"]),
            group("a", &["gpu"]),
        ]);
        assert_eq!(
            tidied,
            [group("a", &["cpu", "network"]), group("2:a", &["gpu"])]
        );
    }

    #[test]
    fn readings_come_to_the_group_of_their_device_or_to_one_of_their_own() {
        let groups = [
            group("temperatures", &["cpuTemperature", "gpuTemperature"]),
            group("cpu", &["cpu"]),
            group("rates", &["in:network"]),
        ];
        // Unchanged: a rate taken off alone stays off.
        let metrics = whole_readings(shown_readings(&[], &groups));
        assert_eq!(regrouped(&groups, &metrics), groups);

        let next = readings(&["cpu", "cpuTemperature", "cpuClock", "gpu", "network"]);
        assert_eq!(
            regrouped(&groups, &next),
            [
                group("temperatures", &["cpuTemperature"]),
                group("cpu", &["cpu", "cpuClock"]),
                group("rates", &["in:network"]),
                group("gpu", &["gpu"]),
            ]
        );
        // Not grouped by hand, it stays so.
        assert!(regrouped(&[], &next).is_empty());
    }

    #[test]
    fn groups_follow_an_order_of_their_readings() {
        let groups = [
            group("a", &["cpu", "cpuTemperature"]),
            group("b", &["network", "memory"]),
        ];
        let order = readings(&["memory", "cpuTemperature", "cpu", "network"]);
        assert_eq!(
            in_order(&groups, &order),
            [
                group("b", &["memory", "network"]),
                group("a", &["cpuTemperature", "cpu"]),
            ]
        );
    }
}
