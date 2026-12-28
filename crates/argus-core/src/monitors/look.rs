//! What a monitor's look is made of: over a style, what is drawn of the
//! values and what lies behind them can be chosen by themselves; and a look
//! as a whole, to go back to a style as it comes or to keep one's own.
use std::collections::BTreeMap;

use serde::{Deserialize, Deserializer, Serialize};

use super::{
    Align, ColorMode, Density, DeskArrange, DeskColumns, DeskGraph, DeskGrouping, DeskLayout,
    DeskStyle, DesktopMonitor, Gaps, Reading, Separator, TaskbarMonitor, TaskbarSize, TaskbarStyle,
    ValueFormat, normalize_hex_color,
};

/// What the taskbar monitor draws of a reading's value. One this version
/// does not know leaves what the style draws.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum BarGraph {
    None,
    /// Its recent values, behind its text.
    Curve,
    /// How far it goes towards its limit, under its text.
    Bar,
}

impl BarGraph {
    pub const ALL: [Self; 3] = [Self::None, Self::Curve, Self::Bar];
}

/// What lies behind the readings on the taskbar; as `BarGraph`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum BarPlate {
    None,
    Card,
    Capsule,
}

impl BarPlate {
    pub const ALL: [Self; 3] = [Self::None, Self::Card, Self::Capsule];
}

impl TaskbarStyle {
    /// What the style draws of its values unless something else was chosen.
    pub fn graph(self) -> BarGraph {
        match self {
            Self::Curves | Self::Graphs => BarGraph::Curve,
            Self::Labels | Self::Capsules | Self::Figures => BarGraph::None,
        }
    }

    /// What it puts behind them.
    pub fn plate(self) -> BarPlate {
        match self {
            Self::Curves => BarPlate::Card,
            Self::Capsules => BarPlate::Capsule,
            Self::Labels | Self::Graphs | Self::Figures => BarPlate::None,
        }
    }
}

/// The most the corners of the desktop monitor's cards are rounded, pixels
/// at 100 % scale, and how much they are of themselves.
pub const MAX_CORNER: u8 = 16;
pub const DEFAULT_CORNER: u8 = 6;

/// What `own` says of `reading`: a rate of a pair by itself has what the
/// pair has, unless it has its own.
pub fn own_of<'a, T>(own: &'a BTreeMap<String, T>, reading: &Reading) -> Option<&'a T> {
    if own.is_empty() {
        return None;
    }
    own.get(&reading.text())
        .or_else(|| own.get(&reading.whole().text()))
}

/// `own`, kept by reading, under the readings as saved (`Reading::text`);
/// one for no reading this version knows goes.
pub fn by_reading<T>(own: BTreeMap<String, T>) -> BTreeMap<String, T> {
    own.into_iter()
        .filter_map(|(key, value)| Some((Reading::parse(&key)?.text(), value)))
        .collect()
}

/// Readings' own colours as kept: `#RRGGBB` each; one that is no colour
/// goes.
pub fn reading_tones(tones: BTreeMap<String, String>) -> BTreeMap<String, String> {
    by_reading(tones)
        .into_iter()
        .filter_map(|(key, tone)| Some((key, normalize_hex_color(&tone)?)))
        .collect()
}

/// The most looks of one's own a monitor keeps, and how long their names
/// get.
pub const MAX_LOOKS: usize = 12;
pub const MAX_LOOK_NAME: usize = 24;

/// A look of one's own under its name.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SavedLook<L> {
    pub name: String,
    pub look: L,
}

/// What single readings or groups have of their own; one that does not read
/// (a hand edit, a later version's) goes, keeping the others.
pub(super) fn lenient_own<'de, D, T>(deserializer: D) -> Result<BTreeMap<String, T>, D::Error>
where
    D: Deserializer<'de>,
    T: serde::de::DeserializeOwned,
{
    let saved = serde_json::Value::deserialize(deserializer)?;
    let own = saved.as_object().into_iter().flatten();
    Ok(own
        .filter_map(|(key, value)| Some((key.clone(), T::deserialize(value).ok()?)))
        .collect())
}

/// The looks saved, as many as are kept, each under a name of its own; one
/// that does not read (a hand edit) goes, keeping the others.
pub(super) fn lenient_looks<'de, D, L>(deserializer: D) -> Result<Vec<SavedLook<L>>, D::Error>
where
    D: Deserializer<'de>,
    L: serde::de::DeserializeOwned + Default,
{
    let saved = serde_json::Value::deserialize(deserializer)?;
    let looks = saved
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|look| SavedLook::deserialize(look).ok())
        .collect();
    Ok(distinct_looks(looks))
}

