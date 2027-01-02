//! The history page's presets: named layouts of its lanes, shown as tabs.
//! The built-in ones follow the devices there are and what was recorded of
//! them; the user's own are made from a layout on screen. Every change to a
//! layout is kept with its preset at once, apart from its default, so that
//! the default can always be given back.
//!
//! A preset left as it was keeps nothing: its lanes are its default's, which
//! grows with the readings recorded. What is kept of a changed one is its
//! lanes and its table's order, each only where it differs.
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

/// The most presets of one's own, lanes in one, and characters in a name.
pub const MAX_OWN: usize = 60;
pub const MAX_LANES: usize = 24;
pub const MAX_NAME: usize = 32;

/// How much of the lanes' height two layouts may differ by and still be the
/// same one.
const SAME_SHARE: f32 = 0.004;

/// A lane of a layout: its reading, the one laid over it, and its share of
/// the lanes' height against the others'.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Lane {
    pub reading: String,
    #[serde(default)]
    pub overlay: Option<String>,
    #[serde(default = "whole")]
    pub weight: f32,
}

fn whole() -> f32 {
    1.
}

impl Lane {
    pub fn new(reading: &str, overlay: Option<&str>, weight: f32) -> Self {
        Self {
            reading: reading.into(),
            overlay: overlay.map(str::to_owned),
            weight,
        }
    }
}

/// The process table's order: a column's id and whether it descends, as
/// `tableSort.history` keeps it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Order {
    pub id: String,
    pub desc: bool,
}

impl Order {
    fn down(id: &str) -> Self {
        Self {
            id: id.into(),
            desc: true,
        }
    }
}

/// What a preset shows.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Layout {
    pub lanes: Vec<Lane>,
    pub sort: Order,
}

/// What a built-in preset is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Overview,
    Cpu,
    Memory,
    Disk,
    Network,
    Gpu,
    Npu,
    Battery,
}

/// A built-in preset on this machine.
#[derive(Clone, Debug, PartialEq)]
pub struct BuiltIn {
    /// `cpu`, or with several adapters `gpu.<id>`.
    pub id: String,
    pub kind: Kind,
    /// The reading whose name, colour and value its tab shows; the overview
    /// has none.
    pub lead: Option<String>,
    pub default: Layout,
}

/// What the machine has for the built-in presets to show.
#[derive(Default)]
pub struct Machine<'a> {
    /// The readings recorded, by id.
    pub recorded: Vec<&'a str>,
    /// Each graphics adapter and NPU by its id (the `<id>` of
    /// `gpu.<id>.util`), as the performance page numbers them.
    pub gpus: Vec<&'a str>,
    pub npus: Vec<&'a str>,
    /// Whether there is an NPU at all, recorded by adapter or not.
    pub npu: bool,
    /// The disk Windows is on, by its id.
    pub system_disk: Option<&'a str>,
    /// Whether there is a battery: a desktop's presets leave it out even
    /// where one was recorded before.
    pub battery: bool,
}

impl Machine<'_> {
    fn has(&self, reading: &str) -> bool {
        self.recorded.contains(&reading)
    }

    /// A lane of `reading` with `overlay` over it, of those recorded: the
    /// overlay alone where only that is, and no lane without either.
    fn lane(&self, reading: &str, overlay: Option<&str>, weight: f32) -> Option<Lane> {
        let overlay = overlay.filter(|id| self.has(id));
        if self.has(reading) {
            return Some(Lane::new(reading, overlay, weight));
        }
        overlay.map(|id| Lane::new(id, None, weight))
    }
}

