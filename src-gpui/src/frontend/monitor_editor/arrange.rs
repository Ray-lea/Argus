//! Arranging what the monitor edited shows (`monitor_groups`): its groups and
//! their values as the stage and the page of groups have them, and the
//! changes both make; `lift` has them dragged.
use super::lift::said_of;
use super::*;
use crate::frontend::monitors::one_device;
use crate::frontend::monitors::{Part, captions, device_title, metric_color, mixed_title};
use crate::settings::{DesktopMonitor, MonitorGroup, Rate, TaskbarMonitor, desk_name_of};
use argus_view_logic::monitor_groups::{Arranged, Kept, Place, bar_groups, desk_groups, kept};

/// Something the editor takes hold of.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Subject {
    /// A reading, or one rate of a pair.
    Reading(Reading),
    /// A group, by its id.
    Group(String),
}

/// A value of a group: a reading, or one rate of a pair.
pub(super) struct Item {
    pub reading: Reading,
    /// What it is saved as: the pair where both rates stand together.
    pub saved: Reading,
    /// What it is called in its group.
    pub name: String,
    pub value: String,
    pub quiet: bool,
}

/// A group as the editor lists it.
pub(super) struct Shelf {
    pub id: String,
    /// What it is called where the monitor does not give it a name of its
    /// own.
    pub title: String,
    /// Whose colour it has; none for one of several devices.
    pub metric: Option<Metric>,
    pub items: Vec<Item>,
}

impl Shelf {
    /// Its readings as saved, each once.
    pub fn readings(&self) -> Vec<&Reading> {
        let mut readings = self
            .items
            .iter()
            .map(|item| &item.saved)
            .collect::<Vec<_>>();
        readings.dedup();
        readings
    }

    pub fn color(&self, p: Palette) -> Hsla {
        self.metric
            .map_or(p.muted, |metric| metric_color(metric, p))
    }
}

/// A value on the stage, or the two of a pair drawn as one.
pub(super) struct Unit {
    /// Which of the group's values it is, and how many.
    pub first: usize,
    pub count: usize,
    pub reading: Reading,
    pub saved: Reading,
    pub at: Bounds<Pixels>,
}

/// A group as it lies on the stage.
pub(super) struct Laid {
    /// Which of the monitor's groups it is.
    pub index: usize,
    pub at: Bounds<Pixels>,
    pub units: Vec<Unit>,
}

/// What a rate of a pair is called in full.
pub(super) fn rate_name(reading: &Reading) -> Option<String> {
    let network = reading.metric == Metric::Network;
    let key = match (network, reading.rate?) {
        (true, Rate::In) => "components.taskbar.detail.received",
        (true, Rate::Out) => "components.taskbar.detail.sent",
        (false, Rate::In) => "components.taskbar.detail.stat.read",
        (false, Rate::Out) => "components.taskbar.detail.stat.write",
    };
    Some(label(key))
}

impl Desktop {
    /// The groups of `monitor` as it shows them, whether by hand or not.
    pub(super) fn groups_now(&self, monitor: Monitor) -> Vec<MonitorGroup> {
        let settings = &self.held.settings;
        match monitor {
            Monitor::Desktop => {
                let look = &settings.desktop_monitor;
                desk_groups(look, &self.preview_gauges(&look.readings()))
            }
            Monitor::Taskbar => {
                let look = &settings.taskbar_monitor;
                bar_groups(look, &self.preview_gauges(&look.readings()))
            }
        }
    }

    /// The groups of `monitor` with each pair of rates in its two values.
    pub(super) fn arranged_now(&self, monitor: Monitor) -> Arranged {
        let settings = &self.held.settings;
        let swapped = match monitor {
            Monitor::Desktop => &settings.desktop_monitor.swapped,
            Monitor::Taskbar => &settings.taskbar_monitor.swapped,
        };
        Arranged::of(&self.groups_now(monitor), swapped)
    }

