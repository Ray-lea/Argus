//! Arranging a monitor's readings by hand: what the editor's preview and its
//! page of groups do to them. The two rates of a pair are taken one by one
//! here; next to each other in a group they are the pair again, whichever
//! comes first (`Arranged::finish`).

use std::collections::{BTreeMap, BTreeSet};

use argus_core::Snapshot;
use argus_core::monitors::{
    DesktopMonitor, Metric, MonitorGroup, Rate, Reading, TaskbarMonitor, TaskbarStyle, free_id,
    numbered, own_of, parse_hex_color, shown_readings, tidy, whole_readings,
};

use crate::desk_blocks::devices;
use crate::model::Timeline;
use crate::monitor_projection::{
    DeviceOrder, Gauge, arranged, groups, label_rows, taskbar_groups, taskbar_shown, with_kinds,
    with_metrics,
};
use crate::taskbar_layout::{Group, Own, standing};

/// Where a reading goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// Into `group`, before its value `at`, or after all of them.
    Into { group: usize, at: usize },
    /// Into a group of its own before `before`, or after all of them.
    Alone { before: usize },
}

/// A monitor's groups while something is moved, pairs of rates in their
/// halves as they show.
#[derive(Clone, Debug, PartialEq)]
pub struct Arranged {
    groups: Vec<MonitorGroup>,
}

/// The groups of the desktop's `monitor` as it shows `gauges`, its readings:
/// those made by hand or, with none, those its style makes of each device's.
pub fn desk_groups(monitor: &DesktopMonitor, gauges: &[Gauge]) -> Vec<MonitorGroup> {
    if !monitor.groups.is_empty() {
        return monitor.groups.clone();
    }
    let ranges = if monitor.shown_style().blocks() {
        devices(gauges)
    } else {
        groups(gauges)
    };
    named(gauges, ranges.into_iter().map(|range| range.collect()))
}

/// The groups of the taskbar's `monitor`, as `desk_groups`: readings that
/// share a column of labels are one.
pub fn bar_groups(monitor: &TaskbarMonitor, gauges: &[Gauge]) -> Vec<MonitorGroup> {
    if !monitor.groups.is_empty() {
        return monitor.groups.clone();
    }
    let rows = match monitor.style {
        TaskbarStyle::Labels | TaskbarStyle::Graphs => label_rows(monitor),
        _ => 1,
    };
    named(gauges, standing(&taskbar_groups(gauges, None), rows))
}

/// What the taskbar's `monitor` shows of `gauges` (`taskbar_shown`), each
/// with what it or its group has of its own.
pub fn bar_shown(
    gauges: &[Gauge],
    timeline: Option<&Timeline>,
    monitor: &TaskbarMonitor,
) -> Vec<Group> {
    let mut shown = taskbar_shown(gauges, timeline, monitor);
    for (group, gauge) in shown.iter_mut().zip(gauges) {
        let tone = own_of(&monitor.tones, &gauge.reading);
        group.own = Own {
            graph: own_of(&monitor.graphs, &gauge.reading).copied(),
            tone: tone.and_then(|tone| parse_hex_color(tone)),
            ..Own::default()
        };
    }
    if monitor.plates.is_empty() && monitor.aligns.is_empty() {
        return shown;
    }
    for of in bar_groups(monitor, gauges) {
        let held = |gauge: &Gauge| of.readings.contains(&gauge.reading);
        for (group, _) in shown.iter_mut().zip(gauges).filter(|(_, g)| held(g)) {
            group.own.plate = monitor.plates.get(&of.id).copied();
            group.own.align = monitor.aligns.get(&of.id).copied();
        }
    }
    shown
}

/// The readings of `gauges` at each of `places`, under their first's device.
fn named(gauges: &[Gauge], places: impl IntoIterator<Item = Vec<usize>>) -> Vec<MonitorGroup> {
    let mut named: Vec<MonitorGroup> = Vec::new();
    for places in places {
        let readings = places
            .into_iter()
            .map(|place| gauges[place].reading.clone())
            .collect::<Vec<_>>();
        if let Some(first) = readings.first() {
            let id = free_id(&named, &first.device_key());
            named.push(MonitorGroup::new(id, readings));
        }
    }
    named
}