/// The built-in presets there are on `machine`, in their usual order, each
/// with the lanes it shows unless changed. What a preset is about leads it,
/// recorded or not; the rest only where it was recorded, so that no lane is
/// there for nothing.
pub fn built_in(machine: &Machine<'_>) -> Vec<BuiltIn> {
    let preset = |id: &str, kind, lead: &str, lanes: Vec<Option<Lane>>, sort: &str| BuiltIn {
        id: id.into(),
        kind,
        lead: Some(lead.into()),
        default: Layout {
            lanes: lanes.into_iter().flatten().collect(),
            sort: Order::down(sort),
        },
    };
    let first = |reading: &str, overlay: Option<&str>, weight: f32| {
        Some(Lane::new(
            reading,
            overlay.filter(|id| machine.has(id)),
            weight,
        ))
    };
    let mut out = vec![
        BuiltIn {
            id: "overview".into(),
            kind: Kind::Overview,
            lead: None,
            default: Layout {
                lanes: ["cpu", "memUsed", "disk", "network", "gpu"]
                    .map(|reading| Lane::new(reading, None, 1.))
                    .to_vec(),
                sort: Order::down("cpu"),
            },
        },
        preset(
            "cpu",
            Kind::Cpu,
            "cpu",
            vec![
                first("cpu", Some("cpuTemp"), 1.4),
                machine.lane("cpuClock", Some("cpuPower"), 1.),
            ],
            "cpu",
        ),
        preset(
            "memory",
            Kind::Memory,
            "memUsed",
            vec![
                first("memUsed", None, 1.),
                machine.lane("commitUsed", None, 1.),
            ],
            "mem",
        ),
        preset(
            "disk",
            Kind::Disk,
            "disk",
            vec![
                first("disk", None, 1.),
                machine.system_disk.and_then(|id| {
                    let response = format!("disk.{id}.response");
                    machine.lane(&format!("disk.{id}.active"), Some(&response), 1.)
                }),
            ],
            "disk",
        ),
        preset(
            "network",
            Kind::Network,
            "network",
            vec![first("network", None, 1.)],
            "net",
        ),
    ];
    let several = machine.gpus.len() > 1;
    let adapters = if machine.gpus.is_empty() {
        vec![None]
    } else {
        machine.gpus.iter().map(|id| Some(*id)).collect()
    };
    for adapter in adapters {
        let key = |part: &str| format!("gpu.{}.{part}", adapter.unwrap_or_default());
        let (id, lead) = match adapter {
            Some(id) if several => (format!("gpu.{id}"), key("util")),
            _ => ("gpu".into(), "gpu".into()),
        };
        let (temp, memory, power) = (key("temp"), key("dedicated"), key("power"));
        out.push(preset(
            &id,
            Kind::Gpu,
            &lead,
            vec![
                first(&lead, Some(&temp), 1.2),
                machine.lane(&memory, Some(&power), 1.),
            ],
            "gpu",
        ));
    }
    let npu =
        |id: &str, lead: &str| preset(id, Kind::Npu, lead, vec![first(lead, None, 1.)], "npu");
    if machine.npus.len() > 1 {
        for id in &machine.npus {
            out.push(npu(&format!("npu.{id}"), &format!("npu.{id}.util")));
        }
    } else if machine.npu {
        out.push(npu("npu", "npu"));
    }
    if machine.battery {
        out.push(preset(
            "battery",
            Kind::Battery,
            "battery",
            vec![first("battery", Some("batteryRate"), 1.)],
            "power",
        ));
    }
    out
}

/// Whether two lists of lanes look the same: the same readings in the same
/// order, sharing the height alike.
pub fn same_lanes(a: &[Lane], b: &[Lane]) -> bool {
    let total = |lanes: &[Lane]| lanes.iter().map(|lane| lane.weight).sum::<f32>().max(1e-3);
    let (all_a, all_b) = (total(a), total(b));
    a.len() == b.len()
        && a.iter().zip(b).all(|(a, b)| {
            a.reading == b.reading
                && a.overlay == b.overlay
                && (a.weight / all_a - b.weight / all_b).abs() < SAME_SHARE
        })
}

/// What was changed of a preset: each half only where it differs from the
/// default.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Change {
    #[serde(skip_serializing_if = "Option::is_none")]
    lanes: Option<Vec<Lane>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    sort: Option<Order>,
}

impl Change {
    fn is_empty(&self) -> bool {
        self.lanes.is_none() && self.sort.is_none()
    }

    fn over(&self, default: &Layout) -> Layout {
        Layout {
            lanes: self.lanes.clone().unwrap_or_else(|| default.lanes.clone()),
            sort: self.sort.clone().unwrap_or_else(|| default.sort.clone()),
        }
    }

    /// Takes `lanes` as what the preset shows over `default`. Whether that
    /// is another layout than before.
    fn keep_lanes(&mut self, default: &Layout, lanes: &[Lane]) -> bool {
        let before = self.lanes.as_deref().unwrap_or(&default.lanes);
        if same_lanes(before, lanes) {
            return false;
        }
        self.lanes = (!same_lanes(&default.lanes, lanes)).then(|| lanes.to_vec());
        true
    }

    fn keep_sort(&mut self, default: &Layout, sort: &Order) -> bool {
        let before = self.sort.as_ref().unwrap_or(&default.sort);
        if before == sort {
            return false;
        }
        self.sort = (default.sort != *sort).then(|| sort.clone());
        true
    }
}

/// A preset of one's own.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Own {
    id: String,
    name: String,
    /// What it goes back to: the layout it was made from, or the one made
    /// its default since.
    default: Layout,
    #[serde(default, skip_serializing_if = "Change::is_empty")]
    change: Change,
}

/// A preset as its tab and the menus show it.
#[derive(Clone, Debug, PartialEq)]
pub struct Tab {
    pub id: String,
    /// Its own name; a built-in one goes by its reading's.
    pub name: Option<String>,
    pub kind: Option<Kind>,
    pub lead: Option<String>,
    /// Whether its lanes differ from its default's.
    pub changed: bool,
    /// Kept out of the tabs (built-in ones only).
    pub hidden: bool,
}

