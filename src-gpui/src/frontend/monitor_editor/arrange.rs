//! Arranging what the monitor edited shows (`monitor_groups`): its groups and
//! their values as the stage and the page of groups have them, what is
//! dragged over either of them, and the changes both make. Something dragged
//! follows the pointer under a line that says where it would go; the monitor
//! itself changes only once it is let go.
use super::card::About;
use super::*;
use crate::frontend::layout::anchor_probe;
use crate::frontend::mirror::{PlacedAt as _, logical_key};
use crate::frontend::monitors::one_device;
use crate::frontend::monitors::{Part, captions, device_title, metric_color, mixed_title};
use crate::settings::{DesktopMonitor, MonitorGroup, Rate, TaskbarMonitor, desk_name_of};
use argus_view_logic::monitor_drop::{Rect, Scene, Target};
use argus_view_logic::monitor_groups::{Arranged, Kept, Place, bar_groups, desk_groups, kept};

/// How far the pointer goes before what it pressed is dragged.
const FIRM: f32 = 5.;
/// How far from the pointer what is dragged is named, and how wide that gets.
const GHOST: (f32, f32) = (14., 16.);
const GHOST_ROOM: f32 = 260.;
/// This near an end of the page of groups, a drag scrolls it.
const EDGE: Pixels = px(30.);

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
    first: usize,
    count: usize,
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

/// What letting go of what is dragged does.
enum Fate {
    Stays,
    Goes(Arranged),
    /// It is taken off the monitor.
    Off(Arranged),
}

/// Something pressed, and dragged once the pointer has gone far enough.
pub(super) struct Lifting {
    pub what: Subject,
    name: String,
    from: Point<Pixels>,
    at: Point<Pixels>,
    moved: bool,
    fate: Fate,
    /// Where it would go, in the window.
    line: Option<Rect>,
    says: String,
    /// It would go into a group of its own after all others.
    pub last: bool,
}

/// What the stage says of what was taken off.
fn said_of(name: String) -> String {
    tr!("components.editor.said.removed", name = name)
}

