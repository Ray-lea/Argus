//! What is drawn of the readings, what lies behind them, which side they
//! keep to and in which colour: for all of a monitor on the page of its
//! shape, for one group or one reading in its card. Something of its own is
//! kept only where it differs from the rest: choosing what the rest has
//! lets go of it, and so does the button its title then has.
use super::arrange::Shelf;
use super::look::Slide;
use super::shots::{Frame, Pick, View};
use super::*;
use crate::frontend::monitors::{custom_hsla, metric_color};
use crate::frontend::state::ColorTarget;
use crate::settings::{
    Align, BarGraph, BarPlate, DeskArrange, DeskGraph, DeskGrouping, DeskStyle, DesktopMonitor,
    Separator, ShowCondition, TaskbarMonitor, desk_name_of, own_of, parse_hex_color,
};
use argus_view_logic::desk_blocks::Block;
use argus_view_logic::value_format::figure_of;
use std::collections::{BTreeMap, BTreeSet};

/// The colours offered for a reading, each clear over a light and over a
/// dark background, and what tests know them by.
const TONES: [(&str, &str); 6] = [
    ("cyan", "#1E9AC6"),
    ("violet", "#8B7CF0"),
    ("pink", "#E0648F"),
    ("amber", "#C07F10"),
    ("green", "#2E9E63"),
    ("blue", "#4C82EA"),
];
const SWATCH: f32 = 22.;

/// What a card has of something: what always shows, and what is done less
/// often.
#[derive(Default)]
pub(super) struct Parts {
    pub first: Vec<AnyElement>,
    pub more: Vec<AnyElement>,
}

// ---- What is offered -------------------------------------------------------

fn desk_graph(graph: DeskGraph) -> (&'static str, &'static str) {
    match graph {
        DeskGraph::Curve => ("curve", "components.desktop.graph.curve"),
        DeskGraph::Side => ("side", "components.desktop.graph.side"),
        DeskGraph::Bar => ("bar", "components.desktop.graph.bar"),
        DeskGraph::Ring => ("ring", "components.desktop.graph.ring"),
        DeskGraph::None => ("none", "components.desktop.graph.none"),
    }
}

fn bar_graph(graph: BarGraph) -> (&'static str, &'static str) {
    match graph {
        BarGraph::Curve => ("curve", "components.desktop.graph.curve"),
        BarGraph::Bar => ("bar", "components.desktop.graph.bar"),
        BarGraph::None => ("none", "components.desktop.graph.none"),
    }
}

fn bar_plate(plate: BarPlate) -> (&'static str, &'static str) {
    match plate {
        BarPlate::None => ("none", "components.taskbar.plate.none"),
        BarPlate::Card => ("card", "components.taskbar.plate.card"),
        BarPlate::Capsule => ("capsule", "components.taskbar.plate.capsule"),
    }
}

fn desk_plate(plate: DeskGrouping) -> (&'static str, &'static str) {
    match plate {
        DeskGrouping::Cards => ("cards", "components.desktop.grouping.cards"),
        DeskGrouping::Stripes => ("stripes", "components.desktop.grouping.stripes"),
        DeskGrouping::Rules => ("rules", "components.desktop.grouping.rules"),
        DeskGrouping::Plain => ("plain", "components.desktop.grouping.plain"),
    }
}

fn side(align: Align) -> (&'static str, &'static str) {
    match align {
        Align::Auto => ("auto", "components.spacing.align.auto"),
        Align::Left => ("left", "components.spacing.align.left"),
        Align::Center => ("center", "components.spacing.align.center"),
        Align::Right => ("right", "components.spacing.align.right"),
    }
}

fn between(separator: Separator) -> (&'static str, &'static str) {
    match separator {
        Separator::None => ("none", "components.spacing.separator.none"),
        Separator::Line => ("line", "components.spacing.separator.line"),
        Separator::Dot => ("dot", "components.spacing.separator.dot"),
    }
}

fn set_out(arrange: DeskArrange) -> (&'static str, &'static str) {
    match arrange {
        DeskArrange::Auto => ("auto", "components.desktop.arrange.auto"),
        DeskArrange::Lead => ("lead", "components.desktop.arrange.lead"),
        DeskArrange::Side => ("side", "components.desktop.arrange.side"),
        DeskArrange::Lines => ("lines", "components.desktop.arrange.lines"),
    }
}

const DESK_GRAPHS: [DeskGraph; 5] = [
    DeskGraph::Curve,
    DeskGraph::Side,
    DeskGraph::Bar,
    DeskGraph::Ring,
    DeskGraph::None,
];
const BAR_GRAPHS: [BarGraph; 3] = [BarGraph::Curve, BarGraph::Bar, BarGraph::None];
const DESK_PLATES: [DeskGrouping; 4] = [
    DeskGrouping::Cards,
    DeskGrouping::Stripes,
    DeskGrouping::Rules,
    DeskGrouping::Plain,
];
const BAR_PLATES: [BarPlate; 3] = [BarPlate::Card, BarPlate::Capsule, BarPlate::None];
const SIDES: [Align; 3] = [Align::Left, Align::Center, Align::Right];

/// Display conditions offered for a reading in its card; `None` always shows.
const CONDITIONS: [(Option<ShowCondition>, &str); 6] = [
    (None, "components.editor.card.condition.always"),
    (
        Some(ShowCondition::Charging),
        "components.editor.card.condition.charging",
    ),
    (
        Some(ShowCondition::Discharging),
        "components.editor.card.condition.discharging",
    ),
    (
        Some(ShowCondition::BatteryActive),
        "components.editor.card.condition.batteryActive",
    ),
    (
        Some(ShowCondition::PluggedIn),
        "components.editor.card.condition.pluggedIn",
    ),
    (
        Some(ShowCondition::OnBattery),
        "components.editor.card.condition.onBattery",
    ),
];