/// The presets as the preferences keep them (`history.presets`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Presets {
    /// The one chosen last; none before the first choice.
    current: Option<String>,
    /// The built-in ones' order, once rearranged, with those not on this
    /// machine now where they were.
    order: Vec<String>,
    hidden: Vec<String>,
    changes: BTreeMap<String, Change>,
    own: Vec<Own>,
    /// Whether it was said that changes are kept by themselves.
    pub told: bool,
}

/// The preset shown first.
const START: &str = "cpu";

impl Presets {
    /// What the preferences hold: `saved`, or for a profile from before there
    /// were presets, the one layout it had (`lanes`, `sort`). That becomes a
    /// preset of its own, called `name` and shown, unless it is the layout
    /// every profile began with. Entries that do not read are left out.
    pub fn load(saved: &Value, lanes: &Value, sort: &Value, name: &str) -> Self {
        let order = Order::deserialize(sort).ok();
        let Some(map) = saved.as_object() else {
            let lanes = read_lanes(lanes);
            let mut presets = Self::default();
            if !lanes.is_empty() && !first_layout(&lanes) {
                let sort = order.unwrap_or_else(|| Order::down("cpu"));
                presets.create(Layout { lanes, sort }, name);
            } else if let Some(sort) = order.filter(|sort| *sort != Order::down("cpu")) {
                let change = Change {
                    lanes: None,
                    sort: Some(sort),
                };
                presets.changes.insert(START.into(), change);
            }
            return presets;
        };
        let strings = |key: &str| {
            let list = map.get(key).and_then(Value::as_array);
            let mut out: Vec<String> = Vec::new();
            for id in list.into_iter().flatten().filter_map(Value::as_str) {
                if !out.iter().any(|known| known == id) {
                    out.push(id.to_owned());
                }
            }
            out
        };
        let change = |saved: &Value| Change {
            lanes: Some(read_lanes(&saved["lanes"])).filter(|lanes| !lanes.is_empty()),
            sort: Order::deserialize(&saved["sort"]).ok(),
        };
        let changes = map
            .get("changes")
            .and_then(Value::as_object)
            .into_iter()
            .flatten()
            .map(|(id, saved)| (id.clone(), change(saved)))
            .filter(|(_, change)| !change.is_empty())
            .collect();
        let mut own: Vec<Own> = Vec::new();
        let list = map.get("own").and_then(Value::as_array);
        for saved in list.into_iter().flatten().take(MAX_OWN) {
            let lanes = read_lanes(&saved["default"]["lanes"]);
            let (Some(id), Some(name)) = (saved["id"].as_str(), saved["name"].as_str()) else {
                continue;
            };
            if lanes.is_empty() || own.iter().any(|known| known.id == id) {
                continue;
            }
            own.push(Own {
                id: id.to_owned(),
                name: clean_name(name).unwrap_or_else(|| id.to_owned()),
                default: Layout {
                    lanes,
                    sort: Order::deserialize(&saved["default"]["sort"])
                        .unwrap_or_else(|_| Order::down("cpu")),
                },
                change: change(&saved["change"]),
            });
        }
        Self {
            current: map.get("current").and_then(Value::as_str).map(Into::into),
            order: strings("order"),
            hidden: strings("hidden"),
            changes,
            own,
            told: map.get("told").and_then(Value::as_bool).unwrap_or(false),
        }
    }

    /// What `load` reads back: only what was chosen.
    pub fn saved(&self) -> Value {
        let mut map = serde_json::Map::new();
        let mut put = |key: &str, there: bool, value: Value| {
            if there {
                map.insert(key.into(), value);
            }
        };
        put(
            "current",
            self.current.is_some(),
            self.current.clone().into(),
        );
        put("order", !self.order.is_empty(), self.order.clone().into());
        put(
            "hidden",
            !self.hidden.is_empty(),
            self.hidden.clone().into(),
        );
        put(
            "changes",
            !self.changes.is_empty(),
            serde_json::to_value(&self.changes).unwrap_or_default(),
        );
        put(
            "own",
            !self.own.is_empty(),
            serde_json::to_value(&self.own).unwrap_or_default(),
        );
        put("told", self.told, true.into());
        Value::Object(map)
    }