fn rect_of(at: Bounds<Pixels>, from: Point<Pixels>) -> Rect {
    let at = Bounds::new(at.origin + from, at.size);
    let [left, top, right, bottom] = [at.left(), at.top(), at.right(), at.bottom()].map(f32::from);
    Rect::new(left, top, right, bottom)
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
    fn groups_now(&self, monitor: Monitor) -> Vec<MonitorGroup> {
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
    fn arranged_now(&self, monitor: Monitor) -> Arranged {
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
    fn keep_arranged(
        &mut self,
        monitor: Monitor,
        arranged: Arranged,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if arranged == self.arranged_now(monitor) {
            return false;
        }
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
        let patch = match monitor {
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
        };
        self.change_monitor(patch, window, cx);
        self.notify_editor(cx);
        true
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

    // ---- Dragging ----------------------------------------------------------

    /// Has `button`, which stands for `what` and is called `name`, dragged
    /// and moved with the arrow keys; a click opens the card of `opens`
    /// beside it, whom tests and the focus know as `anchor`.
    pub(super) fn holds(
        &self,
        button: Button,
        what: Subject,
        opens: Subject,
        name: String,
        anchor: SharedString,
        cx: &Context<Self>,
    ) -> Button {
        let (lifted, called) = (what.clone(), name.clone());
        button
            .track_focus(&self.focus_for(&anchor, cx))
            .accessibility_label(name)
            .child(anchor_probe(anchor.clone(), self.nav.anchors.clone()))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    this.take_hold(lifted.clone(), called.clone(), event.position, cx);
                    // Not what lies under it as well.
                    cx.stop_propagation();
                }),
            )
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                if this.click_dropped(event) {
                    return;
                }
                let keyboard = matches!(event, ClickEvent::Keyboard(_));
                let about = About::Held(opens.clone());
                this.open_card(about, anchor.to_string(), keyboard, window, cx);
            }))
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                if event.keystroke.modifiers.modified() {
                    return;
                }
                match logical_key(&event.keystroke.key) {
                    "left" | "up" => this.step_subject(&what, false, window, cx),
                    "right" | "down" => this.step_subject(&what, true, window, cx),
                    "delete" => this.take_off(&what, window, cx),
                    _ => return,
                }
                cx.stop_propagation();
            }))
    }

    /// `what`, called `name`, was pressed at `at`: it may be dragged.
    pub(super) fn take_hold(
        &mut self,
        what: Subject,
        name: String,
        at: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        self.editor.dropped = false;
        self.editor.lifting = Some(Lifting {
            what,
            name,
            from: at,
            at,
            moved: false,
            fate: Fate::Stays,
            line: None,
            says: String::new(),
            last: false,
        });
        self.notify_editor(cx);
    }

    /// Whether the click just made is the end of a drag, and no more than
    /// that.
    pub(super) fn click_dropped(&mut self, event: &ClickEvent) -> bool {
        let dropped = std::mem::take(&mut self.editor.dropped);
        dropped && !matches!(event, ClickEvent::Keyboard(_))
    }

    /// What is dragged, once it is.
    pub(super) fn dragged(&self) -> Option<&Lifting> {
        self.editor.lifting.as_ref().filter(|lifting| lifting.moved)
    }

    /// Whether what is dragged is `reading`, or the pair it is of.
    pub(super) fn drags(&self, reading: &Reading) -> bool {
        self.dragged().is_some_and(|lifting| match &lifting.what {
            Subject::Reading(of) => of == reading || *of == reading.whole(),
            Subject::Group(_) => false,
        })
    }

    /// The groups of the page of groups and their rows, in the window, and
    /// the box for a new one.
    fn board_rects(&self, shelves: &[Shelf]) -> (Vec<Laid>, Option<Bounds<Pixels>>) {
        let anchors = self.nav.anchors.borrow();
        let found = shelves.iter().enumerate().filter_map(|(index, shelf)| {
            let at = anchors.get(format!("board-group-{}", shelf.id).as_str())?;
            let units = shelf.items.iter().enumerate().filter_map(|(first, item)| {
                let key = format!("board-{}", item.reading.text());
                Some(Unit {
                    first,
                    count: 1,
                    reading: item.reading.clone(),
                    saved: item.saved.clone(),
                    at: *anchors.get(key.as_str())?,
                })
            });
            Some(Laid {
                index,
                at: *at,
                units: units.collect(),
            })
        });
        (found.collect(), anchors.get("board-new").copied())
    }

    /// Follows the pointer with what is dragged.
    pub(super) fn follow_lift(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(mut lifting) = self.editor.lifting.take() else {
            return;
        };
        lifting.at = at;
        let gone = at - lifting.from;
        if !lifting.moved && f32::from(gone.x).hypot(f32::from(gone.y)) >= FIRM {
            lifting.moved = true;
            self.editor.card = None;
            self.editor.said = None;
            self.follow_hint(tour::Hint::Group);
        }
        if lifting.moved {
            self.aim(&mut lifting);
            self.notify_editor(cx);
        }
        self.editor.lifting = Some(lifting);
    }

    /// Scrolls the page of groups while something is dragged near either end
    /// of it.
    pub(super) fn scroll_lift(&mut self, window: &Window) {
        let handle = &self.editor.scroll;
        let (view, offset) = (handle.bounds(), handle.offset());
        let Some(at) = self.dragged().map(|lifting| lifting.at) else {
            return;
        };
        if self.editor.sheet != Sheet::Order || !view.contains(&at) {
            return;
        }
        let past =
            (at.y - view.bottom() + EDGE).max(px(0.)) + (at.y - view.top() - EDGE).min(px(0.));
        let wanted = (offset.y - past * 0.3).clamp(-handle.max_offset().y, px(0.));
        if (wanted - offset.y).abs() < px(0.5) {
            return;
        }
        handle.set_offset(point(offset.x, wanted));
        window.request_animation_frame();
        if let Some(mut lifting) = self.editor.lifting.take() {
            self.aim(&mut lifting);
            self.editor.lifting = Some(lifting);
        }
    }

    /// Finds out where what is dragged would go.
    fn aim(&self, lifting: &mut Lifting) {
        let monitor = self.editor.subject;
        let shelves = self.shelves(monitor);
        let arranged = self.arranged_now(monitor);
        lifting.line = None;
        lifting.last = false;
        lifting.fate = Fate::Stays;
        let (within, plus, monitor_at) = {
            let anchors = self.nav.anchors.borrow();
            let holds = |key: &str| anchors.get(key).is_some_and(|of| of.contains(&lifting.at));
            let from = anchors.get("editor-monitor").map(|of| of.origin);
            (holds("editor-stage"), holds("editor-plus"), from)
        };
        let on_board = self.editor.sheet == Sheet::Order && !within;
        let (laid, new, from) = if on_board {
            let (laid, new) = self.board_rects(&shelves);
            let holds = new.is_some_and(|new| new.contains(&lifting.at));
            (laid, holds, Point::default())
        } else {
            let from = monitor_at.unwrap_or_default();
            (self.laid(monitor, &shelves), plus, from)
        };
        let groups = laid
            .iter()
            .map(|laid| rect_of(laid.at, from))
            .collect::<Vec<_>>();
        let values = laid
            .iter()
            .map(|laid| {
                let units = laid.units.iter();
                units.map(|unit| rect_of(unit.at, from)).collect()
            })
            .collect::<Vec<Vec<_>>>();
        let at = (f32::from(lifting.at.x), f32::from(lifting.at.y));
        let scene = groups
            .iter()
            .copied()
            .reduce(|all, group| all.with(&group))
            .map(|whole| Scene {
                whole,
                groups: &groups,
                values: &values,
                // The taskbar's picture is not mirrored.
                mirrored: gpui_kit::gpui::is_right_to_left_interface()
                    && (on_board || monitor == Monitor::Desktop),
            });
        let before = |place: usize| laid.get(place).map_or(shelves.len(), |laid| laid.index);
        let shown = match &lifting.what {
            Subject::Reading(reading) => arranged.find(reading).is_some(),
            Subject::Group(_) => true,
        };
        let mut moved = arranged.clone();
        let mut says = "components.editor.drag.move";
        let mut into = None;
        match &lifting.what {
            Subject::Reading(reading) => {
                let target = if new {
                    None
                } else {
                    scene.as_ref().and_then(|scene| scene.reading(at))
                };
                let place = match target {
                    Some(Target {
                        place: Place::Alone { before: place },
                        ..
                    }) => Place::Alone {
                        before: before(place),
                    },
                    Some(Target {
                        place: Place::Into { group, at },
                        ..
                    }) => {
                        let laid = &laid[group];
                        let place = match laid.units.get(at) {
                            Some(unit) => unit.first,
                            None => laid.units.last().map_or(0, |unit| unit.first + unit.count),
                        };
                        Place::Into {
                            group: laid.index,
                            at: place,
                        }
                    }
                    None if new || (scene.is_none() && within) => Place::Alone {
                        before: shelves.len(),
                    },
                    None => {
                        return self.aim_away(lifting, moved, shown);
                    }
                };
                lifting.last = new;
                lifting.line = target.map(|target| target.line);
                match place {
                    Place::Alone { .. } => says = "components.editor.drag.alone",
                    Place::Into { group, .. } => {
                        let here = arranged.find(reading).map(|(group, _)| group);
                        if here != Some(group) {
                            into = Some(self.titled(monitor, &shelves[group]));
                        }
                    }
                }
                moved.put(reading, place);
            }
            Subject::Group(id) => {
                let target = scene.as_ref().and_then(|scene| scene.group(at));
                let Some(target) = target else {
                    if new {
                        lifting.says = label("components.editor.drag.where");
                        return;
                    }
                    return self.aim_away(lifting, moved, shown);
                };
                lifting.line = Some(target.line);
                let groups = arranged.groups();
                if let Some(from) = groups.iter().position(|group| group.id == *id) {
                    moved.move_group(from, before(target.place));
                }
            }
        }
        if moved == arranged {
            lifting.line = None;
            lifting.last = false;
            lifting.says = label("components.editor.drag.where");
            return;
        }
        lifting.says = match into {
            Some(name) => tr!("components.editor.drag.into", name = name),
            None => label(says),
        };
        lifting.fate = Fate::Goes(moved);
    }

    /// What is dragged is away from everything: let go, it is taken off,
    /// unless it was not `shown` to begin with.
    fn aim_away(&self, lifting: &mut Lifting, mut left: Arranged, shown: bool) {
        if !shown {
            lifting.says = label("components.editor.drag.where");
            return;
        }
        match &lifting.what {
            Subject::Reading(reading) => left.remove(reading),
            Subject::Group(id) => {
                if let Some(at) = left.groups().iter().position(|group| group.id == *id) {
                    left.remove_group(at);
                }
            }
        }
        lifting.says = label("components.editor.drag.off");
        lifting.fate = Fate::Off(left);
    }

    /// Lets go of what is dragged where it is; says whether anything was.
    pub(super) fn drop_lift(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(lifting) = self.editor.lifting.take() else {
            return false;
        };
        self.editor.dropped = lifting.moved;
        let monitor = self.editor.subject;
        match lifting.fate {
            _ if !lifting.moved => {}
            Fate::Stays => {}
            Fate::Goes(arranged) => {
                self.keep_arranged(monitor, arranged, window, cx);
            }
            Fate::Off(arranged) => {
                let said = said_of(lifting.name);
                if self.keep_arranged(monitor, arranged, window, cx) {
                    self.say(said, cx);
                }
            }
        }
        true
    }

    /// Puts what is dragged back; says whether anything was.
    pub(super) fn cancel_lift(&mut self) -> bool {
        let dragged = self.dragged().is_some();
        if dragged {
            self.editor.lifting = None;
            self.editor.dropped = true;
        }
        dragged
    }

    /// What is dragged beside the pointer, and the line where it would go.
    pub(super) fn lift_layer(&self, window: &Window) -> Option<AnyElement> {
        let lifting = self.dragged()?;
        let p = self.nav.palette;
        let view = window.viewport_size();
        let off = matches!(lifting.fate, Fate::Off(_));
        let line = lifting.line.map(|line| {
            let thick = 3.;
            let (width, height) = (line.right - line.left, line.bottom - line.top);
            div()
                .absolute()
                .left_at(px(line.left - if width < 1. { thick / 2. } else { 0. }))
                .top(px(line.top - if height < 1. { thick / 2. } else { 0. }))
                .w(px(width.max(thick)))
                .h(px(height.max(thick)))
                .rounded(px(thick / 2.))
                .bg(p.accent)
        });
        let left = f32::from(lifting.at.x) + GHOST.0;
        let left = left.min(f32::from(view.width) - GHOST_ROOM).max(0.);
        let top = f32::from(lifting.at.y) + GHOST.1;
        let top = top.min(f32::from(view.height) - 56.).max(0.);
        let ghost = div()
            .absolute()
            .left_at(px(left))
            .top(px(top))
            .max_w(px(GHOST_ROOM))
            .px(px(10.))
            .py(px(6.))
            .flex()
            .flex_col()
            .rounded(px(6.))
            .border_1()
            .border_color(if off { p.danger } else { p.accent })
            .bg(widgets::solid(p.flyout))
            .text_color(p.ink)
            .child(
                div()
                    .truncate()
                    .font_weight(theme::LABEL_WEIGHT)
                    .child(lifting.name.clone()),
            )
            .child(
                div()
                    .truncate()
                    .text_size(theme::font(12.))
                    .text_color(if off { p.danger } else { p.muted })
                    .child(lifting.says.clone()),
            );
        Some(
            deferred(
                anchored().position(point(px(0.), px(0.))).child(
                    div()
                        .id("editor-lift")
                        .w(view.width)
                        .h(view.height)
                        .cursor_grabbing()
                        .children(line)
                        .child(ghost),
                ),
            )
            .with_priority(gpui_kit::base::POPUP_PRIORITY - 1)
            .into_any_element(),
        )
    }

    /// The groups as tests check them, and what is dragged.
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

    pub(super) fn drag_test_state(&self) -> Value {
        let Some(lifting) = self.dragged() else {
            return Value::Null;
        };
        json!({
            "name": lifting.name,
            "says": lifting.says,
            "line": lifting.line.is_some(),
            "goes": match lifting.fate {
                Fate::Stays => "nowhere",
                Fate::Goes(_) => "there",
                Fate::Off(_) => "off",
            },
        })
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