/// What a monitor saves once its readings are arranged by hand.
#[derive(Debug, PartialEq)]
pub struct Kept {
    /// None where the monitor makes the same groups of itself.
    pub groups: Vec<MonitorGroup>,
    pub metrics: Vec<Reading>,
    /// The order of its kinds of reading, where that changes with them.
    pub order: Option<Vec<Metric>>,
}

/// What a monitor whose kinds of reading are in `order` saves of `groups`:
/// the order of the readings alone, as long as each device's stay together
/// and `itself` says that it makes the same groups of them. Such a monitor
/// goes on grouping what is added to it.
pub fn kept(
    groups: Vec<MonitorGroup>,
    order: &[Metric],
    snapshot: Option<&Snapshot>,
    itself: impl FnOnce(&[Reading]) -> Vec<MonitorGroup>,
) -> Kept {
    let readings = shown_readings(&[], &groups);
    let metrics = whole_readings(readings.iter().cloned());
    let plain = groups.iter().all(|group| numbered(&group.id).is_none())
        && readings.iter().all(|reading| reading.rate.is_none());
    if plain {
        let order = order_after(order, &metrics);
        let sorted = DeviceOrder::saved(&order, &metrics);
        if sorted.readings(snapshot, &order, metrics.clone()) == metrics
            && itself(&metrics) == groups
        {
            return Kept {
                groups: Vec::new(),
                metrics,
                order: Some(order),
            };
        }
    }
    Kept {
        groups,
        metrics,
        order: None,
    }
}