    /// The built-in presets in the order of their tabs: as rearranged, those
    /// new since after the one they usually follow.
    fn ordered<'a>(&self, built: &'a [BuiltIn]) -> Vec<&'a BuiltIn> {
        let mut out: Vec<&BuiltIn> = self
            .order
            .iter()
            .filter_map(|id| built.iter().find(|preset| preset.id == *id))
            .collect();
        for (at, preset) in built.iter().enumerate() {
            if out.iter().any(|known| known.id == preset.id) {
                continue;
            }
            let after = built[..at]
                .iter()
                .rev()
                .find_map(|before| out.iter().position(|known| known.id == before.id));
            out.insert(after.map_or(0, |after| after + 1), preset);
        }
        out
    }

    /// Every preset there is on this machine, the built-in ones first.
    pub fn all(&self, built: &[BuiltIn]) -> Vec<Tab> {
        let shipped = self.ordered(built).into_iter().map(|preset| Tab {
            id: preset.id.clone(),
            name: None,
            kind: Some(preset.kind),
            lead: preset.lead.clone(),
            changed: self.changed(built, &preset.id),
            hidden: self.hidden.contains(&preset.id),
        });
        let own = self.own.iter().map(|preset| Tab {
            id: preset.id.clone(),
            name: Some(preset.name.clone()),
            kind: None,
            lead: None,
            changed: preset.change.lanes.is_some(),
            hidden: false,
        });
        shipped.chain(own).collect()
    }

    /// The presets with a tab.
    pub fn shown(&self, built: &[BuiltIn]) -> Vec<Tab> {
        let mut tabs = self.all(built);
        // All hidden (a device that carried the last one is gone): all shown.
        if tabs.iter().any(|tab| !tab.hidden) {
            tabs.retain(|tab| !tab.hidden);
        }
        tabs
    }

    /// The preset on screen: the one chosen last, else, and while that one's
    /// device is away, the first there is a tab for.
    pub fn current(&self, built: &[BuiltIn]) -> String {
        let shown = self.shown(built);
        let has = |id: &str| shown.iter().any(|tab| tab.id == id);
        match &self.current {
            Some(id) if has(id) => id.clone(),
            _ if has(START) => START.into(),
            _ => shown
                .first()
                .map_or_else(|| START.into(), |tab| tab.id.clone()),
        }
    }

    /// The preset chosen last, whether or not it is there now.
    pub fn chosen(&self) -> Option<&str> {
        self.current.as_deref()
    }

    pub fn is_own(&self, id: &str) -> bool {
        self.own.iter().any(|preset| preset.id == id)
    }

    pub fn own_name(&self, id: &str) -> Option<&str> {
        self.own
            .iter()
            .find(|preset| preset.id == id)
            .map(|preset| preset.name.as_str())
    }

    fn default_of<'a>(&'a self, built: &'a [BuiltIn], id: &str) -> Option<&'a Layout> {
        built
            .iter()
            .find(|preset| preset.id == id)
            .map(|preset| &preset.default)
            .or_else(|| {
                let own = self.own.iter().find(|preset| preset.id == id)?;
                Some(&own.default)
            })
    }

    fn change_of(&self, id: &str) -> Option<&Change> {
        self.own
            .iter()
            .find(|preset| preset.id == id)
            .map(|preset| &preset.change)
            .or_else(|| self.changes.get(id))
    }

    /// What the preset shows.
    pub fn layout(&self, built: &[BuiltIn], id: &str) -> Option<Layout> {
        let default = self.default_of(built, id)?;
        Some(
            self.change_of(id)
                .map_or_else(|| default.clone(), |change| change.over(default)),
        )
    }

    /// Whether the preset's lanes are other than its default's.
    pub fn changed(&self, built: &[BuiltIn], id: &str) -> bool {
        let lanes = self
            .change_of(id)
            .and_then(|change| change.lanes.as_deref());
        // A default that has come to be what was arranged by hand.
        lanes.is_some_and(|lanes| {
            self.default_of(built, id)
                .is_none_or(|default| !same_lanes(&default.lanes, lanes))
        })
    }

    /// Whether `restore` would change anything.
    pub fn restorable(&self, id: &str) -> bool {
        self.change_of(id).is_some_and(|change| !change.is_empty())
    }

    /// Whether any built-in preset is changed, hidden or out of its place.
    pub fn built_in_touched(&self) -> bool {
        !self.changes.is_empty() || !self.hidden.is_empty() || !self.order.is_empty()
    }

    pub fn pick(&mut self, id: &str) {
        self.current = Some(id.into());
    }

    fn change<R>(&mut self, id: &str, edit: impl FnOnce(&mut Change) -> R) -> R {
        if let Some(own) = self.own.iter_mut().find(|preset| preset.id == id) {
            return edit(&mut own.change);
        }
        let mut change = self.changes.remove(id).unwrap_or_default();
        let out = edit(&mut change);
        if !change.is_empty() {
            self.changes.insert(id.into(), change);
        }
        out
    }

    /// The lanes were arranged another way: kept with the preset. Whether
    /// that is a change.
    pub fn keep_lanes(&mut self, built: &[BuiltIn], id: &str, lanes: &[Lane]) -> bool {
        let Some(default) = self.default_of(built, id).cloned() else {
            return false;
        };
        !lanes.is_empty() && self.change(id, |change| change.keep_lanes(&default, lanes))
    }

    /// The table was ordered another way: kept with the preset.
    pub fn keep_sort(&mut self, built: &[BuiltIn], id: &str, sort: &Order) -> bool {
        let Some(default) = self.default_of(built, id).cloned() else {
            return false;
        };
        self.change(id, |change| change.keep_sort(&default, sort))
    }

    /// Gives a preset its default layout back.
    pub fn restore(&mut self, id: &str) {
        self.change(id, |change| *change = Change::default());
    }

    /// Every built-in preset as it first was: shown, in place and unchanged.
    pub fn restore_built_in(&mut self) {
        self.changes.clear();
        self.hidden.clear();
        self.order.clear();
    }

    /// The layout of a preset of one's own becomes what it goes back to.
    pub fn make_default(&mut self, id: &str) {
        if let Some(own) = self.own.iter_mut().find(|preset| preset.id == id) {
            own.default = own.change.over(&own.default);
            own.change = Change::default();
        }
    }

    pub fn full(&self) -> bool {
        self.own.len() >= MAX_OWN
    }

    /// A preset of `layout` called `name`, last and on screen. Its id, or
    /// none where there are as many as there may be.
    pub fn create(&mut self, layout: Layout, name: &str) -> Option<String> {
        if self.full() || layout.lanes.is_empty() {
            return None;
        }
        // Not one given before: what was kept for a preset deleted and
        // brought back (`undo`) is never another's.
        let last = self
            .own
            .iter()
            .filter_map(|preset| preset.id.strip_prefix("own.")?.parse::<u64>().ok())
            .max()
            .unwrap_or(0);
        let id = format!("own.{}", last + 1);
        self.own.push(Own {
            id: id.clone(),
            name: clean_name(name).unwrap_or_else(|| id.clone()),
            default: layout,
            change: Change::default(),
        });
        self.current = Some(id.clone());
        Some(id)
    }

    /// The first of `name(1)`, `name(2)` … that no preset goes by.
    pub fn free_name(&self, name: impl Fn(usize) -> String) -> String {
        (1..)
            .map(name)
            .take(MAX_OWN + 1)
            .find(|name| self.own.iter().all(|preset| preset.name != *name))
            .unwrap_or_default()
    }

    /// Renames a preset of one's own; an empty name leaves it as it was.
    pub fn rename(&mut self, id: &str, name: &str) -> bool {
        let Some(name) = clean_name(name) else {
            return false;
        };
        match self.own.iter_mut().find(|preset| preset.id == id) {
            Some(own) if own.name != name => {
                own.name = name;
                true
            }
            _ => false,
        }
    }

    /// Whether a tab can go: another has to stay.
    pub fn can_drop(&self, built: &[BuiltIn], id: &str) -> bool {
        self.shown(built).iter().any(|tab| tab.id != id)
    }

    /// Deletes a preset of one's own, or takes a built-in one's tab away
    /// (its layout is kept). The tab beside it comes on screen if it was.
    pub fn drop_tab(&mut self, built: &[BuiltIn], id: &str) -> bool {
        if !self.can_drop(built, id) {
            return false;
        }
        if self.current(built) == id {
            let shown = self.shown(built);
            let at = shown.iter().position(|tab| tab.id == id).unwrap_or(0);
            let next = shown.get(at + 1).or(at.checked_sub(1).map(|at| &shown[at]));
            self.current = next.map(|tab| tab.id.clone());
        }
        let count = self.own.len();
        self.own.retain(|preset| preset.id != id);
        if self.own.len() == count && !self.hidden.iter().any(|known| known == id) {
            self.hidden.push(id.into());
        }
        true
    }

    /// Gives a hidden built-in preset its tab back.
    pub fn show(&mut self, id: &str) {
        self.hidden.retain(|known| known != id);
    }

    /// The tabs of one kind (`shown`, all built-in or all one's own) were
    /// dragged into this order; those without a tab keep their places.
    pub fn arrange(&mut self, built: &[BuiltIn], shown: &[String]) {
        if shown.iter().all(|id| self.is_own(id)) {
            let turn = |preset: &Own| shown.iter().position(|id| *id == preset.id);
            self.own
                .sort_by_key(|preset| turn(preset).unwrap_or(usize::MAX));
            return;
        }
        // Those not on this machine now stay where they were kept.
        let mut order: Vec<String> = self
            .ordered(built)
            .into_iter()
            .map(|preset| preset.id.clone())
            .collect();
        for (at, id) in self.order.iter().enumerate() {
            if !order.contains(id) {
                order.insert(at.min(order.len()), id.clone());
            }
        }
        let mut next = shown.iter();
        for slot in &mut order {
            if shown.contains(slot)
                && let Some(id) = next.next()
            {
                slot.clone_from(id);
            }
        }
        let usual: Vec<&String> = built.iter().map(|preset| &preset.id).collect();
        self.order = if order.iter().collect::<Vec<_>>() == usual {
            Vec::new()
        } else {
            order
        };
    }
}

