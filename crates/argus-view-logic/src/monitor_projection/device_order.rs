//! The editor moves one disk at a time. A monitor already saves the exact
//! sequence of its readings in `metrics`, including device keys. Its
//! separate `order` keeps the defaults for hidden kinds and their metrics.
use super::{KINDS, Metric, Reading, arranged, kind_of, with_kinds};
use std::collections::{HashMap, HashSet};

/// The smart disk entry has its own slot ("disk"). All readings of a
/// particular disk share one slot, even while the disk is disconnected.
fn key(reading: &Reading) -> String {
    let kind = KINDS[kind_of(reading.metric)].0;
    if kind == "disk"
        && let Some(device) = &reading.device
    {
        return format!("disk@{device}");
    }
    kind.to_owned()
}

fn kind(key: &str) -> &str {
    if key.starts_with("disk@") {
        "disk"
    } else {
        key
    }
}

fn visible(chosen: &[Reading]) -> Vec<String> {
    let mut seen = HashSet::new();
    chosen
        .iter()
        .map(key)
        .filter(|k| seen.insert(k.clone()))
        .collect()
}

/// Positions of the draggable blocks. Other kinds keep moving as a whole.
pub struct DeviceOrder {
    positions: HashMap<String, usize>,
    new_disk: usize,
}

impl DeviceOrder {
    /// Use the first reading of each disk for its place among the other
    /// devices. Only the editor's visible blocks take part in a drag.
    pub fn saved(order: &[Metric], chosen: &[Reading]) -> Self {
        Self::from_keys(order, &visible(chosen))
    }

    /// A panel drag moves only the named kind past the other blocks. When
    /// moving the disk heading itself, keep the disks' relative order.
    pub fn by_kind(order: &[Metric], chosen: &[Reading], moved: Option<&str>) -> Self {
        let kinds = arranged(order);
        let rank = |key: &str| kinds.iter().position(|group| group.key == kind(key));
        let mut keys = visible(chosen);
        if let Some(moved) = moved.filter(|name| *name != "disk") {
            if let Some(index) = keys.iter().position(|key| key == moved) {
                let block = keys.remove(index);
                let at = keys
                    .iter()
                    .position(|k| rank(k) > rank(moved))
                    .unwrap_or(keys.len());
                keys.insert(at, block);
            }
        } else {
            keys.sort_by_key(|key| rank(key));
        }
        Self::from_keys(order, &keys)
    }

    /// The kinds represented on the panel, each once at its first block.
    pub fn kinds(order: &[Metric], keys: &[String]) -> Vec<Metric> {
        let mut kinds = Vec::new();
        for key in keys {
            let name = kind(key);
            if !kinds.contains(&name) {
                kinds.push(name);
            }
        }
        with_kinds(order, &kinds)
    }

    /// Fill just the visible slots in the requested order. Leave slots for
    /// unselected kinds so enabling one doesn't reshuffle existing disks.
    pub fn from_keys(order: &[Metric], keys: &[String]) -> Self {
        let mut slots = Vec::new();
        for group in arranged(order) {
            slots.push(group.key);
            if group.key == "disk" {
                slots.extend(
                    keys.iter()
                        .filter(|k| k.starts_with("disk@"))
                        .map(String::as_str),
                );
            }
        }
        let shown = keys.iter().map(String::as_str).collect::<HashSet<_>>();
        let mut moved = keys.iter().map(String::as_str);
        let mut positions = HashMap::new();
        let mut new_disk = 0;
        for (at, slot) in slots.into_iter().enumerate() {
            let block = if shown.contains(slot) {
                moved.next().unwrap_or(slot)
            } else {
                slot
            };
            // Leave room after the last known disk for a newly added one.
            if kind(block) == "disk" {
                new_disk = 2 * at + 1;
            }
            positions.insert(block.to_owned(), 2 * at);
        }
        Self {
            positions,
            new_disk,
        }
    }

    pub fn rank(&self, key: &str) -> usize {
        self.positions.get(key).copied().unwrap_or(self.new_disk)
    }