/// `looks` as kept: each with a name, once.
pub fn distinct_looks<L>(looks: Vec<SavedLook<L>>) -> Vec<SavedLook<L>> {
    let mut kept: Vec<SavedLook<L>> = Vec::with_capacity(looks.len());
    for mut look in looks {
        look.name = look_name(&look.name);
        if !look.name.is_empty() && kept.iter().all(|of| of.name != look.name) {
            kept.push(look);
        }
    }
    kept.truncate(MAX_LOOKS);
    kept
}

/// A look's name as typed: control characters as spaces, without spaces
/// around it, cut to `MAX_LOOK_NAME` characters.
pub fn look_name(typed: &str) -> String {
    let plain = typed.chars().map(|c| if c.is_control() { ' ' } else { c });
    let plain = plain.collect::<String>();
    let name = plain.trim().chars().take(MAX_LOOK_NAME).collect::<String>();
    name.trim_end().to_owned()
}

/// A monitor's look: these of its settings, each as the monitor has it.
macro_rules! look {
    ($(#[$meta:meta])* $name:ident of $monitor:ident { $($field:ident: $type:ty),+ $(,)? }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
        #[serde(rename_all = "camelCase", default)]
        pub struct $name {
            $(pub $field: $type),+
        }

        impl Default for $name {
            fn default() -> Self {
                Self::from(&$monitor::default())
            }
        }

        impl From<&$monitor> for $name {
            fn from(monitor: &$monitor) -> Self {
                Self {
                    $($field: monitor.$field.clone()),+
                }
            }
        }

        impl $name {
            /// Gives `monitor` this look.
            pub fn put(self, monitor: &mut $monitor) {
                $(monitor.$field = self.$field;)+
            }
        }
    };
}

look! {
    /// How the taskbar's monitor looks, whatever it shows and wherever it
    /// sits.
    TaskbarLook of TaskbarMonitor {
        style: TaskbarStyle,
        graph: Option<BarGraph>,
        plate: Option<BarPlate>,
        size: TaskbarSize,
        rows: u8,
        compact_layout: bool,
        loose_layout: bool,
        gaps: Gaps,
        align: Align,
        separator: Separator,
        font: String,
        font_weight: u16,
        text_shadow: bool,
        label_color_mode: ColorMode,
        label_color: String,
        value_color_mode: ColorMode,
        value_color: String,
        opacity: u8,
        format: ValueFormat,
    }
}

look! {
    /// How the desktop's monitor looks, whatever it shows and wherever its
    /// window is.
    DesktopLook of DesktopMonitor {
        layout: DeskLayout,
        style: DeskStyle,
        grouping: DeskGrouping,
        plate: DeskGrouping,
        corner: u8,
        align: Align,
        graph: DeskGraph,
        arrange: DeskArrange,
        columns: DeskColumns,
        density: Density,
        gaps: Gaps,
        tiles_width: u16,
        zoom: u8,
        background: u8,
        opacity: u8,
        font: String,
        value_color_mode: ColorMode,
        value_color: String,
        format: ValueFormat,
    }
}

impl TaskbarLook {
    /// `style` as it comes.
    pub fn plain(style: TaskbarStyle) -> Self {
        Self {
            style,
            ..Self::default()
        }
    }

    /// The look without the colours chosen before that show no longer.
    pub fn seen(mut self) -> Self {
        if self.label_color_mode != ColorMode::Custom {
            self.label_color = Self::default().label_color;
        }
        if self.value_color_mode != ColorMode::Custom {
            self.value_color = Self::default().value_color;
        }
        self
    }
}

impl DesktopLook {
    /// `style` as it comes, as a panel or a strip.
    pub fn plain(style: DeskStyle, layout: DeskLayout) -> Self {
        Self {
            style,
            layout,
            ..Self::default()
        }
    }

    /// As `TaskbarLook::seen`.
    pub fn seen(mut self) -> Self {
        if self.value_color_mode != ColorMode::Custom {
            self.value_color = Self::default().value_color;
        }
        self
    }
}

impl TaskbarMonitor {
    /// What it draws of the values of `reading`.
    pub fn graph_of(&self, reading: &Reading) -> BarGraph {
        own_of(&self.graphs, reading)
            .copied()
            .unwrap_or(self.graph())
    }

    /// What it draws of the values of every reading without its own.
    pub fn graph(&self) -> BarGraph {
        self.graph.unwrap_or(self.style.graph())
    }

    /// What lies behind the readings of a group without its own.
    pub fn plate(&self) -> BarPlate {
        self.plate.unwrap_or(self.style.plate())
    }

    /// Whether it draws the recent values of anything: a curve of them, or
    /// a bar, as far as a rate went towards its peak.
    pub fn draws(&self) -> bool {
        self.graph() != BarGraph::None || self.graphs.values().any(|own| *own != BarGraph::None)
    }

    /// Whether anything of its look is not as its style comes.
    pub fn adjusted(&self) -> bool {
        TaskbarLook::from(self).seen() != TaskbarLook::plain(self.style)
            || !self.graphs.is_empty()
            || !self.plates.is_empty()
            || !self.aligns.is_empty()
            || !self.tones.is_empty()
            || !self.unitless.is_empty()
    }

    /// Its style as it comes: what was set of it goes, for all readings and
    /// for each. What it shows, how that is grouped and what it is called
    /// stay.
    pub fn plain(&mut self) {
        TaskbarLook::plain(self.style).put(self);
        self.graphs.clear();
        self.plates.clear();
        self.aligns.clear();
        self.tones.clear();
        self.unitless.clear();
    }
}

impl DesktopMonitor {
    /// What the tile of `group` draws of `reading` where it shows its
    /// values alike.
    pub fn graph_for(&self, group: &str, reading: &Reading) -> DeskGraph {
        own_of(&self.drawn, reading)
            .copied()
            .unwrap_or(self.graph_of(group))
    }

    /// Which side the tile of `group` keeps its values to.
    pub fn align_of(&self, group: &str) -> Align {
        self.aligns.get(group).copied().unwrap_or(self.align)
    }

    /// As `TaskbarMonitor::adjusted`.
    pub fn adjusted(&self) -> bool {
        DesktopLook::from(self).seen() != DesktopLook::plain(self.style, self.layout)
            || !self.graphs.is_empty()
            || !self.drawn.is_empty()
            || !self.arranges.is_empty()
            || !self.aligns.is_empty()
            || !self.wide.is_empty()
            || !self.tones.is_empty()
            || !self.unitless.is_empty()
            || !self.raised.is_empty()
    }

    /// As `TaskbarMonitor::plain`.
    pub fn plain(&mut self) {
        DesktopLook::plain(self.style, self.layout).put(self);
        self.graphs.clear();
        self.drawn.clear();
        self.arranges.clear();
        self.aligns.clear();
        self.wide.clear();
        self.tones.clear();
        self.unitless.clear();
        self.raised.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Metric, Rate};
    use super::*;

    fn read(text: &str) -> Reading {
        Reading::parse(text).unwrap()
    }

    #[test]
    fn a_style_draws_as_before_until_something_else_is_chosen() {
        let cpu = read("cpu");
        for (style, graph, plate) in [
            (TaskbarStyle::Labels, BarGraph::None, BarPlate::None),
            (TaskbarStyle::Graphs, BarGraph::Curve, BarPlate::None),
            (TaskbarStyle::Curves, BarGraph::Curve, BarPlate::Card),
            (TaskbarStyle::Capsules, BarGraph::None, BarPlate::Capsule),
            (TaskbarStyle::Figures, BarGraph::None, BarPlate::None),
        ] {
            let mut monitor = TaskbarMonitor {
                style,
                ..Default::default()
            };
            assert_eq!((monitor.graph(), monitor.plate()), (graph, plate));
            assert_eq!(monitor.draws(), graph != BarGraph::None);
            assert!(!monitor.adjusted());
            monitor.graphs = [("cpu".into(), BarGraph::Bar)].into();
            assert_eq!(monitor.graph_of(&cpu), BarGraph::Bar);
            assert_eq!(monitor.graph_of(&read("gpu")), graph);
            monitor.graph = Some(BarGraph::None);
            monitor.plate = Some(BarPlate::Card);
            assert_eq!(monitor.graph_of(&read("gpu")), BarGraph::None);
            assert_eq!(monitor.plate(), BarPlate::Card);
            assert!(monitor.draws() && monitor.adjusted());
            monitor.plain();
            assert_eq!((monitor.graph(), monitor.plate()), (graph, plate));
            assert_eq!(monitor.style, style);
        }
    }

    #[test]
    fn a_rate_by_itself_has_what_its_pair_has() {
        let mut own: BTreeMap<String, u8> = [("network".into(), 1), ("disk".into(), 2)].into();
        let received = read("network").halves()[0].clone();
        assert_eq!(received.rate, Some(Rate::In));
        assert_eq!(own_of(&own, &received), Some(&1));
        own.insert(received.text(), 3);
        assert_eq!(own_of(&own, &received), Some(&3));
        assert_eq!(own_of(&own, &read("network")), Some(&1));
        assert_eq!(own_of(&own, &read("cpu")), None);
    }

    #[test]
    fn only_colours_of_known_readings_are_kept() {
        let tones = [
            ("cpu", "#12ab34"),
            ("gpu", "blue"),
            ("nothing", "#112233"),
            ("in:network", "445566"),
        ]
        .map(|(key, tone)| (key.to_owned(), tone.to_owned()));
        let kept = reading_tones(tones.into());
        let kept = kept.iter().map(|(key, tone)| (key.as_str(), tone.as_str()));
        let expected = [("cpu", "#12AB34"), ("in:network", "#445566")];
        assert_eq!(kept.collect::<Vec<_>>(), expected);
    }

    #[test]
    fn a_look_goes_from_one_monitor_to_another() {
        let mut from = DesktopMonitor {
            style: DeskStyle::Tiles,
            corner: 12,
            zoom: 120,
            metrics: vec![Metric::Gpu.into()],
            titles: [("gpu".into(), "G".into())].into(),
            ..Default::default()
        };
        assert!(from.adjusted());
        let look = DesktopLook::from(&from);
        let mut to = DesktopMonitor::default();
        look.clone().put(&mut to);
        assert_eq!(DesktopLook::from(&to), look);
        assert_eq!(to.metrics, DesktopMonitor::default().metrics);
        // As it comes, it keeps what it shows and is called.
        from.plain();
        assert!(!from.adjusted());
        assert_eq!(
            (from.style, from.corner),
            (DeskStyle::Tiles, DEFAULT_CORNER)
        );
        assert_eq!(from.metrics, [Reading::from(Metric::Gpu)]);
        assert_eq!(from.titles.len(), 1);
    }

    #[test]
    fn looks_are_kept_once_under_a_name() {
        let look = |name: &str| SavedLook {
            name: name.into(),
            look: TaskbarLook::default(),
        };
        let kept = distinct_looks(vec![look(" A\n"), look("B"), look("A"), look(" ")]);
        let names = kept.iter().map(|look| look.name.as_str());
        assert_eq!(names.collect::<Vec<_>>(), ["A", "B"]);
        let many = (0..20).map(|at| look(&at.to_string())).collect();
        assert_eq!(distinct_looks(many).len(), MAX_LOOKS);
        assert_eq!(look_name(&"长".repeat(40)).chars().count(), MAX_LOOK_NAME);
    }

    #[test]
    fn a_look_that_does_not_read_leaves_the_others() {
        let saved = r##"{ "looks": [
            { "name": "A", "look": { "style": "figures", "graph": "bar", "later": 1 } },
            7,
            { "name": "B", "look": { "rows": "two" } }
        ], "graph": "later", "tones": 3, "graphs": { "cpu": "bar", "gpu": "later" } }"##;
        let monitor: TaskbarMonitor = serde_json::from_str(saved).unwrap();
        assert_eq!(monitor.looks.len(), 1);
        assert_eq!(monitor.looks[0].look.style, TaskbarStyle::Figures);
        assert_eq!(monitor.looks[0].look.graph, Some(BarGraph::Bar));
        assert_eq!(monitor.looks[0].look.rows, TaskbarMonitor::default().rows);
        assert!(!monitor.looks[0].look.text_shadow);
        assert!(monitor.tones.is_empty());
        assert_eq!(monitor.graph, None);
        assert_eq!(monitor.graphs, [("cpu".to_owned(), BarGraph::Bar)].into());
    }

    #[test]
    fn taskbar_look_tracks_and_resets_text_shadow() {
        let mut monitor = TaskbarMonitor::default();
        assert!(!monitor.adjusted());
        monitor.text_shadow = true;
        assert!(monitor.adjusted());
        let saved = TaskbarLook::from(&monitor);
        assert!(saved.text_shadow);

        let mut target = TaskbarMonitor::default();
        saved.put(&mut target);
        assert!(target.text_shadow);

        target.plain();
        assert!(!target.text_shadow);
        assert!(!target.adjusted());
    }
}