    /// The groups of `monitor` and what they show at the moment.
    pub(super) fn shelves(&self, monitor: Monitor) -> Vec<Shelf> {
        let arranged = self.arranged_now(monitor);
        let groups = arranged.groups();
        let readings = groups
            .iter()
            .flat_map(|group| group.readings.iter().cloned())
            .collect::<Vec<_>>();
        let gauges = self.preview_gauges(&readings);
        let mut from = 0;
        let mut shelves = Vec::with_capacity(groups.len());
        for group in groups {
            let count = group.readings.len();
            let Some(gauges) = gauges.get(from..from + count) else {
                break;
            };
            from += count;
            let one = one_device(gauges);
            let title = if one {
                device_title(&gauges[0])
            } else {
                mixed_title(gauges)
            };
            let names = captions(gauges);
            let items = group.readings.iter().zip(gauges).zip(names).enumerate();
            let items = items.map(|(at, ((reading, gauge), caption))| {
                let beside = |other: Option<&Reading>| {
                    reading.rate.is_some()
                        && other.is_some_and(|other| other.whole() == reading.whole())
                };
                let paired = beside(group.readings.get(at + 1))
                    || beside(at.checked_sub(1).and_then(|at| group.readings.get(at)));
                let name = match rate_name(reading) {
                    None => caption,
                    Some(name) if one => name,
                    Some(name) => tr!(
                        "components.metric.onDevice",
                        device = device_title(gauge),
                        metric = name
                    ),
                };
                let part = gauge.parts.first().cloned().unwrap_or_else(Part::default);
                Item {
                    saved: if paired {
                        reading.whole()
                    } else {
                        reading.clone()
                    },
                    reading: reading.clone(),
                    name,
                    value: part.text,
                    quiet: part.quiet,
                }
            });
            shelves.push(Shelf {
                id: group.id.clone(),
                title,
                metric: one.then(|| gauges[0].reading.metric),
                items: items.collect(),
            });
        }
        shelves
    }

    /// `shelves` with the names the monitor shows for them.
    pub(super) fn titled(&self, monitor: Monitor, shelf: &Shelf) -> String {
        let own = match monitor {
            Monitor::Desktop => self.held.settings.desktop_monitor.titles.get(&shelf.id),
            Monitor::Taskbar => None,
        };
        own.filter(|own| !own.is_empty())
            .cloned()
            .unwrap_or_else(|| shelf.title.clone())
    }

    /// What `reading` is called by itself: its device and what it is of it.
    pub(super) fn full_name(&self, reading: &Reading) -> String {
        let of = self.device_of(self.editor.subject, &reading.whole());
        let (device, what) = of.map_or_else(Default::default, |(device, at)| {
            (device.title, device.choices[at].text.clone())
        });
        let what = rate_name(reading).unwrap_or(what);
        if device == what || what.is_empty() {
            return device;
        }
        tr!("components.metric.onDevice", device = device, metric = what)
    }

    /// Where the groups of `monitor` and their values lie on the stage, from
    /// the monitor's top left corner.
    pub(super) fn laid(&self, monitor: Monitor, shelves: &[Shelf]) -> Vec<Laid> {
        let spots = self.editor.spots.borrow();
        let values = self.editor.values.borrow();
        let mut laid = Vec::with_capacity(shelves.len());
        for (index, shelf) in shelves.iter().enumerate() {
            let mut units: Vec<Unit> = Vec::new();
            for (at, item) in shelf.items.iter().enumerate() {
                let found = match monitor {
                    Monitor::Desktop => {
                        let key = desk_name_of(&item.reading, 0);
                        values.iter().find(|(of, _)| *of == key)
                    }
                    Monitor::Taskbar => {
                        let key = item.saved.text();
                        let mut of = values.iter().filter(|(of, _)| *of == key);
                        let second = item.saved != item.reading
                            && at > 0
                            && shelf.items[at - 1].saved == item.saved;
                        let first = of.next();
                        // A pair in one line has but one place.
                        if second { of.next().or(first) } else { first }
                    }
                };
                let Some((_, place)) = found else {
                    continue;
                };
                if let Some(last) = units.last_mut()
                    && last.saved == item.saved
                    && last.at == *place
                {
                    last.count += 1;
                    last.reading = item.saved.clone();
                    continue;
                }
                units.push(Unit {
                    first: at,
                    count: 1,
                    reading: item.reading.clone(),
                    saved: item.saved.clone(),
                    at: *place,
                });
            }
            let whole = match monitor {
                Monitor::Desktop => {
                    let first = shelf.items.first().map(|item| item.saved.text());
                    let spot = spots.iter().find(|(of, _)| Some(of) == first.as_ref());
                    spot.map(|(_, at)| *at)
                }
                Monitor::Taskbar => None,
            };
            // Moved just now, a tile is not laid out under its new first
            // reading yet.
            let values = units.iter().map(|unit| unit.at);
            let whole = whole.or_else(|| values.reduce(|all, at| all.union(&at)));
            if let Some(at) = whole {
                laid.push(Laid { index, at, units });
            }
        }
        laid
    }

    // ---- Changes -----------------------------------------------------------