/// What a tile can draw of a value: in a panel anything; in a strip, whose
/// tiles are as wide as their values, no ring before several values shown
/// `alike`, and of one that does not `lead` a bar alone.
fn drawable(strip: bool, alike: bool, leads: bool) -> &'static [DeskGraph] {
    match (strip, alike, leads) {
        (_, false, false) => &[],
        (true, true, true) => &[
            DeskGraph::Curve,
            DeskGraph::Side,
            DeskGraph::Bar,
            DeskGraph::None,
        ],
        (true, true, false) => &[DeskGraph::Bar, DeskGraph::None],
        _ => &DESK_GRAPHS,
    }
}

/// `offered` as choices, the one `shown` marked.
fn picks<T: Copy + PartialEq>(
    offered: &[T],
    shown: Option<T>,
    looks: impl Fn(T) -> (&'static str, &'static str),
    patch: impl Fn(T) -> MonitorPatch,
) -> Vec<Pick> {
    let pick = |&value: &T| {
        let (key, name) = looks(value);
        Pick {
            key,
            name: label(name),
            patch: patch(value),
            on: shown == Some(value),
        }
    };
    offered.iter().map(pick).collect()
}

// ---- What readings have of their own ----------------------------------------

/// What `reading` has of its own is kept under: its name as saved, and
/// those of the rates a pair is made of, which follow it.
fn keys(reading: &Reading) -> Vec<String> {
    let mut keys = vec![reading.text()];
    if reading.rate.is_none() && reading.metric.paired() {
        keys.extend(reading.halves().iter().map(Reading::text));
    }
    keys
}

/// What gives `reading` the `value` of its own, or none.
fn owning<T: Clone>(reading: &Reading, value: Option<T>) -> BTreeMap<String, Option<T>> {
    let keys = keys(reading).into_iter().enumerate();
    keys.map(|(at, key)| (key, value.clone().filter(|_| at == 0)))
        .collect()
}

/// Whether `own` holds something of `reading` itself.
fn owns<T>(own: &BTreeMap<String, T>, reading: &Reading) -> bool {
    keys(reading).iter().any(|key| own.contains_key(key))
}

/// What `reading` has without anything of its own: what the pair it is a
/// rate of has, or `rest`.
fn under<T: Clone>(own: &BTreeMap<String, T>, reading: &Reading, rest: T) -> T {
    let pair = reading.rate.and_then(|_| own.get(&reading.whole().text()));
    pair.cloned().unwrap_or(rest)
}

/// Whether `reading` shows its unit, turned to `show` in `unitless`: a rate
/// by itself has what its pair has, which then no longer speaks for both.
fn unit_marks(
    unitless: &BTreeSet<String>,
    reading: &Reading,
    show: bool,
) -> BTreeMap<String, bool> {
    let pair = reading.whole();
    if reading.rate.is_some() && unitless.contains(&pair.text()) {
        let halves = pair.halves();
        let mut marks = halves
            .iter()
            .map(|half| (half.text(), half != reading || !show))
            .collect::<BTreeMap<_, _>>();
        marks.insert(pair.text(), false);
        return marks;
    }
    let keys = keys(reading).into_iter().enumerate();
    keys.map(|(at, key)| (key, at == 0 && !show)).collect()
}

fn desk(patch: DesktopMonitorPatch) -> MonitorPatch {
    MonitorPatch::Desktop(patch)
}

fn bar(patch: TaskbarMonitorPatch) -> MonitorPatch {
    MonitorPatch::Taskbar(patch)
}

/// What draws `graph` of all `readings` of the desktop's group `id`, or
/// what the rest of the monitor does for none.
fn desk_group_graph(id: &str, readings: &[&Reading], graph: Option<DeskGraph>) -> MonitorPatch {
    let drawn = readings.iter().flat_map(|of| owning(of, None)).collect();
    desk(DesktopMonitorPatch {
        graphs: Some([(id.to_owned(), graph)].into()),
        drawn: Some(drawn),
        ..Default::default()
    })
}

fn bar_graphs_of(readings: &[&Reading], graph: Option<BarGraph>) -> MonitorPatch {
    let graphs = readings.iter().flat_map(|of| owning(of, graph)).collect();
    bar(TaskbarMonitorPatch {
        graphs: Some(graphs),
        ..Default::default()
    })
}

/// The one value all of `values` are, if they are.
fn common<T: PartialEq>(values: impl IntoIterator<Item = T>) -> Option<T> {
    let mut values = values.into_iter();
    let first = values.next()?;
    values.all(|value| value == first).then_some(first)
}

/// What the pictures of a choice show, and how large.
#[derive(Clone)]
pub(super) struct Sight {
    view: View,
    frame: Frame,
}

impl Sight {
    /// `view` in a card `room` wide inside.
    fn in_card(monitor: Monitor, view: View, room: f32) -> Self {
        let high = match monitor {
            Monitor::Desktop => Frame::TILE,
            Monitor::Taskbar => Frame::BAR,
        };
        Self {
            view,
            frame: Frame::new(room, high),
        }
    }
}

impl Desktop {
    // ---- Of all of a monitor -------------------------------------------------