/// The lanes of a saved layout: as `history.lanes` has always kept them.
pub fn read_lanes(saved: &Value) -> Vec<Lane> {
    let list = saved.as_array().into_iter().flatten();
    list.filter_map(|lane| Lane::deserialize(lane).ok())
        .filter(|lane| !lane.reading.is_empty())
        .map(|lane| Lane {
            overlay: lane.overlay.filter(|id| *id != lane.reading),
            weight: if lane.weight.is_finite() {
                lane.weight.clamp(0.1, 10.)
            } else {
                1.
            },
            reading: lane.reading,
        })
        .take(MAX_LANES)
        .collect()
}

/// Whether these are the lanes every profile began with before there were
/// presets: CPU, with its temperature over it once that was recorded. They
/// were saved with the first click on the page.
fn first_layout(lanes: &[Lane]) -> bool {
    matches!(lanes, [lane] if lane.reading == "cpu"
        && lane.overlay.as_deref().is_none_or(|id| id == "cpuTemp"))
}

/// A name as kept: on one line, no longer than `MAX_NAME`; none when empty.
fn clean_name(typed: &str) -> Option<String> {
    let words = typed.split_whitespace().collect::<Vec<_>>().join(" ");
    let name: String = words.chars().take(MAX_NAME).collect();
    let name = name.trim_end().to_owned();
    (!name.is_empty()).then_some(name)
}