    pub fn disk_rank(&self, device: Option<&str>) -> usize {
        match device {
            Some(device) => self.rank(&format!("disk@{device}")),
            None => self.rank("disk"),
        }
    }

    pub(super) fn reading_rank(&self, reading: &Reading) -> usize {
        let kind = KINDS[kind_of(reading.metric)].0;
        if kind == "disk" {
            self.disk_rank(reading.device.as_deref())
        } else {
            self.rank(kind)
        }
    }

    /// Keep the metric order within each block and the sample order of
    /// other devices of a kind.
    pub fn readings(
        &self,
        snapshot: Option<&argus_core::Snapshot>,
        order: &[Metric],
        readings: Vec<Reading>,
    ) -> Vec<Reading> {
        super::arrange_blocks(snapshot, order, readings, self)
    }
}

#[cfg(test)]
mod tests {
    use super::{DeviceOrder, Metric, Reading};
    use crate::monitor_projection::{arranged, with_kinds, with_metrics};
    use argus_core::monitors::TaskbarMonitor;

    fn readings(keys: &[&str]) -> Vec<Reading> {
        keys.iter()
            .map(|key| Reading::parse(key).unwrap())
            .collect()
    }

    #[test]
    fn each_disk_moves_with_its_readings_and_the_smart_entry_moves_separately() {
        let keys = ["disk@b", "cpu", "disk", "network", "disk@a"].map(String::from);
        let order = DeviceOrder::kinds(&[], &keys);
        let kinds = arranged(&order);
        assert_eq!(kinds[0].key, "disk");
        assert_eq!(kinds.iter().filter(|k| k.key == "disk").count(), 1);
        let chosen = readings(&["cpu", "disk", "disk@a", "disk@b", "diskActive@b", "network"]);
        let sorted = DeviceOrder::from_keys(&order, &keys).readings(None, &order, chosen);
        assert_eq!(
            sorted,
            readings(&["disk@b", "diskActive@b", "cpu", "disk", "network", "disk@a"])
        );

        let monitor = TaskbarMonitor {
            metrics: sorted,
            order,
            ..Default::default()
        };
        let saved = serde_json::to_vec(&monitor).unwrap();
        let restored: TaskbarMonitor = serde_json::from_slice(&saved).unwrap();
        let slots = DeviceOrder::saved(&restored.order, &restored.metrics);
        let mut next = restored.metrics;
        next.push(Reading::parse("diskTemperature@b").unwrap());
        next.push(Reading::parse("diskActive@a").unwrap());
        let order = with_metrics(&restored.order, &[Metric::DiskActive, Metric::Disk]);
        assert_eq!(
            slots.readings(None, &order, next),
            readings(&[
                "diskActive@b",
                "disk@b",
                "diskTemperature@b",
                "cpu",
                "disk",
                "network",
                "diskActive@a",
                "disk@a"
            ])
        );
    }

    #[test]
    fn adding_a_disk_or_moving_another_kind_keeps_separated_disks_in_place() {
        let chosen = readings(&["cpu", "disk@b", "network", "disk@a"]);
        let mut next = chosen.clone();
        next.push(Reading::parse("disk@c").unwrap());
        next.push(Metric::Memory.into());
        assert_eq!(
            DeviceOrder::saved(&[], &chosen).readings(None, &[], next),
            readings(&["cpu", "memory", "disk@b", "network", "disk@a", "disk@c"])
        );
        let order = with_kinds(&[], &["memory", "cpu"]);
        let moved = DeviceOrder::by_kind(&order, &chosen, Some("memory"));
        assert_eq!(moved.readings(None, &order, chosen.clone()), chosen);
        let order = with_kinds(&[], &["disk", "cpu"]);
        let grouped = DeviceOrder::by_kind(&order, &chosen, Some("disk"));
        assert_eq!(
            grouped.readings(None, &order, chosen),
            readings(&["disk@b", "disk@a", "cpu", "network"])
        );
    }
}