    /// Has `monitor` show what is `arranged`, and says whether that is
    /// another than it does.
    pub(super) fn keep_arranged(
        &mut self,
        monitor: Monitor,
        arranged: Arranged,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if arranged == self.arranged_now(monitor) {
            return false;
        }
        let patch = self.arranged_patch(monitor, arranged);
        self.arm_glides(cx);
        self.change_monitor(patch, window, cx);
        self.notify_editor(cx);
        true
    }

    /// The change that has `monitor` show what is `arranged`.
    pub(super) fn arranged_patch(&self, monitor: Monitor, arranged: Arranged) -> MonitorPatch {
        let (groups, turned) = arranged.finish();
        let snapshot = self.snapshot.as_deref();
        let settings = &self.held.settings;
        let (saved, swapped) = match monitor {
            Monitor::Desktop => {
                let look = &settings.desktop_monitor;
                let itself = |metrics: &[Reading]| {
                    let alone = DesktopMonitor {
                        groups: Vec::new(),
                        metrics: metrics.to_vec(),
                        ..look.clone()
                    };
                    desk_groups(&alone, &self.preview_gauges(metrics))
                };
                (kept(groups, &look.order, snapshot, itself), &look.swapped)
            }
            Monitor::Taskbar => {
                let look = &settings.taskbar_monitor;
                let itself = |metrics: &[Reading]| {
                    let alone = TaskbarMonitor {
                        groups: Vec::new(),
                        metrics: metrics.to_vec(),
                        ..look.clone()
                    };
                    bar_groups(&alone, &self.preview_gauges(metrics))
                };
                (kept(groups, &look.order, snapshot, itself), &look.swapped)
            }
        };
        let turned = turned
            .into_iter()
            .filter(|(pair, on)| swapped.contains(pair) != *on)
            .collect::<std::collections::BTreeMap<_, _>>();
        let swap = (!turned.is_empty()).then_some(turned);
        let Kept {
            groups,
            metrics,
            order,
        } = saved;
        let metrics = groups.is_empty().then_some(metrics);
        let groups = Some(groups);
        match monitor {
            Monitor::Desktop => MonitorPatch::Desktop(DesktopMonitorPatch {
                groups,
                metrics,
                order,
                swap,
                ..Default::default()
            }),
            Monitor::Taskbar => MonitorPatch::Taskbar(TaskbarMonitorPatch {
                groups,
                metrics,
                order,
                swap,
                ..Default::default()
            }),
        }
    }

    /// Changes how the monitor edited arranges its readings, and `said` what
    /// was done.
    fn rearrange(
        &mut self,
        said: Option<String>,
        change: impl FnOnce(&mut Arranged),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let monitor = self.editor.subject;
        let mut arranged = self.arranged_now(monitor);
        change(&mut arranged);
        if self.keep_arranged(monitor, arranged, window, cx)
            && let Some(said) = said
        {
            self.say(said, cx);
        }
    }

    /// Whether `what` has somewhere to go before it, and after.
    pub(super) fn ways_to_step(&self, what: &Subject) -> [bool; 2] {
        let arranged = self.arranged_now(self.editor.subject);
        [false, true].map(|later| match what {
            Subject::Reading(reading) => arranged.steps(reading, later),
            Subject::Group(id) => {
                let groups = arranged.groups();
                let at = groups.iter().position(|group| group.id == *id);
                at.is_some_and(|at| if later { at + 1 < groups.len() } else { at > 0 })
            }
        })
    }

    /// Moves `what` one step along the monitor.
    pub(super) fn step_subject(
        &mut self,
        what: &Subject,
        later: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let step = |arranged: &mut Arranged| match what {
            Subject::Reading(reading) => arranged.step(reading, later),
            Subject::Group(id) => {
                if let Some(at) = arranged.groups().iter().position(|group| group.id == *id) {
                    arranged.step_group(at, later);
                }
            }
        };
        self.rearrange(None, step, window, cx);
    }

    /// What `what` is called when it is spoken of.
    fn subject_name(&self, what: &Subject) -> String {
        match what {
            Subject::Reading(reading) => self.full_name(reading),
            Subject::Group(id) => {
                let monitor = self.editor.subject;
                let shelves = self.shelves(monitor);
                let shelf = shelves.iter().find(|shelf| shelf.id == *id);
                shelf.map_or_else(String::new, |shelf| self.titled(monitor, shelf))
            }
        }
    }

    /// Takes `what` off the monitor; the stage says so, with the way back.
    pub(super) fn take_off(&mut self, what: &Subject, window: &mut Window, cx: &mut Context<Self>) {
        let said = said_of(self.subject_name(what));
        self.editor.card = None;
        let remove = |arranged: &mut Arranged| match what {
            Subject::Reading(reading) => arranged.remove(reading),
            Subject::Group(id) => {
                if let Some(at) = arranged.groups().iter().position(|group| group.id == *id) {
                    arranged.remove_group(at);
                }
            }
        };
        self.rearrange(Some(said), remove, window, cx);
        self.notify_editor(cx);
    }