    /// `picks` under their title in a card of a page, `room` wide, each as
    /// `view` looks with it.
    fn pictured_row(
        &mut self,
        (id, title, desc): (&str, &str, Option<&str>),
        picks: Vec<Pick>,
        view: View,
        frame: Frame,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let muted = self.nav.palette.muted;
        let picks = self.editor_picks(id, picks, &view, frame, window, cx);
        div()
            .px(px(parts::SIDE))
            .py(px(11.))
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .child(label(title))
                    .children(desc.map(|desc| {
                        div()
                            .text_size(theme::font(12.))
                            .text_color(muted)
                            .child(label(desc))
                    })),
            )
            .child(picks)
            .into_any_element()
    }

    /// The group of the desktop's monitor with the most readings, which
    /// shows best how they are set out.
    fn fullest(&self) -> View {
        let groups = self.groups_now(Monitor::Desktop);
        let most = groups.iter().map(|group| group.readings.len()).max();
        let fullest = groups
            .into_iter()
            .find(|group| Some(group.readings.len()) == most);
        fullest.map_or(View::First(1, 4), |group| View::Group(group.id))
    }

    /// How the taskbar's readings look beside their text, and what stands
    /// between two groups.
    pub(super) fn bar_dress_rows(
        &mut self,
        monitor: &TaskbarMonitor,
        room: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let frame = Frame::new(room - 2. * parts::SIDE, Frame::BAR);
        let mut rows = Vec::new();
        if monitor.style == TaskbarStyle::Labels {
            let lines = [2u8, 1].map(|rows| Pick {
                key: if rows == 1 { "one" } else { "two" },
                name: label(if rows == 1 {
                    "components.taskbar.rows.one"
                } else {
                    "components.taskbar.rows.two"
                }),
                patch: bar(TaskbarMonitorPatch {
                    rows: Some(rows),
                    ..Default::default()
                }),
                on: monitor.rows.clamp(1, 2) == rows,
            });
            let title = "components.taskbar.rows.title";
            rows.push(("Rows", title, lines.into(), View::First(2, 2)));
        }
        let graphs = picks(&BAR_GRAPHS, Some(monitor.graph()), bar_graph, |graph| {
            bar(TaskbarMonitorPatch {
                graph: Some(graph),
                ..Default::default()
            })
        });
        let plates = picks(&BAR_PLATES, Some(monitor.plate()), bar_plate, |plate| {
            bar(TaskbarMonitorPatch {
                plate: Some(plate),
                ..Default::default()
            })
        });
        let title = "components.desktop.graph.title";
        rows.push(("Graph", title, graphs, View::First(2, 1)));
        let title = "components.taskbar.plate.title";
        rows.push(("Plate", title, plates, View::First(2, 1)));
        if self.bar_aligns() {
            let sides = [Align::Auto, Align::Left, Align::Center, Align::Right];
            let sides = picks(&sides, Some(monitor.align), side, |align| {
                bar(TaskbarMonitorPatch {
                    align: Some(align),
                    ..Default::default()
                })
            });
            let title = "components.spacing.align.title";
            rows.push(("Align", title, sides, View::First(2, 2)));
        }
        let separators = [Separator::None, Separator::Line, Separator::Dot];
        let separators = picks(&separators, Some(monitor.separator), between, |separator| {
            bar(TaskbarMonitorPatch {
                separator: Some(separator),
                ..Default::default()
            })
        });
        let title = "components.spacing.separator.title";
        rows.push(("Separator", title, separators, View::First(2, 1)));
        rows.into_iter()
            .map(|(id, title, picks, view)| {
                let id = format!("setting-taskbar{id}");
                self.pictured_row((&id, title, None), picks, view, frame, window, cx)
            })
            .collect()
    }

    /// What the desktop's style can be set apart by.
    pub(super) fn desk_dress_rows(
        &mut self,
        monitor: &DesktopMonitor,
        room: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let frame = Frame::new(room - 2. * parts::SIDE, Frame::TILE);
        let panel = monitor.layout == DeskLayout::Panel;
        let tiles = monitor.style == DeskStyle::Tiles;
        // The matrix and the gauges set their groups apart already, as the
        // strip does.
        let listed = panel && matches!(monitor.style, DeskStyle::List | DeskStyle::Curves);
        let mut rows = Vec::new();
        if tiles && panel {
            let ways = [
                DeskArrange::Auto,
                DeskArrange::Lead,
                DeskArrange::Side,
                DeskArrange::Lines,
            ];
            let ways = picks(&ways, Some(monitor.arrange), set_out, |arrange| {
                desk(DesktopMonitorPatch {
                    arrange: Some(arrange),
                    ..Default::default()
                })
            });
            let title = "components.desktop.arrange.title";
            let texts = ("setting-desktopArrange", title, None);
            let view = self.fullest();
            rows.push(self.pictured_row(texts, ways, view, frame, window, cx));
        }
        if tiles {
            let graphs = picks(&DESK_GRAPHS, Some(monitor.graph), desk_graph, |graph| {
                desk(DesktopMonitorPatch {
                    graph: Some(graph),
                    ..Default::default()
                })
            });
            let desc = Some("components.desktop.graph.desc");
            let title = "components.desktop.graph.title";
            let texts = ("setting-desktopGraph", title, desc);
            let view = View::First(1, 3);
            rows.push(self.pictured_row(texts, graphs, view, frame, window, cx));
        }
        let plate = if tiles {
            monitor.plate
        } else {
            monitor.grouping
        };
        if tiles || listed {
            let plates = picks(&DESK_PLATES, Some(plate), desk_plate, |plate| {
                desk(if tiles {
                    DesktopMonitorPatch {
                        plate: Some(plate),
                        ..Default::default()
                    }
                } else {
                    DesktopMonitorPatch {
                        grouping: Some(plate),
                        ..Default::default()
                    }
                })
            });
            let title = "components.desktop.grouping.title";
            let texts = ("setting-desktopGrouping", title, None);
            // Two groups, to see what sets them apart.
            let frame = Frame {
                high: 128.,
                ..frame
            };
            let view = View::First(2, 1);
            rows.push(self.pictured_row(texts, plates, view, frame, window, cx));
        }
        if tiles && panel {
            let sides = picks(&SIDES, Some(shown_side(monitor.align)), side, |align| {
                desk(DesktopMonitorPatch {
                    align: Some(kept_side(align)),
                    ..Default::default()
                })
            });
            let title = "components.spacing.align.title";
            let texts = ("setting-desktopAlign", title, None);
            let view = View::First(1, 3);
            rows.push(self.pictured_row(texts, sides, view, frame, window, cx));
        }
        if (tiles || listed) && plate == DeskGrouping::Cards {
            rows.push(self.slide_row(Slide::Corner, window, cx));
        }
        rows
    }

    // ---- Of a group ------------------------------------------------------------

    /// What the group at `index` can have of its own, for a card `room` wide
    /// inside.
    pub(super) fn group_dress(
        &mut self,
        monitor: Monitor,
        index: usize,
        shelf: &Shelf,
        room: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Parts {
        let sight = Sight::in_card(monitor, View::Group(shelf.id.clone()), room);
        match monitor {
            Monitor::Desktop => self.desk_group_dress(index, shelf, &sight, window, cx),
            Monitor::Taskbar => self.bar_group_dress(shelf, &sight, window, cx),
        }
    }

    fn bar_group_dress(
        &mut self,
        shelf: &Shelf,
        sight: &Sight,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Parts {
        let monitor = &self.held.settings.taskbar_monitor.clone();
        let readings = shelf.readings();
        let rest = monitor.graph();
        let shown = common(readings.iter().map(|of| monitor.graph_of(of)));
        let graphs = picks(&BAR_GRAPHS, shown, bar_graph, |graph| {
            bar_graphs_of(&readings, (graph != rest).then_some(graph))
        });
        let own = readings.iter().any(|of| owns(&monitor.graphs, of));
        let mut parts = Parts::default();
        parts.first.push(self.own_part(
            (
                format!("setting-taskbarGraph-{}", shelf.id),
                "components.desktop.graph.title",
            ),
            own.then(|| bar_graphs_of(&readings, None)),
            graphs,
            sight,
            window,
            cx,
        ));
        let rest = monitor.plate();
        let plate = |plate: Option<BarPlate>| {
            bar(TaskbarMonitorPatch {
                plates: Some([(shelf.id.clone(), plate)].into()),
                ..Default::default()
            })
        };
        let own = monitor.plates.get(&shelf.id).copied();
        let plates = picks(
            &BAR_PLATES,
            Some(own.unwrap_or(rest)),
            bar_plate,
            |chosen| plate((chosen != rest).then_some(chosen)),
        );
        parts.first.push(self.own_part(
            (
                format!("setting-taskbarPlate-{}", shelf.id),
                "components.taskbar.plate.title",
            ),
            own.map(|_| plate(None)),
            plates,
            sight,
            window,
            cx,
        ));
        if self.bar_aligns() {
            let align = |align: Option<Align>| {
                bar(TaskbarMonitorPatch {
                    aligns: Some([(shelf.id.clone(), align)].into()),
                    ..Default::default()
                })
            };
            let own = monitor.aligns.get(&shelf.id).copied();
            let rest = monitor.align;
            // As the style has it only where the rest does.
            let sides = [Align::Auto, Align::Left, Align::Center, Align::Right];
            let from = usize::from(rest != Align::Auto);
            let sides = picks(&sides[from..], Some(own.unwrap_or(rest)), side, |chosen| {
                align((chosen != rest).then_some(chosen))
            });
            parts.more.push(self.own_part(
                (
                    format!("setting-taskbarAlign-{}", shelf.id),
                    "components.spacing.align.title",
                ),
                own.map(|_| align(None)),
                sides,
                sight,
                window,
                cx,
            ));
        }
        parts
    }

    fn desk_group_dress(
        &mut self,
        index: usize,
        shelf: &Shelf,
        sight: &Sight,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Parts {
        let look = &self.held.settings.desktop_monitor.clone();
        let mut parts = Parts::default();
        if look.style != DeskStyle::Tiles {
            return parts;
        }
        let Some((block, _)) = self.group_block(index) else {
            return parts;
        };
        let panel = look.layout == DeskLayout::Panel;
        let alike = block.arrange != DeskArrange::Lead;
        let key = &block.key;
        if panel {
            // Over the pictures, which may need more room than there is.
            parts.first.push(self.width_part(&block, cx));
        }
        if panel && block.cells().count() > 1 {
            let arrange = |arrange: Option<DeskArrange>| {
                desk(DesktopMonitorPatch {
                    arranges: Some([(key.clone(), arrange)].into()),
                    ..Default::default()
                })
            };
            // What it is set out as without a way of its own.
            let mut plain = look.clone();
            plain.arranges.remove(key);
            let rest = self.desk_blocks(&plain).into_iter().nth(index);
            let rest = rest.map_or(DeskArrange::Lead, |block| block.arrange);
            let ways = [DeskArrange::Lead, DeskArrange::Side, DeskArrange::Lines];
            let ways = picks(&ways, Some(block.arrange), set_out, |way| {
                arrange((way != rest).then_some(way))
            });
            parts.first.push(self.own_part(
                (
                    format!("setting-desktopArrange-{key}"),
                    "components.desktop.arrange.title",
                ),
                look.arranges.contains_key(key).then(|| arrange(None)),
                ways,
                sight,
                window,
                cx,
            ));
        }
        let readings = shelf.readings();
        let shown = if alike {
            common(block.cells().map(|value| value.graph))
        } else {
            Some(block.graph)
        };
        let graphs = picks(drawable(!panel, alike, true), shown, desk_graph, |graph| {
            let own = (graph != look.graph).then_some(graph);
            desk_group_graph(key, &readings, own)
        });
        let own = look.graphs.contains_key(key)
            || readings.iter().any(|reading| owns(&look.drawn, reading));
        parts.first.push(self.own_part(
            (
                format!("setting-desktopGraph-{key}"),
                "components.desktop.graph.title",
            ),
            own.then(|| desk_group_graph(key, &readings, None)),
            graphs,
            sight,
            window,
            cx,
        ));
        if panel {
            let align = |align: Option<Align>| {
                desk(DesktopMonitorPatch {
                    aligns: Some([(key.clone(), align)].into()),
                    ..Default::default()
                })
            };
            let rest = shown_side(look.align);
            let sides = picks(&SIDES, Some(block.align), side, |chosen| {
                align((chosen != rest).then_some(chosen))
            });
            parts.more.push(self.own_part(
                (
                    format!("setting-desktopAlign-{key}"),
                    "components.spacing.align.title",
                ),
                look.aligns.contains_key(key).then(|| align(None)),
                sides,
                sight,
                window,
                cx,
            ));
        }
        parts
    }

    /// Whether the tile of `block` takes the room of two.
    fn width_part(&self, block: &Block, cx: &mut Context<Self>) -> AnyElement {
        let widths = [("single", false), ("double", true)].map(|(name, wide)| {
            (
                label(&format!("components.editor.device.{name}")),
                desk(DesktopMonitorPatch {
                    widen: Some([(block.key.clone(), wide)].into()),
                    ..Default::default()
                }),
                block.wide == wide,
            )
        });
        let id = format!("setting-desktopWide-{}", block.key);
        let widths = self.monitor_segments(id, widths.into(), cx);
        // No wider than its choices.
        let widths = div().flex().child(widths).into_any_element();
        self.card_part("components.desktop.width.title", widths)
    }

    // ---- Of a reading ------------------------------------------------------------

    /// What `reading`, of the group at `index`, can have of its own, for a
    /// card `room` wide inside.
    pub(super) fn reading_dress(
        &mut self,
        monitor: Monitor,
        (index, shelf): (usize, &Shelf),
        reading: &Reading,
        room: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Parts {
        let mut parts = match monitor {
            Monitor::Desktop => {
                // A tile is drawn for all it holds.
                let view = View::Group(shelf.id.clone());
                let sight = Sight::in_card(monitor, view, room);
                self.desk_reading_dress((index, shelf), reading, &sight, window, cx)
            }
            Monitor::Taskbar => {
                let sight = Sight::in_card(monitor, View::Reading(reading.clone()), room);
                let bar_monitor = &self.held.settings.taskbar_monitor;
                let rest = under(&bar_monitor.graphs, reading, bar_monitor.graph());
                let shown = Some(bar_monitor.graph_of(reading));
                let graphs = picks(&BAR_GRAPHS, shown, bar_graph, |graph| {
                    bar_graphs_of(&[reading], (graph != rest).then_some(graph))
                });
                let own = owns(&bar_monitor.graphs, reading);
                let id = format!("setting-taskbarGraph-{}", reading.text());
                let graphs = self.own_part(
                    (id, "components.desktop.graph.title"),
                    own.then(|| bar_graphs_of(&[reading], None)),
                    graphs,
                    &sight,
                    window,
                    cx,
                );
                Parts {
                    first: vec![graphs, self.tone_part(monitor, reading, cx)],
                    more: Vec::new(),
                }
            }
        };
        let gauges = self.preview_gauges(std::slice::from_ref(reading));
        let written = gauges.iter().flat_map(|gauge| &gauge.parts);
        if written
            .into_iter()
            .any(|part| figure_of(&part.widest) != part.widest)
        {
            let unitless = match monitor {
                Monitor::Desktop => &self.held.settings.desktop_monitor.unitless,
                Monitor::Taskbar => &self.held.settings.taskbar_monitor.unitless,
            };
            let hidden = argus_view_logic::monitor_projection::marks(unitless, reading);
            let of = reading.clone();
            let shows = self.card_switch(
                "editor-card-unit",
                "components.editor.card.unit",
                !hidden,
                move |this, show, window, cx| {
                    let settings = &this.held.settings;
                    let patch = match monitor {
                        Monitor::Desktop => desk(DesktopMonitorPatch {
                            unitless: Some(unit_marks(
                                &settings.desktop_monitor.unitless,
                                &of,
                                show,
                            )),
                            ..Default::default()
                        }),
                        Monitor::Taskbar => bar(TaskbarMonitorPatch {
                            unitless: Some(unit_marks(
                                &settings.taskbar_monitor.unitless,
                                &of,
                                show,
                            )),
                            ..Default::default()
                        }),
                    };
                    this.change_monitor(patch, window, cx);
                },
                window,
                cx,
            );
            parts.more.insert(0, shows);
        }
        let conditions = match monitor {
            Monitor::Desktop => &self.held.settings.desktop_monitor.conditions,
            Monitor::Taskbar => &self.held.settings.taskbar_monitor.conditions,
        };
        let current = conditions
            .get(&reading.whole().text())
            .or_else(|| conditions.get(&reading.text()))
            .copied();
        let of = reading.clone();
        let condition = div()
            .flex()
            .flex_col()
            .gap(px(5.))
            .child(
                div()
                    .h(px(18.))
                    .flex()
                    .items_center()
                    .text_size(theme::font(12.))
                    .text_color(self.nav.palette.muted)
                    .child(label("components.editor.card.showWhen")),
            )
            .child(self.select(
                format!("editor-card-condition-{}", reading.text()),
                label("components.editor.card.showWhen"),
                CONDITIONS.iter().map(|(_, key)| label(key)).collect(),
                CONDITIONS.iter().position(|(value, _)| *value == current),
                false,
                move |this, index, window, cx| {
                    let patch = condition_patch(monitor, &of, CONDITIONS[index].0);
                    this.change_monitor(patch, window, cx);
                },
                cx,
            ))
            .into_any_element();
        parts.more.insert(0, condition);
        parts
    }

    fn desk_reading_dress(
        &mut self,
        (index, shelf): (usize, &Shelf),
        reading: &Reading,
        sight: &Sight,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Parts {
        let look = &self.held.settings.desktop_monitor.clone();
        let mut parts = Parts::default();
        let Some((block, _)) = self.group_block(index) else {
            // The other styles draw each reading in its colour.
            parts
                .first
                .push(self.tone_part(Monitor::Desktop, reading, cx));
            return parts;
        };
        let value = desk_name_of(&reading.halves()[0], 0);
        let whole = desk_name_of(reading, 0);
        let is = |key: &String| *key == value || *key == whole;
        let leads = block.main.iter().any(|cell| is(&cell.key));
        let tiles = look.style == DeskStyle::Tiles;
        let panel = look.layout == DeskLayout::Panel;
        let alike = tiles && block.arrange != DeskArrange::Lead;
        let drawn = if alike {
            let cell = block.cells().find(|cell| is(&cell.key));
            cell.map_or(DeskGraph::None, |cell| cell.graph)
        } else {
            block.graph
        };
        let graphs = drawable(!panel, alike, leads);
        if tiles && !graphs.is_empty() {
            let rest = under(&look.drawn, reading, look.graph_of(&block.key));
            let patch = |graph: Option<DeskGraph>| {
                desk(DesktopMonitorPatch {
                    drawn: Some(owning(reading, graph)),
                    ..Default::default()
                })
            };
            let graphs = picks(graphs, Some(drawn), desk_graph, |graph| {
                patch((graph != rest).then_some(graph))
            });
            let id = format!("setting-desktopGraph-{}", reading.text());
            parts.first.push(self.own_part(
                (id, "components.desktop.graph.title"),
                owns(&look.drawn, reading).then(|| patch(None)),
                graphs,
                sight,
                window,
                cx,
            ));
        }
        // Its colour, where something of it is drawn.
        let striped = tiles && look.plate == DeskGrouping::Stripes;
        let colored = match tiles {
            true => (leads && striped) || ((leads || alike) && drawn != DeskGraph::None),
            false => leads,
        };
        if colored || owns(&look.tones, reading) {
            parts
                .first
                .push(self.tone_part(Monitor::Desktop, reading, cx));
        }
        // A bar beside one value has its name on the line this goes to.
        let taken = panel
            && block.graph == DeskGraph::Bar
            && block.align == Align::Left
            && block.main.len() == 1;
        let at = block.rest.iter().position(|cell| cell.key == whole);
        if let Some(at) = at.filter(|_| tiles && !alike && !taken) {
            let others = shelf
                .readings()
                .into_iter()
                .filter(|other| *other != reading)
                .filter(|other| own_of(&look.raised, other) == Some(&true))
                .map(|other| (other.text(), None))
                .collect::<BTreeMap<_, _>>();
            let warm = matches!(
                reading.metric,
                Metric::CpuTemperature
                    | Metric::MemoryTemperature
                    | Metric::GpuTemperature
                    | Metric::DiskTemperature
            );
            let key = reading.text();
            parts.more.push(self.card_switch(
                "editor-card-raised",
                "components.editor.card.raised",
                block.raised == Some(at),
                move |this, on, window, cx| {
                    let mut raised = if on { others.clone() } else { BTreeMap::new() };
                    // A temperature goes there of itself.
                    raised.insert(key.clone(), (on || warm).then_some(on));
                    this.change_monitor(
                        desk(DesktopMonitorPatch {
                            raised: Some(raised),
                            ..Default::default()
                        }),
                        window,
                        cx,
                    );
                },
                window,
                cx,
            ));
        }
        parts
    }

    /// The colours for `reading`: its device's, those offered, and any.
    fn tone_part(&self, monitor: Monitor, reading: &Reading, cx: &mut Context<Self>) -> AnyElement {
        let p = self.nav.palette;
        let tones = self.tones(monitor);
        let own = tones.get(&reading.text());
        let pair = reading
            .rate
            .and_then(|_| tones.get(&reading.whole().text()));
        let color = |hex: &str| parse_hex_color(hex).map(custom_hsla);
        let usual = pair
            .and_then(|hex| color(hex))
            .unwrap_or_else(|| metric_color(reading.metric, p));
        let offered = std::iter::once(("usual", None, usual)).chain(
            TONES
                .into_iter()
                .map(|(key, hex)| (key, Some(hex), color(hex).unwrap_or(p.muted))),
        );
        let swatches = offered
            .map(|(key, hex, color)| {
                let on = own.map(String::as_str) == hex;
                let id = SharedString::from(format!("tone-{key}"));
                let name = label(&format!("components.editor.tone.{key}"));
                let tip = name.clone();
                let patch = tone_patch(monitor, reading, hex.map(str::to_owned));
                Button::new(id.clone())
                    .relative()
                    .flex_none()
                    .size(px(SWATCH + 6.))
                    .rounded_full()
                    .border_2()
                    .border_color(if on { p.ink } else { p.ink.opacity(0.) })
                    .when(!on, |swatch| {
                        swatch.hover(move |swatch| swatch.border_color(p.stroke_strong))
                    })
                    .role(Role::RadioButton)
                    .aria_toggled(if on { Toggled::True } else { Toggled::False })
                    .accessibility_label(name)
                    .tooltip(move |window, cx| widgets::tooltip(tip.clone(), window, cx))
                    .child(div().size(px(SWATCH - 4.)).rounded_full().bg(color))
                    .children(self.editor_anchor(id))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.change_monitor(patch.clone(), window, cx);
                    }))
                    .into_any_element()
            })
            .collect::<Vec<_>>();
        let offered = own.is_none_or(|own| TONES.iter().any(|(_, hex)| hex == own));
        let any = self.any_tone_button(own.filter(|_| !offered).and_then(|hex| color(hex)), cx);
        let swatches = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(4.))
            .ml(px(-5.))
            .children(swatches)
            .child(any)
            .into_any_element();
        self.titled_part(
            "tone",
            "components.editor.card.color",
            own.map(|_| tone_patch(monitor, reading, None)),
            swatches,
            cx,
        )
    }

    /// Opens the picker for a colour not among those offered; it shows the
    /// one `chosen` so.
    fn any_tone_button(&self, chosen: Option<Hsla>, cx: &mut Context<Self>) -> AnyElement {
        let p = self.nav.palette;
        let id = color_picker::anchor_id(ColorTarget::Reading);
        let name = label("components.editor.tone.any");
        let tip = name.clone();
        Button::new(id)
            .relative()
            .flex_none()
            .size(px(SWATCH + 6.))
            .rounded_full()
            .border_2()
            .border_color(match chosen {
                Some(_) => p.ink,
                None => p.ink.opacity(0.),
            })
            .when(chosen.is_none(), |swatch| {
                swatch.hover(move |swatch| swatch.border_color(p.stroke_strong))
            })
            .track_focus(&self.focus_for(id, cx))
            .role(Role::RadioButton)
            .aria_toggled(match chosen {
                Some(_) => Toggled::True,
                None => Toggled::False,
            })
            .accessibility_label(name)
            .tooltip(move |window, cx| widgets::tooltip(tip.clone(), window, cx))
            .child(
                div()
                    .size(px(SWATCH - 4.))
                    .rounded_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .map(|swatch| match chosen {
                        Some(color) => swatch.bg(color),
                        None => swatch
                            .border_1()
                            .border_color(p.stroke_strong)
                            .child(icon("PlusIcon", p.muted).size(px(11.))),
                    }),
            )
            .children(self.editor_anchor(id))
            .on_click(cx.listener(|this, _, window, cx| {
                this.toggle_color_picker(ColorTarget::Reading, window, cx);
            }))
            .into_any_element()
    }

    fn tones(&self, monitor: Monitor) -> &BTreeMap<String, String> {
        match monitor {
            Monitor::Desktop => &self.held.settings.desktop_monitor.tones,
            Monitor::Taskbar => &self.held.settings.taskbar_monitor.tones,
        }
    }

    /// The colour `reading` is drawn in.
    pub(super) fn reading_color(&self, monitor: Monitor, reading: &Reading) -> Hsla {
        own_of(self.tones(monitor), reading)
            .and_then(|hex| parse_hex_color(hex))
            .map_or_else(
                || metric_color(reading.metric, self.nav.palette),
                custom_hsla,
            )
    }

    /// The colour of the reading whose card is open, for the picker.
    pub(super) fn card_tone(&self) -> Option<String> {
        let reading = self.editor.card.as_ref()?.reading()?;
        let own = own_of(self.tones(self.editor.subject), reading);
        own.cloned().or_else(|| {
            let color = metric_color(reading.metric, self.nav.palette).to_rgb();
            let part = |part: f32| (part * 255.).round() as u8;
            let [r, g, b] = [color.r, color.g, color.b].map(part);
            Some(format!("#{r:02X}{g:02X}{b:02X}"))
        })
    }

    /// Gives the reading whose card is open the colour `hex`.
    pub(super) fn set_card_tone(
        &mut self,
        hex: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let reading = self.editor.card.as_ref().and_then(card::Card::reading);
        if let Some(reading) = reading.cloned() {
            let patch = tone_patch(self.editor.subject, &reading, Some(hex));
            self.change_monitor(patch, window, cx);
        }
    }

    // ---- The parts themselves ------------------------------------------------------

    /// `picks` of a card under their title; `own` what lets go of what is
    /// set for this alone, where something is.
    fn own_part(
        &mut self,
        (id, title): (String, &str),
        own: Option<MonitorPatch>,
        picks: Vec<Pick>,
        sight: &Sight,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let picks = self.editor_picks(&id, picks, &sight.view, sight.frame, window, cx);
        self.titled_part(&id, title, own, picks, cx)
    }

    fn titled_part(
        &self,
        id: &str,
        title: &str,
        own: Option<MonitorPatch>,
        content: AnyElement,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.nav.palette;
        let back = own.map(|patch| {
            let id = SharedString::from(format!("{id}-own"));
            let name = label("components.editor.card.own");
            let tip = label("components.editor.card.asRest");
            Button::new(id.clone())
                .relative()
                .flex_none()
                .h(px(18.))
                .px(px(6.))
                .gap(px(4.))
                .rounded(px(4.))
                .text_size(theme::font(12.))
                .line_height(theme::line_height())
                .text_color(p.accent)
                .hover(move |back| back.bg(p.control_hover))
                .active(move |back| back.bg(p.press))
                .accessibility_label(format!("{}: {tip}", label(title)))
                .tooltip(move |window, cx| widgets::tooltip(tip.clone(), window, cx))
                .child(name)
                .child(icon("ResetIcon", p.accent).size(px(11.)).flex_none())
                .children(self.editor_anchor(id))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.change_monitor(patch.clone(), window, cx);
                }))
        });
        div()
            .flex()
            .flex_col()
            .gap(px(5.))
            .child(
                div()
                    .h(px(18.))
                    .flex()
                    .items_center()
                    .justify_between()
                    .text_size(theme::font(12.))
                    .text_color(p.muted)
                    .child(label(title))
                    .children(back),
            )
            .child(content)
            .into_any_element()
    }

    /// A line of a card with a switch at its end.
    fn card_switch(
        &self,
        id: &'static str,
        title: &str,
        on: bool,
        then: impl Fn(&mut Desktop, bool, &mut Window, &mut Context<Desktop>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let switch = self.switch(id, label(title), on, false, then, window, cx);
        div()
            .min_h(px(24.))
            .flex()
            .items_center()
            .gap(px(12.))
            .child(div().flex_1().min_w_0().child(label(title)))
            .child(switch)
            .into_any_element()
    }
}