#[cfg(test)]
mod tests {
    use super::{BuiltIn, Lane, Layout, Machine, Order, Presets, built_in, same_lanes};
    use serde_json::{Value, json};

    fn laptop() -> Vec<BuiltIn> {
        built_in(&Machine {
            recorded: vec![
                "cpuTemp",
                "cpuClock",
                "cpuPower",
                "commitUsed",
                "disk.a.active",
                "disk.a.response",
                "gpu.x.temp",
                "gpu.x.dedicated",
                "gpu.x.power",
                "batteryRate",
            ],
            gpus: vec!["x"],
            system_disk: Some("a"),
            battery: true,
            ..Default::default()
        })
    }

    fn ids(presets: &Presets, built: &[BuiltIn]) -> Vec<String> {
        presets.shown(built).into_iter().map(|tab| tab.id).collect()
    }

    fn lanes(layout: &Layout) -> Vec<(&str, Option<&str>)> {
        layout
            .lanes
            .iter()
            .map(|lane| (lane.reading.as_str(), lane.overlay.as_deref()))
            .collect()
    }

    #[test]
    fn defaults_show_what_was_recorded_and_no_empty_lanes() {
        let built = laptop();
        let of = |id: &str| &built.iter().find(|preset| preset.id == id).unwrap().default;
        assert_eq!(
            lanes(of("cpu")),
            [("cpu", Some("cpuTemp")), ("cpuClock", Some("cpuPower"))]
        );
        assert_eq!(
            lanes(of("disk")),
            [("disk", None), ("disk.a.active", Some("disk.a.response"))]
        );
        assert_eq!(
            lanes(of("gpu")),
            [
                ("gpu", Some("gpu.x.temp")),
                ("gpu.x.dedicated", Some("gpu.x.power"))
            ]
        );
        assert_eq!(lanes(of("battery")), [("battery", Some("batteryRate"))]);
        // Nothing recorded yet: each shows what it is about.
        let bare = built_in(&Machine::default());
        assert_eq!(
            bare.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(),
            ["overview", "cpu", "memory", "disk", "network", "gpu"]
        );
        for preset in &bare[1..] {
            assert_eq!(
                lanes(&preset.default),
                [(preset.lead.as_deref().unwrap(), None)]
            );
        }
        // Only the overlay was recorded: a lane of its own.
        let power = built_in(&Machine {
            recorded: vec!["cpuPower"],
            ..Default::default()
        });
        assert_eq!(
            lanes(&power[1].default),
            [("cpu", None), ("cpuPower", None)]
        );
    }

    #[test]
    fn a_machine_without_a_battery_has_no_battery_preset() {
        let built = built_in(&Machine {
            recorded: vec!["battery", "batteryRate"],
            ..Default::default()
        });
        let presets = Presets::default();
        assert!(presets.all(&built).iter().all(|tab| tab.id != "battery"));
        // Chosen on a laptop's profile: the start preset stands in, and the
        // choice is kept for when the battery is back.
        let mut presets = Presets::default();
        presets.pick("battery");
        assert_eq!(presets.current(&built), "cpu");
        assert_eq!(presets.chosen(), Some("battery"));
        assert_eq!(presets.current(&laptop()), "battery");
    }

    #[test]
    fn each_of_several_adapters_has_a_preset() {
        let built = built_in(&Machine {
            recorded: vec!["gpu.x.util", "gpu.y.util", "gpu.y.temp"],
            gpus: vec!["x", "y"],
            npus: vec!["n", "m"],
            npu: true,
            ..Default::default()
        });
        let gpus: Vec<&str> = built[5..].iter().map(|p| p.id.as_str()).collect();
        assert_eq!(gpus, ["gpu.x", "gpu.y", "npu.n", "npu.m"]);
        assert_eq!(
            lanes(&built[6].default),
            [("gpu.y.util", Some("gpu.y.temp"))]
        );
        assert_eq!(built[7].lead.as_deref(), Some("npu.n.util"));
    }