    /// Gives `reading` a group of its own.
    pub(super) fn part_reading(
        &mut self,
        reading: &Reading,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let said = label("components.editor.said.parted");
        let part = |arranged: &mut Arranged| arranged.part(reading);
        self.rearrange(Some(said), part, window, cx);
    }

    /// Gives each reading of the group `id` one of its own.
    pub(super) fn split_group(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let said = label("components.editor.said.parted");
        let split = |arranged: &mut Arranged| {
            if let Some(at) = arranged.groups().iter().position(|group| group.id == id) {
                arranged.split(at);
            }
        };
        self.rearrange(Some(said), split, window, cx);
    }

    /// Puts the readings of the group `id` into the one before it, whose id
    /// it says.
    pub(super) fn join_group(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        let groups = self.groups_now(self.editor.subject);
        let at = groups.iter().position(|group| group.id == id)?;
        let before = groups[at.checked_sub(1)?].id.clone();
        let said = label("components.editor.said.joined");
        let join = |arranged: &mut Arranged| arranged.join_before(at);
        self.rearrange(Some(said), join, window, cx);
        Some(before)
    }

    /// Groups the readings anew: a group a device, or what they tell.
    pub(super) fn group_by(&mut self, by_use: bool, window: &mut Window, cx: &mut Context<Self>) {
        let said = label("components.editor.said.grouped");
        let sort = |arranged: &mut Arranged| {
            if by_use {
                arranged.by_use();
            } else {
                arranged.by_device();
            }
        };
        self.rearrange(Some(said), sort, window, cx);
    }

    /// How `monitor` groups its readings: by use (true), by device, or
    /// otherwise.
    pub(super) fn grouped_by(&self, monitor: Monitor) -> Option<bool> {
        // What stands together, whatever its groups are kept under.
        let together = |arranged: &Arranged| {
            let groups = arranged.groups().iter();
            groups
                .map(|group| group.readings.clone())
                .collect::<Vec<_>>()
        };
        let now = self.arranged_now(monitor);
        let mut anew = now.clone();
        anew.by_device();
        if together(&anew) == together(&now) {
            return Some(false);
        }
        anew.by_use();
        (together(&anew) == together(&now)).then_some(true)
    }

    // ---- Tests -------------------------------------------------------------

    /// The groups as tests check them.
    pub(super) fn groups_test_state(&self, monitor: Monitor) -> Value {
        let shelves = self.shelves(monitor);
        json!(
            shelves
                .iter()
                .map(|shelf| json!({
                    "id": shelf.id,
                    "title": self.titled(monitor, shelf),
                    "readings": shelf.readings().iter().map(|of| of.text()).collect::<Vec<_>>(),
                    "names": shelf.items.iter().map(|item| &item.name).collect::<Vec<_>>(),
                }))
                .collect::<Vec<_>>()
        )
    }

    /// The readings `monitor` could show as well: whole ones, and the other
    /// rate of a pair of which it shows one.
    pub(super) fn unshown(&self, monitor: Monitor) -> Vec<Reading> {
        let arranged = self.arranged_now(monitor);
        self.editor_devices(monitor)
            .into_iter()
            .flat_map(|device| device.choices)
            .flat_map(|choice| {
                if !choice.on {
                    return vec![choice.reading];
                }
                let shown = choice.saved_as().find(|of| arranged.find(of).is_some());
                let halves = shown.map_or_else(Vec::new, Reading::halves);
                halves
                    .into_iter()
                    .filter(|half| arranged.find(half).is_none())
                    .collect()
            })
            .collect()
    }

    /// Shows `reading` as well: with those of its device where there are any,
    /// a rate after the other of its pair.
    pub(super) fn add_reading(
        &mut self,
        reading: &Reading,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let monitor = self.editor.subject;
        if reading.rate.is_some() {
            let beside = |arranged: &mut Arranged| {
                let place = match arranged.find(&reading.whole()) {
                    Some((group, at)) => Place::Into { group, at: at + 1 },
                    None => Place::Alone { before: usize::MAX },
                };
                arranged.put(reading, place);
            };
            return self.rearrange(None, beside, window, cx);
        }
        let device = self.device_of(monitor, reading);
        if let Some((mut device, at)) = device {
            let next = device.choices.swap_remove(at).next;
            self.choose_metrics(monitor, next, window, cx);
            self.notify_editor(cx);
        }
    }
}