/// Gives `reading` of `monitor` the display condition `condition`, or takes
/// its condition away. Both rates of a pair share one condition, so the
/// choice made on either half applies to the pair.
fn condition_patch(
    monitor: Monitor,
    reading: &Reading,
    condition: Option<ShowCondition>,
) -> MonitorPatch {
    let conditions = Some(owning(&reading.whole(), condition));
    match monitor {
        Monitor::Desktop => desk(DesktopMonitorPatch {
            conditions,
            ..Default::default()
        }),
        Monitor::Taskbar => bar(TaskbarMonitorPatch {
            conditions,
            ..Default::default()
        }),
    }
}

/// The side the desktop's tiles keep to, as shown: theirs is the left.
fn shown_side(align: Align) -> Align {
    match align {
        Align::Auto => Align::Left,
        own => own,
    }
}

/// The same as kept for all of them.
fn kept_side(align: Align) -> Align {
    match align {
        Align::Left => Align::Auto,
        own => own,
    }
}

/// What gives `reading` of `monitor` the colour `hex`, or its usual one.
fn tone_patch(monitor: Monitor, reading: &Reading, hex: Option<String>) -> MonitorPatch {
    let tones = Some(owning(reading, hex));
    match monitor {
        Monitor::Desktop => desk(DesktopMonitorPatch {
            tones,
            ..Default::default()
        }),
        Monitor::Taskbar => bar(TaskbarMonitorPatch {
            tones,
            ..Default::default()
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::{
        DESK_GRAPHS, TONES, bar_graphs_of, common, condition_patch, desk_group_graph, drawable,
        owning, owns, under, unit_marks,
    };
    use crate::frontend::monitors::{Monitor, MonitorPatch};
    use crate::settings::{
        BarGraph, DeskGraph, DesktopMonitor, Reading, ShowCondition, TaskbarMonitor,
        parse_hex_color,
    };
    use std::collections::BTreeSet;

    fn read(text: &str) -> Reading {
        Reading::parse(text).unwrap()
    }

    #[test]
    fn every_colour_offered_is_one() {
        let mut colors = TONES.map(|(_, hex)| parse_hex_color(hex).unwrap()).to_vec();
        colors.sort_unstable();
        colors.dedup();
        assert_eq!(colors.len(), TONES.len());
    }

    #[test]
    fn what_a_pair_is_given_goes_for_both_of_its_rates() {
        let pair = read("network");
        let sent = read("out:network");
        let given = owning(&pair, Some(1));
        assert_eq!(given[&pair.text()], Some(1));
        assert_eq!(given[&sent.text()], None);
        let own = [(sent.text(), 2)].into();
        assert!(owns(&own, &pair) && owns(&own, &sent));
        assert!(!owns(&own, &read("in:network")));
        // One of them has what the pair has while it has nothing of its own.
        let own = [(pair.text(), 3)].into();
        assert_eq!(under(&own, &sent, 0), 3);
        assert_eq!(under(&own, &pair, 0), 0);
        assert_eq!(under(&own, &read("cpu"), 0), 0);
    }

    #[test]
    fn a_condition_given_to_one_rate_goes_for_its_whole_pair() {
        let sent = read("out:network");
        let MonitorPatch::Taskbar(patch) =
            condition_patch(Monitor::Taskbar, &sent, Some(ShowCondition::Charging))
        else {
            panic!("the taskbar's");
        };
        let conditions = patch.conditions.unwrap();
        assert_eq!(
            conditions[&read("network").text()],
            Some(ShowCondition::Charging)
        );
        assert_eq!(conditions[&read("in:network").text()], None);
        assert_eq!(conditions[&sent.text()], None);

        let MonitorPatch::Desktop(patch) = condition_patch(Monitor::Desktop, &sent, None) else {
            panic!("the desktop's");
        };
        let conditions = patch.conditions.unwrap();
        assert_eq!(conditions[&read("network").text()], None);
        assert_eq!(conditions[&sent.text()], None);
    }

    #[test]
    fn one_rate_can_show_its_unit_where_the_other_does_not() {
        let applied = |unitless: &[&str], reading: &str, show: bool| {
            let mut kept = unitless
                .iter()
                .map(|key| (*key).to_owned())
                .collect::<BTreeSet<_>>();
            for (key, hidden) in unit_marks(&kept.clone(), &read(reading), show) {
                if hidden {
                    kept.insert(key);
                } else {
                    kept.remove(&key);
                }
            }
            kept.into_iter().collect::<Vec<_>>()
        };
        assert_eq!(applied(&[], "cpu", false), ["cpu"]);
        assert!(applied(&["cpu"], "cpu", true).is_empty());
        assert_eq!(applied(&["network"], "in:network", true), ["out:network"]);
        assert_eq!(applied(&["out:network"], "network", false), ["network"]);
        assert!(applied(&["out:network", "network"], "network", true).is_empty());
    }

    #[test]
    fn a_group_drawn_one_way_leaves_none_of_its_readings_another() {
        let (cpu, clock) = (read("cpu"), read("cpuClock"));
        let readings = [&cpu, &clock];
        let mut desktop = DesktopMonitor {
            drawn: [("cpuClock".to_owned(), DeskGraph::Ring)].into(),
            ..Default::default()
        };
        let other = DESK_GRAPHS.into_iter().find(|of| *of != desktop.graph);
        let MonitorPatch::Desktop(patch) = desk_group_graph("cpu", &readings, other) else {
            panic!("the desktop's");
        };
        patch.apply(&mut desktop);
        assert_eq!(Some(desktop.graph_of("cpu")), other);
        assert!(desktop.drawn.is_empty());

        let mut taskbar = TaskbarMonitor::default();
        let MonitorPatch::Taskbar(patch) = bar_graphs_of(&readings, Some(BarGraph::Bar)) else {
            panic!("the taskbar's");
        };
        patch.apply(&mut taskbar);
        let shown = common(readings.map(|reading| taskbar.graph_of(reading)));
        assert_eq!(shown, Some(BarGraph::Bar));
        let MonitorPatch::Taskbar(patch) = bar_graphs_of(&readings[..1], None) else {
            panic!("the taskbar's");
        };
        patch.apply(&mut taskbar);
        let shown = common(readings.map(|reading| taskbar.graph_of(reading)));
        assert_eq!(shown, None);
        assert_eq!(taskbar.graphs.len(), 1);
    }

    #[test]
    fn only_what_a_tile_can_draw_is_offered() {
        assert_eq!(drawable(false, false, true), DESK_GRAPHS);
        assert_eq!(drawable(false, true, false), DESK_GRAPHS);
        assert!(drawable(false, false, false).is_empty());
        assert!(!drawable(true, true, true).contains(&DeskGraph::Ring));
        assert!(drawable(true, false, true).contains(&DeskGraph::Ring));
    }
}