    #[test]
    fn changes_are_kept_apart_and_given_back() {
        let built = laptop();
        let mut presets = Presets::default();
        let cpu = presets.layout(&built, "cpu").unwrap();
        // The same lanes at the same shares are no change.
        let scaled: Vec<Lane> = cpu
            .lanes
            .iter()
            .map(|lane| Lane {
                weight: lane.weight * 2.,
                ..lane.clone()
            })
            .collect();
        assert!(!presets.keep_lanes(&built, "cpu", &scaled));
        let one = &cpu.lanes[..1];
        assert!(presets.keep_lanes(&built, "cpu", one));
        assert!(presets.changed(&built, "cpu"));
        assert!(!presets.changed(&built, "memory"));
        assert_eq!(presets.layout(&built, "cpu").unwrap().lanes, one);
        // Arranged back by hand: unchanged again, and nothing is kept.
        assert!(presets.keep_lanes(&built, "cpu", &cpu.lanes));
        assert!(!presets.changed(&built, "cpu"));
        assert_eq!(presets, Presets::default());

        assert!(presets.keep_lanes(&built, "cpu", one));
        let memory = Order {
            id: "mem".into(),
            desc: true,
        };
        assert!(presets.keep_sort(&built, "cpu", &memory));
        presets.restore("cpu");
        assert_eq!(presets.layout(&built, "cpu").unwrap(), cpu);
        assert!(!presets.restorable("cpu"));
    }

    #[test]
    fn another_order_alone_leaves_the_lanes_following_their_default() {
        let bare = built_in(&Machine::default());
        let mut presets = Presets::default();
        let name = Order {
            id: "name".into(),
            desc: false,
        };
        presets.keep_sort(&bare, "cpu", &name);
        assert!(!presets.changed(&bare, "cpu"));
        assert!(presets.restorable("cpu"));
        let built = laptop();
        let layout = presets.layout(&built, "cpu").unwrap();
        assert_eq!(layout.lanes.len(), 2);
        assert_eq!(layout.sort, name);
    }

    #[test]
    fn own_presets_go_back_to_the_layout_made_their_default() {
        let built = laptop();
        let mut presets = Presets::default();
        let layout = presets.layout(&built, "memory").unwrap();
        let id = presets.create(layout.clone(), "  My \n layout ").unwrap();
        assert_eq!(presets.current(&built), id);
        assert_eq!(presets.own_name(&id), Some("My layout"));
        presets.keep_lanes(&built, &id, &layout.lanes[..1]);
        assert!(presets.changed(&built, &id));
        presets.make_default(&id);
        assert!(!presets.changed(&built, &id));
        presets.restore(&id);
        assert_eq!(
            presets.layout(&built, &id).unwrap().lanes,
            layout.lanes[..1]
        );
        assert!(!presets.rename(&id, "   "));
        assert!(presets.rename(&id, "Build"));
        assert!(presets.drop_tab(&built, &id));
        assert!(!presets.is_own(&id));
        assert_eq!(presets.current(&built), "battery", "the tab before it");
    }

    #[test]
    fn names_are_free_and_ids_never_taken_up_again_while_used() {
        let mut presets = Presets::default();
        let layout = laptop()[0].default.clone();
        let name = |n: usize| format!("Preset {n}");
        for _ in 0..3 {
            let free = presets.free_name(name);
            presets.create(layout.clone(), &free);
        }
        assert_eq!(presets.own_name("own.3"), Some("Preset 3"));
        presets.drop_tab(&laptop(), "own.2");
        assert_eq!(presets.free_name(name), "Preset 2");
        assert_eq!(presets.create(layout, "x").as_deref(), Some("own.4"));
    }

    #[test]
    fn hidden_presets_keep_their_layout_and_one_tab_stays() {
        let built = laptop();
        let mut presets = Presets::default();
        let one = presets.layout(&built, "cpu").unwrap().lanes[..1].to_vec();
        presets.keep_lanes(&built, "cpu", &one);
        assert!(presets.drop_tab(&built, "cpu"));
        assert_eq!(presets.current(&built), "memory");
        presets.show("cpu");
        assert!(presets.changed(&built, "cpu"));
        for id in ids(&presets, &built) {
            presets.drop_tab(&built, &id);
        }
        assert_eq!(ids(&presets, &built), ["battery"]);
        assert!(!presets.can_drop(&built, "battery"));
        // That one's device gone as well: the others are back for the time.
        let desktop = &built[..built.len() - 1];
        assert_eq!(ids(&presets, desktop).len(), desktop.len());
        presets.restore_built_in();
        assert!(!presets.built_in_touched());
        assert_eq!(ids(&presets, &built).len(), built.len());
    }