/// `order` with the kinds of `readings`, and the metrics of each kind, as
/// they come. Where `readings` put a kind's metrics another way, those not
/// shown go after them: one added later is the last of its device's.
fn order_after(order: &[Metric], readings: &[Reading]) -> Vec<Metric> {
    let mut kinds: Vec<(&'static str, Vec<Metric>)> = Vec::new();
    for reading in readings {
        let all = arranged(order);
        let Some(kind) = all
            .iter()
            .find(|kind| kind.metrics.contains(&reading.metric))
        else {
            continue;
        };
        let place = kinds.iter().position(|(key, _)| *key == kind.key);
        let place = place.unwrap_or_else(|| {
            kinds.push((kind.key, Vec::new()));
            kinds.len() - 1
        });
        let metrics = &mut kinds[place].1;
        if !metrics.contains(&reading.metric) {
            metrics.push(reading.metric);
        }
    }
    let known = arranged(order);
    for (key, metrics) in &mut kinds {
        let all = known.iter().filter(|kind| kind.key == *key);
        let (shown, others): (Vec<_>, Vec<_>) = all
            .flat_map(|kind| kind.metrics.iter().copied())
            .partition(|metric| metrics.contains(metric));
        if shown != *metrics {
            metrics.extend(others);
        }
    }
    let keys = kinds.iter().map(|(key, _)| *key).collect::<Vec<_>>();
    kinds
        .iter()
        .fold(with_kinds(order, &keys), |order, (_, metrics)| {
            with_metrics(&order, metrics)
        })
}

/// What `metric` tells, for readings grouped by use.
#[derive(PartialEq)]
enum Use {
    Load,
    Temperature,
    Power,
    Clock,
    Fan,
    Other(String),
}

fn used_for(reading: &Reading) -> Use {
    match reading.metric {
        Metric::Cpu | Metric::Memory | Metric::Gpu | Metric::Npu | Metric::DiskActive => Use::Load,
        Metric::CpuTemperature
        | Metric::MemoryTemperature
        | Metric::GpuTemperature
        | Metric::GpuHotspot
        | Metric::GpuMemoryTemperature
        | Metric::DiskTemperature => Use::Temperature,
        Metric::CpuPower | Metric::GpuPower | Metric::BatteryPower => Use::Power,
        Metric::CpuClock | Metric::GpuClock => Use::Clock,
        Metric::GpuFan | Metric::BoardFan => Use::Fan,
        Metric::MemoryUsed
        | Metric::GpuMemory
        | Metric::Disk
        | Metric::Network
        | Metric::Battery
        | Metric::Uptime => Use::Other(reading.device_key()),
    }
}

impl Arranged {
    /// `groups` to arrange; `swapped` names the pairs that show the other way
    /// round.
    pub fn of(groups: &[MonitorGroup], swapped: &BTreeSet<String>) -> Self {
        let apart = |reading: &Reading| {
            let mut halves = reading.halves();
            if swapped.contains(&reading.text()) {
                halves.reverse();
            }
            halves
        };
        Self {
            groups: groups
                .iter()
                .map(|group| MonitorGroup {
                    id: group.id.clone(),
                    readings: group.readings.iter().flat_map(apart).collect(),
                })
                .collect(),
        }
    }

    /// The groups arranged, and the pairs that are now the other way round
    /// than before (true) or as they usually are.
    pub fn finish(mut self) -> (Vec<MonitorGroup>, BTreeMap<String, bool>) {
        let mut turned = BTreeMap::new();
        for group in &mut self.groups {
            for at in 1..group.readings.len() {
                let [one, other] = [&group.readings[at - 1], &group.readings[at]];
                if one.rate.is_some() && other.rate.is_some() && one.whole() == other.whole() {
                    let upside = one.rate == Some(Rate::Out);
                    turned.insert(one.whole().text(), upside);
                    if upside {
                        group.readings.swap(at - 1, at);
                    }
                }
            }
        }
        (tidy(self.groups), turned)
    }

    pub fn groups(&self) -> &[MonitorGroup] {
        &self.groups
    }

    /// Where `reading` is, by group and within it: a pair where its first
    /// rate is.
    pub fn find(&self, reading: &Reading) -> Option<(usize, usize)> {
        self.groups.iter().enumerate().find_map(|(group, held)| {
            let at = held.readings.iter().position(|of| {
                of == reading || (reading.rate.is_none() && of.whole() == *reading)
            })?;
            Some((group, at))
        })
    }

    /// The values that `reading` is in the group it is in: one, or both of a
    /// pair that stand together.
    fn held(&self, reading: &Reading) -> Option<(usize, std::ops::Range<usize>)> {
        let (group, at) = self.find(reading)?;
        let readings = &self.groups[group].readings;
        let both = reading.rate.is_none()
            && readings
                .get(at + 1)
                .is_some_and(|next| next.rate.is_some() && next.whole() == *reading);
        Some((group, at..at + 1 + usize::from(both)))
    }

    fn drop_empty(&mut self) {
        self.groups.retain(|group| !group.readings.is_empty());
    }

    /// Puts `reading`, from wherever it is or not shown before, in its place.
    /// One that has a group to itself takes that along.
    pub fn put(&mut self, reading: &Reading, place: Place) {
        if let Place::Alone { before } = place
            && let Some((group, held)) = self.held(reading)
            && held.len() == self.groups[group].readings.len()
        {
            return self.move_group(group, before);
        }
        let mut taken = Vec::new();
        let mut place = place;
        while let Some((group, at)) = self.find(reading) {
            taken.push(self.groups[group].readings.remove(at));
            if let Place::Into {
                group: to,
                at: to_at,
            } = &mut place
                && *to == group
                && at < *to_at
            {
                *to_at -= 1;
            }
        }
        if taken.is_empty() {
            taken = reading.halves();
        }
        match place {
            Place::Into { group, at } if group < self.groups.len() => {
                let readings = &mut self.groups[group].readings;
                let at = at.min(readings.len());
                readings.splice(at..at, taken);
            }
            Place::Into { .. } => self.insert(self.groups.len(), taken),
            Place::Alone { before } => self.insert(before.min(self.groups.len()), taken),
        }
        self.drop_empty();
    }

    fn insert(&mut self, before: usize, readings: Vec<Reading>) {
        // The group it leaves empty is still there: its id is free again.
        let there = self
            .groups
            .iter()
            .filter(|group| !group.readings.is_empty());
        let there = there.cloned().collect::<Vec<_>>();
        let id = free_id(&there, &readings[0].device_key());
        self.groups.insert(before, MonitorGroup::new(id, readings));
    }

    /// Puts the group at `from` before the one at `before`, or last.
    pub fn move_group(&mut self, from: usize, before: usize) {
        if from >= self.groups.len() {
            return;
        }
        let moved = self.groups.remove(from);
        let before = if before > from { before - 1 } else { before };
        self.groups.insert(before.min(self.groups.len()), moved);
    }

    /// Moves the group at `group` a place earlier or later.
    pub fn step_group(&mut self, group: usize, later: bool) {
        let other = if later {
            group + 1
        } else {
            group.wrapping_sub(1)
        };
        if group < self.groups.len() && other < self.groups.len() {
            self.groups.swap(group, other);
        }
    }

    /// Moves `reading` one step along: past its neighbour, or on into the
    /// next group; one alone in its group passes the whole of the next.
    pub fn step(&mut self, reading: &Reading, later: bool) {
        let Some((group, held)) = self.held(reading) else {
            return;
        };
        let readings = &self.groups[group].readings;
        if held.len() == readings.len() {
            return self.step_group(group, later);
        }
        // What it passes, the nearest first.
        let beside = |nth: usize| {
            let at = if later {
                held.end.checked_add(nth)
            } else {
                held.start.checked_sub(nth + 1)
            };
            at.and_then(|at| readings.get(at))
        };
        if let Some(neighbour) = beside(0) {
            // A pair beside it is passed at once; one rate of a pair passes
            // the other, and one whose other is elsewhere is passed alone.
            let pair = neighbour.rate.is_some() && neighbour.whole() != reading.whole();
            let both = pair
                && beside(1)
                    .is_some_and(|next| next.rate.is_some() && next.whole() == neighbour.whole());
            let passed = 1 + usize::from(both);
            let readings = &mut self.groups[group].readings;
            if later {
                readings[held.start..held.end + passed].rotate_left(held.len());
            } else {
                readings[held.start - passed..held.end].rotate_left(passed);
            }
            return;
        }
        let other = if later {
            group + 1
        } else {
            group.wrapping_sub(1)
        };
        if other >= self.groups.len() {
            return;
        }
        let moved = self.groups[group].readings.drain(held).collect::<Vec<_>>();
        let next = &mut self.groups[other].readings;
        let at = if later { 0 } else { next.len() };
        next.splice(at..at, moved);
    }

    /// Whether a step (`step`) moves `reading`.
    pub fn steps(&self, reading: &Reading, later: bool) -> bool {
        let mut moved = self.clone();
        moved.step(reading, later);
        moved != *self
    }

    /// Takes `reading` off; one rate of a pair shown whole leaves the other.
    pub fn remove(&mut self, reading: &Reading) {
        for group in &mut self.groups {
            group
                .readings
                .retain(|of| of != reading && (reading.rate.is_some() || of.whole() != *reading));
        }
        self.drop_empty();
    }

    pub fn remove_group(&mut self, group: usize) {
        if group < self.groups.len() {
            self.groups.remove(group);
        }
    }

    /// Gives `reading` a group of its own right after the one it is in.
    pub fn part(&mut self, reading: &Reading) {
        if let Some((group, _)) = self.find(reading) {
            self.put(reading, Place::Alone { before: group + 1 });
        }
    }

    /// Gives each reading of the group at `group` one of its own: a pair of
    /// rates one for both, unless there is nothing else to part.
    pub fn split(&mut self, group: usize) {
        let Some(held) = self.groups.get(group) else {
            return;
        };
        let mut whole: Vec<Reading> = Vec::new();
        for reading in &held.readings {
            let of = reading.whole();
            if !whole.contains(&of) {
                whole.push(of);
            }
        }
        if let [_] = whole.as_slice() {
            if held.readings.len() > 1 {
                let taken = self.groups[group].readings.split_off(1);
                self.insert(group + 1, taken);
            }
            return;
        }
        for (at, reading) in whole.iter().enumerate().skip(1) {
            let taken: Vec<Reading> = {
                let readings = &mut self.groups[group].readings;
                let (taken, kept) = std::mem::take(readings)
                    .into_iter()
                    .partition(|of| of.whole() == *reading);
                *readings = kept;
                taken
            };
            self.insert(group + at, taken);
        }
    }

    /// Puts the readings of the group at `group` after those of the one
    /// before it.
    pub fn join_before(&mut self, group: usize) {
        if group > 0 && group < self.groups.len() {
            let joining = self.groups.remove(group);
            self.groups[group - 1].readings.extend(joining.readings);
        }
    }

    /// Groups the readings anew, those with the same `key` together, in the
    /// order they are in.
    fn regroup<K: PartialEq>(&mut self, key: impl Fn(&Reading) -> K) {
        let mut found: Vec<(K, Vec<Reading>)> = Vec::new();
        for reading in self.groups.drain(..).flat_map(|group| group.readings) {
            let key = key(&reading);
            match found.iter_mut().find(|(of, _)| *of == key) {
                Some((_, readings)) => readings.push(reading),
                None => found.push((key, vec![reading])),
            }
        }
        for (_, readings) in found {
            let id = free_id(&self.groups, &readings[0].device_key());
            self.groups.push(MonitorGroup::new(id, readings));
        }
    }

    /// A group a device.
    pub fn by_device(&mut self) {
        self.regroup(Reading::device_key);
    }

    /// The loads together, the temperatures, and so on; what tells something
    /// of its own stays with its device.
    pub fn by_use(&mut self) {
        self.regroup(used_for);
    }
}

#[cfg(test)]
mod tests {
    use super::{Arranged, Place, bar_groups, bar_shown, desk_groups, kept};
    use crate::monitor_projection::{gauges, without_units};
    use crate::taskbar_layout::{Fonts, Look, lay_out};
    use argus_core::monitors::{
        Align, BarGraph, BarPlate, DeskStyle, DesktopMonitor, Metric, MonitorGroup, Reading,
        TaskbarMonitor, TaskbarStyle, Thresholds,
    };

    fn read(text: &str) -> Reading {
        Reading::parse(text).unwrap()
    }

    fn group(id: &str, texts: &str) -> MonitorGroup {
        MonitorGroup::new(id, texts.split(' ').map(read).collect())
    }

    fn arranged(groups: &[&str]) -> Arranged {
        let groups = groups
            .iter()
            .enumerate()
            .map(|(at, texts)| group(&at.to_string(), texts))
            .collect::<Vec<_>>();
        Arranged::of(&groups, &Default::default())
    }

    fn texts(arranged: &Arranged) -> Vec<String> {
        let text = |group: &MonitorGroup| {
            let readings = group.readings.iter().map(Reading::text);
            readings.collect::<Vec<_>>().join(" ")
        };
        arranged.groups().iter().map(text).collect()
    }

    #[test]
    fn rates_go_one_by_one_and_are_a_pair_again_side_by_side() {
        let mut moved = arranged(&["cpu", "network"]);
        moved.put(&read("in:network"), Place::Into { group: 0, at: 0 });
        assert_eq!(texts(&moved), ["in:network cpu", "out:network"]);
        // Back after the other: the pair, the other way round.
        moved.put(&read("in:network"), Place::Into { group: 1, at: 1 });
        let (groups, turned) = moved.finish();
        assert_eq!(groups, [group("0", "cpu"), group("1", "network")]);
        assert_eq!(turned, [("network".to_owned(), true)].into());
        // Shown that way round, it starts with what it shows first.
        let again = Arranged::of(&groups, &["network".to_owned()].into());
        assert_eq!(texts(&again), ["cpu", "out:network in:network"]);
        let (same, turned) = again.finish();
        assert_eq!(same, groups);
        assert_eq!(turned, [("network".to_owned(), true)].into());
    }

    #[test]
    fn a_taskbar_reading_has_its_own_and_what_its_group_has() {
        let monitor = TaskbarMonitor {
            graphs: [("cpuTemperature".into(), BarGraph::Bar)].into(),
            tones: [("network".into(), "#102030".into())].into(),
            plates: [("cpu".into(), BarPlate::Card)].into(),
            aligns: [("network".into(), Align::Center)].into(),
            ..Default::default()
        };
        let readings = ["cpu", "cpuTemperature", "network"].map(read);
        let gauges = gauges(None, &readings, false, &Thresholds::default());
        let shown = bar_shown(&gauges, None, &monitor);
        let of = |at: usize| shown[at].own;
        assert_eq!(of(0).graph, None);
        assert_eq!(of(1).graph, Some(BarGraph::Bar));
        assert_eq!(of(2).tone, Some([0x10, 0x20, 0x30]));
        let plates = [0, 1, 2].map(|at| of(at).plate);
        assert_eq!(plates, [Some(BarPlate::Card), Some(BarPlate::Card), None]);
        let aligns = [0, 1, 2].map(|at| of(at).align);
        assert_eq!(aligns, [None, None, Some(Align::Center)]);
    }

    #[test]
    fn a_reading_shows_without_its_unit_and_keeps_less_room() {
        let readings = ["cpu", "network"].map(read);
        let mut shown = gauges(None, &readings, false, &Thresholds::default());
        let before = shown.clone();
        without_units(&mut shown, &["out:network".to_owned()].into());
        // Of the pair one rate alone: not as the pair shows.
        assert_eq!(shown, before);
        without_units(&mut shown, &["network".to_owned()].into());
        assert_eq!(shown[0], before[0]);
        for (part, whole) in shown[1].parts.iter().zip(&before[1].parts) {
            assert!(whole.widest.starts_with(&part.widest));
            assert!(part.widest.len() < whole.widest.len());
        }
    }

    #[test]
    fn a_reading_goes_where_it_is_put() {
        let start = arranged(&["cpu cpuTemperature gpu", "memory"]);
        for (reading, place, expected) in [
            // Before, after and on itself.
            (
                "cpu",
                Place::Into { group: 0, at: 3 },
                "cpuTemperature gpu cpu|memory",
            ),
            (
                "gpu",
                Place::Into { group: 0, at: 0 },
                "gpu cpu cpuTemperature|memory",
            ),
            (
                "cpu",
                Place::Into { group: 0, at: 1 },
                "cpu cpuTemperature gpu|memory",
            ),
            (
                "gpu",
                Place::Into { group: 1, at: 1 },
                "cpu cpuTemperature|memory gpu",
            ),
            (
                "gpu",
                Place::Alone { before: 0 },
                "gpu|cpu cpuTemperature|memory",
            ),
            // The last of a group leaves none behind.
            (
                "memory",
                Place::Into { group: 0, at: 1 },
                "cpu memory cpuTemperature gpu",
            ),
            (
                "memory",
                Place::Alone { before: 0 },
                "memory|cpu cpuTemperature gpu",
            ),
            // New ones, and a place there no longer is.
            (
                "battery",
                Place::Alone { before: 9 },
                "cpu cpuTemperature gpu|memory|battery",
            ),
            (
                "disk",
                Place::Into { group: 9, at: 0 },
                "cpu cpuTemperature gpu|memory|in:disk out:disk",
            ),
        ] {
            let mut moved = start.clone();
            moved.put(&read(reading), place);
            assert_eq!(texts(&moved).join("|"), expected, "{reading} {place:?}");
        }
        // One alone in its group keeps it, with what was set of the group; a
        // new group goes by its device.
        for (reading, id) in [("memory", "1"), ("gpu", "gpu")] {
            let mut moved = start.clone();
            moved.put(&read(reading), Place::Alone { before: 0 });
            assert_eq!(moved.groups()[0].id, id);
        }
    }

    #[test]
    fn a_step_passes_a_neighbour_or_goes_on_into_the_next_group() {
        let steps = |start: &[&str], reading: &str, later: bool| {
            let mut moved = arranged(start);
            moved.step(&read(reading), later);
            let shown = texts(&moved).join("|");
            assert_eq!(
                arranged(start).steps(&read(reading), later),
                shown != texts(&arranged(start)).join("|")
            );
            shown
        };
        let start = ["cpu cpuTemperature", "network memory", "gpu"];
        for (reading, later, expected) in [
            (
                "cpu",
                true,
                "cpuTemperature cpu|in:network out:network memory|gpu",
            ),
            (
                "cpu",
                false,
                "cpu cpuTemperature|in:network out:network memory|gpu",
            ),
            (
                "cpuTemperature",
                true,
                "cpu|cpuTemperature in:network out:network memory|gpu",
            ),
            // A pair is passed whole, and goes whole.
            (
                "memory",
                false,
                "cpu cpuTemperature|memory in:network out:network|gpu",
            ),
            (
                "network",
                true,
                "cpu cpuTemperature|memory in:network out:network|gpu",
            ),
            (
                "network",
                false,
                "cpu cpuTemperature in:network out:network|memory|gpu",
            ),
            // One rate passes the other.
            (
                "out:network",
                false,
                "cpu cpuTemperature|out:network in:network memory|gpu",
            ),
            // Alone, it passes the whole group.
            (
                "gpu",
                false,
                "cpu cpuTemperature|gpu|in:network out:network memory",
            ),
            (
                "gpu",
                true,
                "cpu cpuTemperature|in:network out:network memory|gpu",
            ),
        ] {
            assert_eq!(steps(&start, reading, later), expected, "{reading} {later}");
        }
    }

    /// The rates of a pair may be in two groups, or apart in one: what stands
    /// beside one of them passes that one alone.
    #[test]
    fn a_step_passes_one_rate_of_a_pair_that_is_apart() {
        let shown = |start: &[&str], reading: &str, later: bool| {
            let mut moved = arranged(start);
            moved.step(&read(reading), later);
            texts(&moved).join("|")
        };
        let two = ["cpu cpuTemperature in:disk", "diskActive out:disk"];
        for (start, reading, later, expected) in [
            (
                two.as_slice(),
                "diskActive",
                true,
                "cpu cpuTemperature in:disk|out:disk diskActive",
            ),
            (
                &two,
                "cpuTemperature",
                true,
                "cpu in:disk cpuTemperature|diskActive out:disk",
            ),
            (
                &["in:network", "memory out:network cpu"],
                "cpu",
                false,
                "in:network|memory cpu out:network",
            ),
            (
                &["in:disk cpu out:disk memory"],
                "cpu",
                true,
                "in:disk out:disk cpu memory",
            ),
            (
                &["in:disk cpu out:disk memory"],
                "memory",
                false,
                "in:disk cpu memory out:disk",
            ),
        ] {
            assert_eq!(shown(start, reading, later), expected, "{reading} {later}");
        }
        for reading in ["cpu", "cpuTemperature", "diskActive", "in:disk", "out:disk"] {
            for later in [false, true] {
                arranged(&two).steps(&read(reading), later);
            }
        }
    }

    #[test]
    fn groups_are_split_joined_and_made_anew() {
        let mut one = arranged(&["cpu cpuTemperature network", "gpu gpuTemperature"]);
        one.split(0);
        let apart = [
            "cpu",
            "cpuTemperature",
            "in:network out:network",
            "gpu gpuTemperature",
        ];
        assert_eq!(texts(&one), apart);
        one.join_before(1);
        assert_eq!(texts(&one)[0], "cpu cpuTemperature");
        one.part(&read("cpu"));
        assert_eq!(texts(&one)[..2], ["cpuTemperature", "cpu"]);
        one.by_use();
        assert_eq!(
            texts(&one),
            [
                "cpuTemperature gpuTemperature",
                "cpu gpu",
                "in:network out:network"
            ]
        );
        one.by_device();
        assert_eq!(
            texts(&one),
            [
                "cpuTemperature cpu",
                "gpuTemperature gpu",
                "in:network out:network"
            ]
        );
        one.remove(&read("out:network"));
        one.remove(&read("cpu"));
        one.remove_group(1);
        assert_eq!(texts(&one), ["cpuTemperature", "in:network"]);
        one.remove(&read("network"));
        one.move_group(0, 1);
        assert_eq!(texts(&one), ["cpuTemperature"]);
    }

    struct Plain;
    impl Fonts for Plain {
        fn width(&self, text: &str, size: i32, _: bool) -> i32 {
            text.chars().count() as i32 * size * 6 / 10
        }
        fn cap(&self, size: i32) -> f32 {
            size as f32 * 0.7
        }
    }

    /// Whatever is chosen, the taskbar looks the same once the groups it
    /// makes of itself are made by hand.
    #[test]
    fn the_taskbar_looks_the_same_once_grouped_by_hand() {
        crate::catalog::register();
        let kinds = [
            Metric::Cpu,
            Metric::CpuTemperature,
            Metric::CpuClock,
            Metric::Memory,
            Metric::Gpu,
            Metric::GpuPower,
            Metric::Disk,
            Metric::DiskActive,
            Metric::Network,
            Metric::BoardFan,
            Metric::Battery,
        ];
        // Every choice of the readings, some of them the other way round.
        for chosen in 1_usize..1 << kinds.len() {
            let mut metrics = kinds
                .iter()
                .enumerate()
                .filter(|(at, _)| chosen & (1 << at) != 0)
                .map(|(_, metric)| Reading::from(*metric))
                .collect::<Vec<_>>();
            if chosen % 3 == 0 {
                metrics.reverse();
            }
            for (style, rows) in [
                (TaskbarStyle::Labels, 2),
                (TaskbarStyle::Labels, 1),
                (TaskbarStyle::Graphs, 1),
                (TaskbarStyle::Curves, 2),
                (TaskbarStyle::Capsules, 2),
            ] {
                let mut monitor = TaskbarMonitor {
                    metrics: metrics.clone(),
                    style,
                    rows,
                    ..Default::default()
                };
                let read = |monitor: &TaskbarMonitor| {
                    gauges(None, &monitor.readings(), false, &Thresholds::default())
                };
                let drawn = |monitor: &TaskbarMonitor| {
                    let shown = bar_shown(&read(monitor), None, monitor);
                    let laid = lay_out(&shown, 48, 1., Look::from(monitor), &Plain, None);
                    (laid.width, laid.runs, laid.dividers, laid.seams)
                };
                let before = drawn(&monitor);
                monitor.set_groups(bar_groups(&monitor, &read(&monitor)));
                assert_eq!(before, drawn(&monitor), "{style:?} {rows} {metrics:?}");
            }
        }
    }

    /// Whole devices moved among each other leave a monitor grouping its
    /// readings by itself, in that order; anything else is by hand.
    #[test]
    fn what_a_monitor_groups_by_itself_is_saved_as_an_order() {
        crate::catalog::register();
        let monitor = |metrics: &[Reading]| DesktopMonitor {
            metrics: metrics.to_vec(),
            style: DeskStyle::Tiles,
            ..Default::default()
        };
        let itself = |metrics: &[Reading]| {
            let shown = gauges(None, metrics, false, &Thresholds::default());
            desk_groups(&monitor(metrics), &shown)
        };
        let saved = |groups: &[MonitorGroup]| kept(groups.to_vec(), &[], None, itself);
        let moved = saved(&[
            group("network", "network"),
            group("cpu", "cpuTemperature cpu"),
        ]);
        assert!(moved.groups.is_empty());
        let texts = moved.metrics.iter().map(Reading::text).collect::<Vec<_>>();
        assert_eq!(texts, ["network", "cpuTemperature", "cpu"]);
        // A reading added later goes where the order has it.
        let order = moved.order.unwrap();
        let place = |metric| order.iter().position(|of| *of == metric).unwrap();
        assert!(place(Metric::Network) < place(Metric::CpuTemperature));
        assert!(place(Metric::CpuTemperature) < place(Metric::Cpu));
        assert!(place(Metric::Cpu) < place(Metric::CpuClock));
        // The last of its device's, once they were put another way.
        let moved = saved(&[group("cpu", "cpuPower cpu")]);
        let order = moved.order.unwrap();
        assert_eq!(order[..2], [Metric::CpuPower, Metric::Cpu]);

        for by_hand in [
            vec![group("cpu", "cpu memory")],
            vec![group("cpu", "cpu"), group("2:cpu", "cpuTemperature")],
            vec![group("network", "in:network"), group("cpu", "cpu")],
            // Under another device's settings.
            vec![group("gpu", "cpu")],
        ] {
            let saved = saved(&by_hand);
            assert_eq!(saved.groups, by_hand);
            assert!(saved.order.is_none());
        }
    }

    #[test]
    fn a_monitor_grouped_by_hand_again_as_it_was_is_the_same() {
        crate::catalog::register();
        let metrics = [
            Metric::Cpu,
            Metric::CpuTemperature,
            Metric::Network,
            Metric::BoardFan,
        ];
        let mut metrics = metrics.map(Reading::from).to_vec();
        metrics.push(read("boardFan@fan:2"));
        let shown = gauges(None, &metrics, false, &Thresholds::default());
        let mut monitor = DesktopMonitor {
            metrics,
            style: DeskStyle::Tiles,
            ..Default::default()
        };
        let ids = |monitor: &DesktopMonitor| {
            let groups = desk_groups(monitor, &shown).into_iter();
            groups.map(|group| group.id).collect::<Vec<_>>()
        };
        assert_eq!(ids(&monitor), ["cpu", "network", "fan"]);
        // A list keeps the fans apart.
        monitor.style = DeskStyle::List;
        assert_eq!(ids(&monitor), ["cpu", "network", "fan", "2:fan"]);
        monitor.groups = desk_groups(&monitor, &shown);
        let kept = Arranged::of(&monitor.groups, &monitor.swapped).finish();
        assert_eq!(kept.0, monitor.groups);
    }
}