    #[test]
    fn rearranged_tabs_keep_the_places_of_those_without_one() {
        let built = laptop();
        let mut presets = Presets::default();
        presets.drop_tab(&built, "overview");
        let order = |list: &[&str]| list.iter().map(|id| (*id).to_owned()).collect::<Vec<_>>();
        presets.arrange(
            &built,
            &order(&["battery", "cpu", "memory", "disk", "network", "gpu"]),
        );
        assert_eq!(ids(&presets, &built)[0], "battery");
        presets.show("overview");
        assert_eq!(ids(&presets, &built)[..3], ["overview", "battery", "cpu"]);
        // Without the battery, and with a device new since: each in its place.
        let desktop = built_in(&Machine {
            npu: true,
            ..Default::default()
        });
        assert_eq!(
            ids(&presets, &desktop),
            ["overview", "cpu", "memory", "disk", "network", "gpu", "npu"]
        );
        presets.arrange(
            &desktop,
            &order(&["cpu", "overview", "memory", "disk", "network", "gpu", "npu"]),
        );
        assert_eq!(ids(&presets, &built)[..3], ["cpu", "battery", "overview"]);
        presets.restore_built_in();
        let usual = ids(&presets, &built);
        presets.arrange(&built, &usual);
        assert!(!presets.built_in_touched());
    }

    #[test]
    fn an_earlier_layout_becomes_a_preset_unless_it_was_never_changed() {
        let built = laptop();
        for first in [
            Value::Null,
            json!([{"reading": "cpu", "overlay": "cpuTemp", "weight": 1.0}]),
            json!([{"reading": "cpu", "overlay": null, "weight": 2.5}]),
        ] {
            let presets = Presets::load(&Value::Null, &first, &Value::Null, "Mine");
            assert_eq!(presets, Presets::default());
            assert_eq!(presets.current(&built), "cpu");
        }
        let lanes = json!([
            {"reading": "memUsed", "overlay": null, "weight": 2.0},
            {"reading": "nic.1", "overlay": "cpu", "weight": 1.0},
        ]);
        let sort = json!({"id": "net", "desc": true});
        let presets = Presets::load(&Value::Null, &lanes, &sort, "Mine");
        let id = presets.current(&built);
        assert_eq!(presets.own_name(&id), Some("Mine"));
        let layout = presets.layout(&built, &id).unwrap();
        assert_eq!(super::read_lanes(&lanes), layout.lanes);
        assert_eq!(layout.sort.id, "net");
        assert!(!presets.changed(&built, &id));
        // The order alone was chosen: kept with the preset it was seen on.
        let presets = Presets::load(&Value::Null, &Value::Null, &sort, "Mine");
        assert_eq!(presets.layout(&built, "cpu").unwrap().sort.id, "net");
        assert!(!presets.changed(&built, "cpu"));
    }

    #[test]
    fn what_was_saved_reads_back_and_what_does_not_read_is_left_out() {
        let built = laptop();
        let mut presets = Presets::default();
        assert_eq!(presets.saved(), json!({}));
        let layout = presets.layout(&built, "gpu").unwrap();
        let own = presets.create(layout.clone(), "Render").unwrap();
        presets.keep_lanes(&built, &own, &layout.lanes[1..]);
        presets.keep_lanes(&built, "gpu", &layout.lanes[..1]);
        presets.drop_tab(&built, "network");
        presets.told = true;
        let read = |saved: &Value| Presets::load(saved, &Value::Null, &Value::Null, "");
        assert_eq!(read(&presets.saved()), presets);

        let odd = read(&json!({
            "current": 4,
            "order": ["cpu", 7, "cpu"],
            "hidden": "cpu",
            "changes": {"cpu": {"lanes": []}, "disk": {"lanes": [{"reading": "disk", "weight": "x"}]},
                "memory": {"lanes": [{"reading": "memUsed", "overlay": "memUsed", "weight": 99.0}]}},
            "own": [{"id": "own.1", "name": "", "default": {"lanes": [{"reading": "cpu"}]}},
                {"id": "own.1", "name": "Twice", "default": {"lanes": [{"reading": "gpu"}]}},
                {"name": "No id", "default": {"lanes": [{"reading": "gpu"}]}}, 5],
            "later": true,
        }));
        assert_eq!(odd.order, ["cpu"]);
        assert_eq!(odd.own.len(), 1);
        assert!(!odd.restorable("cpu") && !odd.restorable("disk"));
        let memory = odd.layout(&built, "memory").unwrap().lanes;
        assert_eq!(memory, [Lane::new("memUsed", None, 10.)]);
        assert_eq!(odd.current(&built), "cpu");
    }

    #[test]
    fn lanes_are_the_same_by_their_share_of_the_height() {
        let of = |weights: &[f32]| {
            let lanes = weights.iter().map(|weight| Lane::new("cpu", None, *weight));
            lanes.collect::<Vec<_>>()
        };
        assert!(same_lanes(&of(&[1.4, 1.]), &of(&[0.7, 0.5])));
        assert!(!same_lanes(&of(&[1.4, 1.]), &of(&[1.5, 1.])));
        assert!(!same_lanes(&of(&[1.]), &of(&[1., 1.])));
    }
}
