//! Domain models and settings types for the desktop and taskbar monitors.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

/// A reading the desktop and taskbar monitors can show.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Metric {
    /// CPU load, percent.
    Cpu,
    CpuTemperature,
    /// The CPU's clock speed.
    CpuClock,
    /// The CPU package's power, or its cores' where there is no package figure.
    CpuPower,
    /// Memory in use, percent.
    Memory,
    /// Memory in use, bytes.
    MemoryUsed,
    /// The hottest memory module's temperature.
    MemoryTemperature,
    Gpu,
    GpuTemperature,
    /// The GPU's hottest spot, where the driver reports it.
    GpuHotspot,
    GpuMemoryTemperature,
    /// Dedicated GPU memory in use, percent.
    GpuMemory,
    GpuClock,
    GpuPower,
    GpuFan,
    /// Read and write rates of all disks.
    Disk,
    /// The busiest disk's active time.
    DiskActive,
    /// The hottest disk's temperature.
    DiskTemperature,
    /// Receive and send rates of all adapters.
    Network,
    /// The fastest motherboard fan's speed.
    BoardFan,
    /// The battery's charge.
    Battery,
    /// Net battery power across all batteries (negative while discharging, i.e. whole-system DC draw; positive while charging).
    BatteryPower,
    /// Time since Windows started.
    Uptime,
}

impl Metric {
    /// Every metric, in the order the components page offers them and the
    /// monitors show them: by device.
    pub const ALL: [Metric; 23] = [
        Metric::Cpu,
        Metric::CpuTemperature,
        Metric::CpuClock,
        Metric::CpuPower,
        Metric::Memory,
        Metric::MemoryUsed,
        Metric::MemoryTemperature,
        Metric::Gpu,
        Metric::GpuTemperature,
        Metric::GpuHotspot,
        Metric::GpuMemoryTemperature,
        Metric::GpuMemory,
        Metric::GpuClock,
        Metric::GpuPower,
        Metric::GpuFan,
        Metric::Disk,
        Metric::DiskActive,
        Metric::DiskTemperature,
        Metric::Network,
        Metric::BoardFan,
        Metric::Battery,
        Metric::BatteryPower,
        Metric::Uptime,
    ];

    /// The metric reads one device of several when given one: a GPU, a
    /// disk, a network adapter or a motherboard fan.
    pub fn per_device(self) -> bool {
        matches!(
            self,
            Metric::Gpu
                | Metric::GpuTemperature
                | Metric::GpuHotspot
                | Metric::GpuMemoryTemperature
                | Metric::GpuMemory
                | Metric::GpuClock
                | Metric::GpuPower
                | Metric::GpuFan
                | Metric::Disk
                | Metric::DiskActive
                | Metric::DiskTemperature
                | Metric::Network
                | Metric::BoardFan
        )
    }

    /// The metric shows two rates rather than one value: received and sent,
    /// read and written.
    pub fn paired(self) -> bool {
        matches!(self, Metric::Disk | Metric::Network)
    }

    /// Its saved name, `cpuTemperature` say.
    pub fn name(self) -> String {
        match serde_json::to_value(self) {
            Ok(serde_json::Value::String(name)) => name,
            _ => String::new(),
        }
    }

    /// The metrics with limits of their own, in the order the thresholds
    /// list them.
    pub const LIMITED: [Metric; 20] = [
        Metric::Cpu,
        Metric::CpuTemperature,
        Metric::CpuClock,
        Metric::CpuPower,
        Metric::Memory,
        Metric::MemoryTemperature,
        Metric::Gpu,
        Metric::GpuTemperature,
        Metric::GpuHotspot,
        Metric::GpuMemoryTemperature,
        Metric::GpuMemory,
        Metric::GpuClock,
        Metric::GpuPower,
        Metric::GpuFan,
        Metric::Disk,
        Metric::DiskActive,
        Metric::DiskTemperature,
        Metric::Network,
        Metric::BoardFan,
        Metric::Battery,
    ];

    /// The metric whose limits colour it: memory in use (bytes) follows the
    /// share of memory in use. None for uptime.
    pub fn limited_by(self) -> Option<Metric> {
        match self {
            Metric::MemoryUsed => Some(Metric::Memory),
            metric if Metric::LIMITED.contains(&metric) => Some(metric),
            _ => None,
        }
    }
}

/// How long a reading may stay past a limit before its colour changes, in
/// seconds; 0 changes it at once.
pub const LIMIT_HOLDS: [u8; 4] = [0, 3, 5, 10];

/// When a reading counts as high (its value turns amber) or critical (red).
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Limit {
    /// The value it is high from; none for the built-in limit: 80 (percent
    /// or °C), a disk's own warning temperature, 20 % of battery charge. A
    /// rate has none built in and is high only from a value set here, in
    /// bytes a second.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub high: Option<f64>,
    /// The value it is critical from; none: never.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub critical: Option<f64>,
    /// Seconds it stays past a limit before its colour changes, one of
    /// `LIMIT_HOLDS`. With any, it also changes back only once a little
    /// inside the limit again, so that a value about the limit does not
    /// flicker.
    #[serde(skip_serializing_if = "at_once")]
    pub hold: u8,
    /// The high limit as it was when turned off, offered again as it is
    /// turned back on; none while it is on. Colours nothing: a version
    /// that does not know it reads the limit as off.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub high_off: Option<f64>,
    /// The critical limit as it was when turned off, as `high_off`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub critical_off: Option<f64>,
}

fn at_once(hold: &u8) -> bool {
    *hold == 0
}

impl Limit {
    /// What of it can be used: finite values of zero or more, and a hold on
    /// offer. A limit kept while off goes once the limit is on.
    pub fn sanitized(self) -> Self {
        let usable = |value: Option<f64>| value.filter(|value| value.is_finite() && *value >= 0.);
        let high = usable(self.high);
        let critical = usable(self.critical);
        Self {
            high,
            critical,
            hold: if LIMIT_HOLDS.contains(&self.hold) {
                self.hold
            } else {
                0
            },
            high_off: usable(self.high_off).filter(|_| high.is_none()),
            critical_off: usable(self.critical_off).filter(|_| critical.is_none()),
        }
    }
}

/// The limits set for the readings that the monitors and the tray icon
/// colour, by metric (`Metric::name`); a metric not here keeps the built-in
/// ones. Saved only as changed.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Thresholds(pub BTreeMap<String, Limit>);

impl Thresholds {
    /// The limits `metric` follows: those set for it, or for the metric it
    /// follows (`Metric::limited_by`); the built-in ones when none are set.
    pub fn limit(&self, metric: Metric) -> Limit {
        metric
            .limited_by()
            .and_then(|metric| self.0.get(&metric.name()))
            .copied()
            .unwrap_or_default()
    }

    /// Keep non-default limits, including entries this version cannot apply,
    /// so that saving settings preserves limits set by newer versions.
    pub fn sanitized(self) -> Self {
        Self(
            self.0
                .into_iter()
                .filter_map(|(name, limit)| {
                    let limit = limit.sanitized();
                    (limit != Limit::default()).then_some((name, limit))
                })
                .collect(),
        )
    }
}

/// A reading a monitor shows: a metric, of one device or of the default
/// one. Without a device, GPU readings follow the GPU with the most
/// dedicated memory, disk and network rates add up every disk and adapter,
/// and a disk's active time and temperature are the busiest and the hottest
/// disk's. Saved as the metric's name, followed by `@` and the device's key
/// when it has one: `diskTemperature@disk:nvme|Samsung SSD 990 PRO 2TB|2000398934016`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Reading {
    pub metric: Metric,
    /// The device's key, as the interface makes it from what the device
    /// reports (its model, its name), so that it outlasts restarts.
    pub device: Option<String>,
}

impl From<Metric> for Reading {
    fn from(metric: Metric) -> Self {
        Self {
            metric,
            device: None,
        }
    }
}

impl Reading {
    /// A reading as saved; none for a metric this version does not know. A
    /// device on a metric that reads none is left out.
    pub fn parse(text: &str) -> Option<Self> {
        let (name, device) = match text.split_once('@') {
            Some((name, device)) => (name, Some(device)),
            None => (text, None),
        };
        let metric: Metric = serde_json::from_value(serde_json::Value::String(name.into())).ok()?;
        Some(Self {
            metric,
            device: device
                .filter(|device| !device.is_empty() && metric.per_device())
                .map(str::to_owned),
        })
    }

    pub fn text(&self) -> String {
        match &self.device {
            Some(device) => format!("{}@{device}", self.metric.name()),
            None => self.metric.name(),
        }
    }
}

impl Serialize for Reading {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.text())
    }
}

impl<'de> Deserialize<'de> for Reading {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let text = String::deserialize(d)?;
        Reading::parse(&text)
            .ok_or_else(|| serde::de::Error::custom(format!("unknown reading {text}")))
    }
}

/// A list of readings as saved: ones this version does not know (from a
/// newer Argus, or a hand edit) and repeats are left out, keeping the rest.
pub fn lenient_metrics<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<Reading>, D::Error> {
    let mut readings = Vec::new();
    if let serde_json::Value::Array(names) = serde_json::Value::deserialize(d)? {
        for name in names {
            if let Some(reading) = name.as_str().and_then(Reading::parse)
                && !readings.contains(&reading)
            {
                readings.push(reading);
            }
        }
    }
    Ok(readings)
}

/// An order of metrics as saved: ones this version does not know and
/// repeats are left out, keeping the rest.
pub fn lenient_order<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<Metric>, D::Error> {
    let mut order = Vec::new();
    if let serde_json::Value::Array(names) = serde_json::Value::deserialize(d)? {
        for name in names {
            if let Ok(metric) = serde_json::from_value::<Metric>(name)
                && !order.contains(&metric)
            {
                order.push(metric);
            }
        }
    }
    Ok(order)
}

/// The window opacities the monitors offer, percent.
pub const MONITOR_OPACITIES: [u8; 5] = [100, 90, 80, 70, 60];

/// Settings stored by name: a name this version does not know reads as the
/// default.
macro_rules! named {
    ($(#[$meta:meta])* $name:ident { $($(#[$variant_meta:meta])* $variant:ident = $text:literal),+ $(,)? }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
        #[serde(from = "String", into = "String")]
        pub enum $name {
            $($(#[$variant_meta])* $variant),+
        }

        impl From<String> for $name {
            fn from(name: String) -> Self {
                match name.as_str() {
                    $($text => $name::$variant,)+
                    _ => $name::default(),
                }
            }
        }

        impl From<$name> for String {
            fn from(value: $name) -> Self {
                match value {
                    $($name::$variant => $text,)+
                }
                .into()
            }
        }
    };
}

named! {
    /// How the desktop monitor lays its readings out.
    DeskLayout {
        /// A panel of groups, one device's readings to a group.
        #[default]
        Panel = "panel",
        /// One line along a screen edge, wrapping between groups where the
        /// display is too narrow.
        Strip = "strip",
    }
}

named! {
    /// How the desktop monitor's panel shows a group.
    DeskStyle {
        /// Names, bars and values.
        #[default]
        List = "list",
        /// Names and values beside the group's recent curve.
        Curves = "curves",
        /// A tile a group, a ring for its first reading.
        Gauges = "gauges",
        /// A tile a group over its recent curve or with a bar, as many to a
        /// row as the width chosen holds.
        Tiles = "tiles",
        /// A line a group without curves or bars, as wide as its readings.
        Matrix = "matrix",
    }
}

impl DeskStyle {
    /// Every style, in the order they are offered.
    pub const ALL: [Self; 5] = [
        Self::Tiles,
        Self::Matrix,
        Self::List,
        Self::Curves,
        Self::Gauges,
    ];

    /// It shows a block a device (`desk_blocks`), in the strip too; in the
    /// other styles the strip looks one way.
    pub fn blocks(self) -> bool {
        matches!(self, Self::Tiles | Self::Matrix)
    }
}

named! {
    /// What the desktop monitor's tiles show beside a device's values.
    DeskGraph {
        /// The recent values, the tile's top edge their upper limit.
        #[default]
        Curve = "curve",
        /// A bar filled as far as the latest value goes towards that limit.
        Bar = "bar",
        None = "none",
    }
}

named! {
    /// How much of each device the desktop monitor's matrix shows.
    DeskColumns {
        /// Its first two values.
        Brief = "brief",
        /// Every reading.
        #[default]
        Full = "full",
        /// Every reading, the devices in two columns.
        Double = "double",
    }
}

/// The tiles' widths on offer, pixels at 100 % scale, and the one they
/// start at: two tiles to a row.
pub const TILES_WIDTH: std::ops::RangeInclusive<u16> = 164..=1000;
pub const DEFAULT_TILES_WIDTH: u16 = 336;
/// How much the desktop monitor's content may be enlarged, percent.
pub const DESK_ZOOM: std::ops::RangeInclusive<u8> = 75..=160;

named! {
    /// How the panel's list and curves set one group apart from the next.
    DeskGrouping {
        #[default]
        Cards = "cards",
        /// A strip in the device's colour before each group.
        Stripes = "stripes",
        /// A line between groups.
        Rules = "rules",
    }
}

/// The desktop monitor: a small window of live readings that stays on the
/// desktop outside the main window.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct DesktopMonitor {
    pub enabled: bool,
    /// What it shows, in this order.
    #[serde(deserialize_with = "lenient_metrics")]
    pub metrics: Vec<Reading>,
    /// How the kinds of reading (CPU, memory, GPU, disk, network, the rest)
    /// and each kind's metrics were arranged on the components page: the
    /// kinds in the order of their first metrics here. Metrics it leaves
    /// out go after the others of their kind, in the order offered
    /// (`Metric::ALL`); empty, everything is in that order. `metrics`
    /// keeps to it.
    #[serde(deserialize_with = "lenient_order")]
    pub order: Vec<Metric>,
    pub layout: DeskLayout,
    pub style: DeskStyle,
    pub grouping: DeskGrouping,
    /// It stays above other windows.
    pub topmost: bool,
    /// It cannot be dragged.
    pub locked: bool,
    /// Clicks pass through it to the windows below.
    pub click_through: bool,
    /// The pointer resting on a group of readings opens the card of its
    /// device beside the window.
    pub card: bool,
    /// Normal value color mode (`system` or `custom`).
    #[serde(deserialize_with = "lenient_monitor")]
    pub value_color_mode: ColorMode,
    /// Custom `#RRGGBB` color for normal values when `value_color_mode` is `custom`.
    #[serde(deserialize_with = "lenient_monitor")]
    pub value_color: String,
    /// The whole window's, percent; one of `MONITOR_OPACITIES`.
    pub opacity: u8,
    /// How opaque what lies under the text and the curves is, percent:
    /// at 0 they alone show over the desktop.
    #[serde(deserialize_with = "lenient_percent")]
    pub background: u8,
    /// Its content's size, percent (`DESK_ZOOM`).
    #[serde(deserialize_with = "lenient_percent")]
    pub zoom: u8,
    /// How wide the tiles are together, pixels at 100 % scale
    /// (`TILES_WIDTH`).
    #[serde(deserialize_with = "lenient_tiles_width")]
    pub tiles_width: u16,
    pub columns: DeskColumns,
    /// What the tiles show beside their values, and the devices that show
    /// another, by group (`desk_blocks::Block::key`).
    pub graph: DeskGraph,
    #[serde(deserialize_with = "lenient_monitor")]
    pub graphs: BTreeMap<String, DeskGraph>,
    /// The devices whose tile takes the room of two, by group.
    #[serde(deserialize_with = "lenient_monitor")]
    pub wide: BTreeSet<String>,
    /// Devices' own names on it, by group, and values', by
    /// `desk_name_of`; kept as `TaskbarMonitor::names` are.
    #[serde(deserialize_with = "lenient_monitor")]
    pub titles: BTreeMap<String, String>,
    #[serde(deserialize_with = "lenient_monitor")]
    pub names: BTreeMap<String, String>,
    /// Pairs of rates shown the other way round, as
    /// `TaskbarMonitor::swapped`.
    #[serde(deserialize_with = "lenient_monitor")]
    pub swapped: BTreeSet<String>,
    /// Its top-left corner on the virtual screen, physical pixels; none
    /// until it was first moved (it then opens at the top right of the
    /// primary display).
    pub position: Option<[i32; 2]>,
}

impl Default for DesktopMonitor {
    fn default() -> Self {
        Self {
            enabled: false,
            metrics: [
                Metric::Cpu,
                Metric::Memory,
                Metric::Gpu,
                Metric::Disk,
                Metric::Network,
            ]
            .map(Reading::from)
            .to_vec(),
            order: Vec::new(),
            layout: DeskLayout::default(),
            style: DeskStyle::default(),
            grouping: DeskGrouping::default(),
            topmost: true,
            locked: false,
            click_through: false,
            card: true,
            value_color_mode: ColorMode::Monochrome,
            value_color: DEFAULT_VALUE_COLOR.to_owned(),
            opacity: 100,
            background: 100,
            zoom: 100,
            tiles_width: DEFAULT_TILES_WIDTH,
            columns: DeskColumns::default(),
            graph: DeskGraph::default(),
            graphs: BTreeMap::new(),
            wide: BTreeSet::new(),
            titles: BTreeMap::new(),
            names: BTreeMap::new(),
            swapped: BTreeSet::new(),
            position: None,
        }
    }
}

impl DesktopMonitor {
    /// Whether it is on the desktop: turned on, and with something to show.
    pub fn shown(&self) -> bool {
        self.enabled && !self.metrics.is_empty()
    }

    /// Whether dragging its left or right edge changes its width: the
    /// tiles take any, the matrix the one of its forms (`DeskColumns`).
    pub fn stretches(&self) -> bool {
        !self.locked && self.layout == DeskLayout::Panel && self.style.blocks()
    }

    /// What the tile of `group` shows beside its values.
    pub fn graph_of(&self, group: &str) -> DeskGraph {
        self.graphs.get(group).copied().unwrap_or(self.graph)
    }

    /// Sizes and names out of range (a hand edit) as the nearest on offer.
    pub fn sanitize(&mut self) {
        self.background = self.background.min(100);
        self.zoom = self.zoom.clamp(*DESK_ZOOM.start(), *DESK_ZOOM.end());
        self.tiles_width = self
            .tiles_width
            .clamp(*TILES_WIDTH.start(), *TILES_WIDTH.end());
        // One that says what every device shows anyway says nothing.
        let graph = self.graph;
        self.graphs.retain(|_, own| *own != graph);
        self.titles = own_names(&self.titles, |group| Some(group.to_owned()));
        self.names = own_names(&self.names, desk_name_key);
        self.swapped = taskbar_swapped(&self.swapped);
    }
}

/// Own names as kept: each under the key `key` makes of its own, cut as
/// `taskbar_name` cuts it; one without a key, or with nothing left, goes.
fn own_names(
    names: &BTreeMap<String, String>,
    key: impl Fn(&str) -> Option<String>,
) -> BTreeMap<String, String> {
    names
        .iter()
        .filter_map(|(of, name)| Some((key(of)?, taskbar_name(name)?)))
        .collect()
}

/// Before a pair's reading, the key of its second rate's own name.
const SECOND: char = '+';

/// What `DesktopMonitor::names` holds the own name of `reading`'s value
/// `at` under: the reading as saved, after a `+` for a pair's second rate.
pub fn desk_name_of(reading: &Reading, at: usize) -> String {
    if at == 0 {
        reading.text()
    } else {
        format!("{SECOND}{}", reading.text())
    }
}

/// `key` as `desk_name_of` writes it; none for a reading this version does
/// not know, or for a second rate of a reading of one value.
pub fn desk_name_key(key: &str) -> Option<String> {
    let second = key.strip_prefix(SECOND);
    let reading = Reading::parse(second.unwrap_or(key))?;
    (second.is_none() || reading.metric.paired())
        .then(|| desk_name_of(&reading, usize::from(second.is_some())))
}

/// A percent as saved; one that does not read (a hand edit) is 100.
fn lenient_percent<'de, D: serde::Deserializer<'de>>(d: D) -> Result<u8, D::Error> {
    let value = serde_json::Value::deserialize(d)?;
    Ok(serde_json::from_value(value).unwrap_or(100))
}

/// The tiles' width as saved; one that does not read is the default.
fn lenient_tiles_width<'de, D: serde::Deserializer<'de>>(d: D) -> Result<u16, D::Error> {
    let value = serde_json::Value::deserialize(d)?;
    Ok(serde_json::from_value(value).unwrap_or(DEFAULT_TILES_WIDTH))
}

/// Where on the taskbar the taskbar monitor sits. Stored as its name; one
/// this version does not know reads as none chosen (`TaskbarMonitor::place`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TaskbarPlace {
    /// Beside the notification area.
    Tray,
    /// At the start of the taskbar: before the centred buttons of Windows
    /// 11's own taskbar, after the start button of a classic one, its task
    /// buttons moving along; beside the tray on Windows 11's own taskbar
    /// with its buttons on the left.
    Start,
}

impl TaskbarPlace {
    /// Where the monitor sits while no place was chosen: at the start of
    /// Windows 11's own taskbar with its buttons centred (`centred`), which
    /// leaves that end free; beside the tray on any other taskbar, whose
    /// start the buttons take.
    pub fn usual(centred: bool) -> Self {
        if centred {
            TaskbarPlace::Start
        } else {
            TaskbarPlace::Tray
        }
    }
}

/// The place chosen; one that does not read is none.
fn lenient_place<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<TaskbarPlace>, D::Error> {
    let value = serde_json::Value::deserialize(d)?;
    Ok(serde_json::from_value(value).ok())
}

/// The most the taskbar monitor keeps from where it sits, pixels at 100 %
/// scale: more than any taskbar is long.
pub const MAX_TASKBAR_OFFSET: u16 = 4000;

/// How far the taskbar monitor keeps from where it sits on each side,
/// pixels at 100 % scale, scaled as the taskbar is: beside the tray, from
/// the tray (from News and interests where that shows beside it); at the
/// taskbar's start, from its start (after the widgets button). Each side
/// keeps its own, so the monitor that falls back to the tray takes the
/// tray's. Where the room ends first, the monitor stops at its end and the
/// offset stays as saved.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TaskbarOffsets {
    pub tray: u16,
    pub start: u16,
}

impl TaskbarOffsets {
    /// The offset on `side`.
    pub fn of(self, side: TaskbarPlace) -> u16 {
        match side {
            TaskbarPlace::Tray => self.tray,
            TaskbarPlace::Start => self.start,
        }
    }

    /// These offsets with `side`'s `offset`, at most `MAX_TASKBAR_OFFSET`.
    pub fn with(self, side: TaskbarPlace, offset: u16) -> Self {
        let offset = offset.min(MAX_TASKBAR_OFFSET);
        match side {
            TaskbarPlace::Tray => Self {
                tray: offset,
                ..self
            },
            TaskbarPlace::Start => Self {
                start: offset,
                ..self
            },
        }
    }
}

/// How the taskbar monitor shows its readings. Stored as its name; one
/// this version does not know reads as the default.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(from = "String", into = "String")]
pub enum TaskbarStyle {
    /// Names and values in two rows.
    #[default]
    Labels,
    /// Names and values in two rows, each reading over its recent curve,
    /// faint enough to read through.
    Graphs,
    /// A tile per reading: its name and value over its recent curve.
    Curves,
    /// A rounded capsule per reading, marked with a dot in its device's
    /// colour, in one row.
    Capsules,
    /// A small name in its device's colour over a large figure.
    Figures,
}

impl From<String> for TaskbarStyle {
    fn from(name: String) -> Self {
        match name.as_str() {
            "graphs" => TaskbarStyle::Graphs,
            "curves" => TaskbarStyle::Curves,
            "capsules" => TaskbarStyle::Capsules,
            "figures" => TaskbarStyle::Figures,
            _ => TaskbarStyle::Labels,
        }
    }
}

impl From<TaskbarStyle> for String {
    fn from(style: TaskbarStyle) -> Self {
        match style {
            TaskbarStyle::Labels => "labels",
            TaskbarStyle::Graphs => "graphs",
            TaskbarStyle::Curves => "curves",
            TaskbarStyle::Capsules => "capsules",
            TaskbarStyle::Figures => "figures",
        }
        .into()
    }
}

/// How large the taskbar monitor's text is. Stored as its name; one this
/// version does not know reads as the default.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(from = "String", into = "String")]
pub enum TaskbarSize {
    Small,
    #[default]
    Medium,
    Large,
}

impl TaskbarSize {
    /// What it multiplies the text's size by.
    pub fn factor(self) -> f32 {
        match self {
            TaskbarSize::Small => 0.85,
            TaskbarSize::Medium => 1.,
            TaskbarSize::Large => 1.1,
        }
    }
}

impl From<String> for TaskbarSize {
    fn from(name: String) -> Self {
        match name.as_str() {
            "small" => TaskbarSize::Small,
            "large" => TaskbarSize::Large,
            _ => TaskbarSize::default(),
        }
    }
}

impl From<TaskbarSize> for String {
    fn from(size: TaskbarSize) -> Self {
        match size {
            TaskbarSize::Small => "small",
            TaskbarSize::Medium => "medium",
            TaskbarSize::Large => "large",
        }
        .into()
    }
}

/// How many decimals the taskbar monitor writes its percents, degrees and
/// rates with. Stored as its name; one this version does not know reads as
/// the default.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(from = "String", into = "String")]
pub enum Decimals {
    /// As everywhere else in Argus: whole percents and degrees, and rates
    /// to their unit's own (whole kilobytes, tenths of a megabyte,
    /// hundredths of a gigabyte; tenths of every bit rate).
    #[default]
    Auto,
    /// Whole numbers.
    None,
    /// Tenths.
    One,
}

impl From<String> for Decimals {
    fn from(name: String) -> Self {
        match name.as_str() {
            "0" => Decimals::None,
            "1" => Decimals::One,
            _ => Decimals::Auto,
        }
    }
}

impl From<Decimals> for String {
    fn from(decimals: Decimals) -> Self {
        match decimals {
            Decimals::Auto => "auto",
            Decimals::None => "0",
            Decimals::One => "1",
        }
        .into()
    }
}

/// How the taskbar monitor writes its values. At its defaults it writes
/// them as the desktop monitor and the rest of Argus do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ValueFormat {
    /// Rates by their unit's first letter alone ("1.2M" for 1.2 MB/s), in
    /// kilobytes (kilobits) at least.
    pub brief: bool,
    /// Rates in megabytes (megabits) at least, so that a small one keeps
    /// its unit.
    pub megabytes: bool,
    pub decimals: Decimals,
    /// Percents without their sign.
    pub bare: bool,
    /// How many of the latest samples a value is the average of: 1 for
    /// none, up to `MAX_AVERAGE`.
    pub average: u8,
}

/// The most samples a taskbar value averages.
pub const MAX_AVERAGE: u8 = 3;

impl Default for ValueFormat {
    fn default() -> Self {
        Self {
            brief: false,
            megabytes: false,
            decimals: Decimals::Auto,
            bare: false,
            average: 1,
        }
    }
}

impl ValueFormat {
    /// An average out of range (a hand edit) as the nearest on offer.
    pub fn sanitized(self) -> Self {
        Self {
            average: self.average.clamp(1, MAX_AVERAGE),
            ..self
        }
    }
}

/// How a monitor colors its labels or normal values.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(from = "String", into = "String")]
pub enum ColorMode {
    #[default]
    Monochrome,
    Colored,
    Custom,
}

impl From<String> for ColorMode {
    fn from(name: String) -> Self {
        match name.as_str() {
            "device" | "colored" => ColorMode::Colored,
            "custom" => ColorMode::Custom,
            _ => ColorMode::Monochrome,
        }
    }
}

impl From<ColorMode> for String {
    fn from(mode: ColorMode) -> Self {
        match mode {
            ColorMode::Monochrome => "monochrome",
            ColorMode::Colored => "colored",
            ColorMode::Custom => "custom",
        }
        .into()
    }
}

/// Default custom color for labels (pure black) and values (status green).
pub const DEFAULT_LABEL_COLOR: &str = "#000000";
pub const DEFAULT_VALUE_COLOR: &str = "#1F9D55";
/// Default custom color and opacity for the taskbar monitor's background card.
pub const DEFAULT_TASKBAR_BACKGROUND_COLOR: &str = "#18181B";
pub const DEFAULT_TASKBAR_BACKGROUND_OPACITY: u8 = 80;

named! {
    /// How the taskbar monitor colors its optional background card.
    TaskbarBackgroundColorMode {
        #[default]
        Theme = "theme",
        Dark = "dark",
        Light = "light",
        Custom = "custom",
    }
}

pub const TASKBAR_FONT_WEIGHTS: [u16; 2] = [0, 700];

/// Parses `#RRGGBB` or `RRGGBB` into `[r, g, b]`.
pub fn parse_hex_color(text: &str) -> Option<[u8; 3]> {
    let trimmed = text.trim();
    let raw = trimmed.strip_prefix('#').unwrap_or(trimmed);
    if raw.len() != 6 || !raw.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let r = u8::from_str_radix(&raw[0..2], 16).ok()?;
    let g = u8::from_str_radix(&raw[2..4], 16).ok()?;
    let b = u8::from_str_radix(&raw[4..6], 16).ok()?;
    Some([r, g, b])
}

/// Normalizes a `#RRGGBB` color string, returning `None` when invalid.
pub fn normalize_hex_color(text: &str) -> Option<String> {
    parse_hex_color(text).map(|[r, g, b]| format!("#{r:02X}{g:02X}{b:02X}"))
}

/// The taskbar monitor: live readings on the primary display's taskbar.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TaskbarMonitor {
    pub enabled: bool,
    /// What it shows, in this order.
    #[serde(deserialize_with = "lenient_metrics")]
    pub metrics: Vec<Reading>,
    /// How its readings were arranged, as the desktop monitor's `order`.
    #[serde(deserialize_with = "lenient_order")]
    pub order: Vec<Metric>,
    /// Where it was chosen to sit; none until a place is chosen, which
    /// leaves it to the taskbar it sits on (`TaskbarPlace::usual`).
    #[serde(deserialize_with = "lenient_place")]
    pub place: Option<TaskbarPlace>,
    /// How far it keeps from where it sits, on each side; offsets that do
    /// not read (a hand edit) are none.
    #[serde(deserialize_with = "lenient_monitor")]
    pub offsets: TaskbarOffsets,
    pub style: TaskbarStyle,
    /// The text's size, for every style.
    pub size: TaskbarSize,
    /// The family its text is set in, by the name the system lists it
    /// under in English (`font_family`); empty for the default, Segoe UI
    /// Variable. While the system lacks the family, or it cannot show the
    /// readings (a symbol font), the default stands in and this stays. A
    /// value that does not read (a hand edit) is the default too.
    #[serde(deserialize_with = "lenient_monitor")]
    pub font: String,
    /// Text weight, with zero keeping the default weights for names and values.
    #[serde(deserialize_with = "lenient_monitor")]
    pub font_weight: u16,
    /// One row of labels or two on a horizontal taskbar; the other styles
    /// need two rows and ignore it.
    pub rows: u8,
    /// How taskbar labels are colored (`monochrome`, `colored`, `custom`).
    #[serde(deserialize_with = "lenient_monitor")]
    pub label_color_mode: ColorMode,
    /// Custom `#RRGGBB` color for labels when `label_color_mode` is `custom`.
    #[serde(deserialize_with = "lenient_monitor")]
    pub label_color: String,
    /// How normal values are colored (`monochrome`, `colored`, `custom`).
    #[serde(deserialize_with = "lenient_monitor")]
    pub value_color_mode: ColorMode,
    /// Custom `#RRGGBB` color for normal values when `value_color_mode` is `custom`.
    #[serde(deserialize_with = "lenient_monitor")]
    pub value_color: String,
    /// How opaque the monitor is, percent; one of `MONITOR_OPACITIES`. The
    /// taskbar's own background always shows through when the background card
    /// is off.
    pub opacity: u8,
    /// Whether to draw a rounded background card behind the monitor.
    pub background_enabled: bool,
    /// How the background card is colored (`theme`, `dark`, `light`, `custom`).
    #[serde(deserialize_with = "lenient_monitor")]
    pub background_color_mode: TaskbarBackgroundColorMode,
    /// Custom `#RRGGBB` color for the background card when
    /// `background_color_mode` is `custom`.
    #[serde(deserialize_with = "lenient_background_color")]
    pub background_color: String,
    /// Opacity of the background card, percent (`0..=100`), independent of
    /// foreground text opacity.
    #[serde(deserialize_with = "lenient_background_opacity")]
    pub background_opacity: u8,
    /// The pointer resting on it opens a card: of the device whose readings
    /// it is on, or of the readings with no room.
    pub card: bool,
    /// The display whose taskbar it sits on, by what keeps that display
    /// apart across restarts (its monitor's device path); empty for the
    /// primary display, whichever that is. While that display is away or
    /// shows no taskbar, it sits on the primary display's.
    pub display: String,
    /// How its values are written; one that does not read (a hand edit) is
    /// the default, keeping the other settings.
    #[serde(deserialize_with = "lenient_monitor")]
    pub format: ValueFormat,
    /// Readings' own names on the taskbar, by reading as saved in
    /// `metrics`: one stands for the reading's device name and its
    /// parameter's, which follow the language. A name stays while its
    /// reading is not shown, for when it shows again. A map that does not
    /// read (a hand edit) is empty, keeping the other settings.
    #[serde(deserialize_with = "lenient_monitor")]
    pub names: BTreeMap<String, String>,
    /// Pairs of rates shown the other way up on the taskbar, sent above
    /// received, written above read; by reading as saved in `metrics`. A
    /// reading stays here while it is not shown, as a name does. A set that
    /// does not read (a hand edit) is empty, keeping the other settings.
    #[serde(deserialize_with = "lenient_monitor")]
    pub swapped: BTreeSet<String>,
}

/// The most characters a reading's own name on the taskbar takes.
pub const MAX_TASKBAR_NAME: usize = 12;

/// A reading's own name on the taskbar as typed: control characters as
/// spaces, without spaces around it, cut to `MAX_TASKBAR_NAME` characters;
/// none when nothing is left, for the reading's usual name.
pub fn taskbar_name(typed: &str) -> Option<String> {
    let plain = typed
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect::<String>();
    let name = plain
        .trim()
        .chars()
        .take(MAX_TASKBAR_NAME)
        .collect::<String>();
    let name = name.trim_end();
    (!name.is_empty()).then(|| name.to_owned())
}

/// Font family names longer than this are no family's: DirectWrite has no
/// limit, but installed families keep to a few dozen characters.
const LONGEST_FAMILY: usize = 256;

/// A font family's name as saved: without spaces around it; none for
/// anything but a name of printable characters (empty, typed by hand or
/// written by another version), which stands for the default family.
pub fn font_family(typed: &str) -> Option<String> {
    let name = typed.trim();
    (!name.is_empty()
        && name.chars().count() <= LONGEST_FAMILY
        && !name.chars().any(char::is_control))
    .then(|| name.to_owned())
}

/// Readings' own names as kept: each by its reading as saved
/// (`Reading::text`), cut as `taskbar_name` cuts it; a name for no reading
/// this version knows, or with nothing left, goes.
pub fn taskbar_names(names: &BTreeMap<String, String>) -> BTreeMap<String, String> {
    names
        .iter()
        .filter_map(|(key, name)| Some((Reading::parse(key)?.text(), taskbar_name(name)?)))
        .collect()
}

/// Pairs of rates swapped on the taskbar as kept: each by its reading as
/// saved (`Reading::text`); a reading this version does not know, or one of
/// a single value, goes.
pub fn taskbar_swapped(swapped: &BTreeSet<String>) -> BTreeSet<String> {
    swapped
        .iter()
        .filter_map(|key| Reading::parse(key))
        .filter(|reading| reading.metric.paired())
        .map(|reading| reading.text())
        .collect()
}

impl Default for TaskbarMonitor {
    fn default() -> Self {
        Self {
            enabled: false,
            metrics: [Metric::Cpu, Metric::Memory, Metric::Network]
                .map(Reading::from)
                .to_vec(),
            order: Vec::new(),
            place: None,
            offsets: TaskbarOffsets::default(),
            style: TaskbarStyle::default(),
            size: TaskbarSize::default(),
            font: String::new(),
            font_weight: 0,
            rows: 2,
            label_color_mode: ColorMode::Colored,
            label_color: DEFAULT_LABEL_COLOR.to_owned(),
            value_color_mode: ColorMode::Monochrome,
            value_color: DEFAULT_VALUE_COLOR.to_owned(),
            opacity: 100,
            background_enabled: false,
            background_color_mode: TaskbarBackgroundColorMode::default(),
            background_color: DEFAULT_TASKBAR_BACKGROUND_COLOR.to_owned(),
            background_opacity: DEFAULT_TASKBAR_BACKGROUND_OPACITY,
            card: true,
            display: String::new(),
            format: ValueFormat::default(),
            names: BTreeMap::new(),
            swapped: BTreeSet::new(),
        }
    }
}

/// A monitor's settings as saved, or its defaults when they do not read
/// (a hand edit), keeping the other settings.
pub fn lenient_monitor<'de, D, T>(d: D) -> Result<T, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::de::DeserializeOwned + Default,
{
    Ok(serde_json::from_value(serde_json::Value::deserialize(d)?).unwrap_or_default())
}

/// Reads the taskbar background card's opacity, clamping valid numbers to
/// `0..=100` and falling back to [`DEFAULT_TASKBAR_BACKGROUND_OPACITY`].
pub fn lenient_background_opacity<'de, D>(d: D) -> Result<u8, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = serde_json::Value::deserialize(d)?;
    let parsed = value
        .as_u64()
        .and_then(|n| u8::try_from(n).ok().or(Some(100)))
        .or_else(|| {
            value
                .as_f64()
                .filter(|f| f.is_finite() && *f >= 0.)
                .map(|f| f.round().clamp(0., 100.) as u8)
        });
    Ok(parsed
        .map(|v| v.min(100))
        .unwrap_or(DEFAULT_TASKBAR_BACKGROUND_OPACITY))
}

/// Reads and normalizes the taskbar background card's custom color, falling
/// back to [`DEFAULT_TASKBAR_BACKGROUND_COLOR`] on invalid input.
pub fn lenient_background_color<'de, D>(d: D) -> Result<String, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = serde_json::Value::deserialize(d)?;
    Ok(value
        .as_str()
        .and_then(normalize_hex_color)
        .unwrap_or_else(|| DEFAULT_TASKBAR_BACKGROUND_COLOR.to_owned()))
}

#[cfg(test)]
mod tests {
    use super::{
        DEFAULT_TASKBAR_BACKGROUND_COLOR, DEFAULT_TASKBAR_BACKGROUND_OPACITY, Decimals, DeskGraph,
        DeskStyle, DesktopMonitor, Limit, Metric, TaskbarBackgroundColorMode, TaskbarMonitor,
        TaskbarStyle, Thresholds, ValueFormat, font_family, taskbar_name, taskbar_names,
        taskbar_swapped,
    };
    use std::collections::{BTreeMap, BTreeSet};

    #[test]
    fn the_desktop_monitors_sizes_and_names_are_kept_within_what_is_offered() {
        let mut edited: DesktopMonitor = serde_json::from_value(serde_json::json!({
            "style": "tiles",
            "background": 240,
            "zoom": 20,
            "tilesWidth": 40,
            "graph": "bar",
            "graphs": { "cpu": "curve", "memory": "bar", "gpu": "fromANewerVersion" },
            "titles": { "cpu": "  处理器 ", "memory": " " },
            "names": {
                "cpuTemperature": "核心", "sideways": "?",
                "network": "收", "+network": "发", "+cpu": "?",
            },
            "swapped": ["network", "cpu"],
        }))
        .unwrap();
        edited.sanitize();
        assert_eq!(edited.style, DeskStyle::Tiles);
        assert_eq!((edited.background, edited.zoom), (100, 75));
        assert_eq!(edited.tiles_width, 164);
        assert_eq!(edited.graph_of("cpu"), DeskGraph::Curve);
        assert_eq!(edited.graph_of("memory"), DeskGraph::Bar);
        // What every device shows is not kept for one of them.
        assert!(!edited.graphs.contains_key("memory"));
        assert_eq!(edited.titles.len(), 1);
        assert_eq!(edited.titles["cpu"], "处理器");
        // A pair's two rates each have one; a single value has no second.
        assert_eq!(
            edited.names.keys().collect::<Vec<_>>(),
            ["+network", "cpuTemperature", "network"]
        );
        assert_eq!(edited.swapped.len(), 1);
        // A value of the wrong kind leaves the others as they are.
        let odd: DesktopMonitor = serde_json::from_value(serde_json::json!({
            "style": "matrix", "zoom": "large", "background": -1, "tilesWidth": [], "wide": 3,
        }))
        .unwrap();
        assert_eq!(odd.style, DeskStyle::Matrix);
        assert_eq!((odd.background, odd.zoom, odd.tiles_width), (100, 100, 336));
        assert!(odd.wide.is_empty());
    }

    #[test]
    fn a_font_is_kept_by_name_and_one_that_does_not_read_is_the_default() {
        let read = |font: serde_json::Value| -> TaskbarMonitor {
            serde_json::from_value(serde_json::json!({ "style": "curves", "font": font })).unwrap()
        };
        assert_eq!(read(serde_json::json!("Contoso Sans")).font, "Contoso Sans");
        let edited = read(serde_json::json!(12));
        assert_eq!(edited.font, "");
        assert_eq!(edited.style, TaskbarStyle::Curves);
        assert_eq!(TaskbarMonitor::default().font, "");

        assert_eq!(
            font_family("  Contoso Sans "),
            Some("Contoso Sans".to_owned())
        );
        assert_eq!(font_family("   "), None);
        assert_eq!(font_family("Contoso\u{7}Sans"), None);
        assert_eq!(font_family(&"x".repeat(256)).map(|n| n.len()), Some(256));
        assert_eq!(font_family(&"x".repeat(257)), None);
    }

    #[test]
    fn a_format_that_does_not_read_is_the_default_and_keeps_the_rest() {
        let read = |format: serde_json::Value| -> TaskbarMonitor {
            serde_json::from_value(serde_json::json!({ "style": "curves", "format": format }))
                .unwrap()
        };
        let brief = read(serde_json::json!({ "brief": true, "decimals": "1" }));
        assert_eq!(brief.style, TaskbarStyle::Curves);
        assert_eq!(
            brief.format,
            ValueFormat {
                brief: true,
                decimals: Decimals::One,
                ..ValueFormat::default()
            }
        );
        // A field of the wrong kind, a name from a newer version.
        let edited = read(serde_json::json!({ "brief": "yes", "megabytes": true }));
        assert_eq!(edited.style, TaskbarStyle::Curves);
        assert_eq!(edited.format, ValueFormat::default());
        assert_eq!(
            read(serde_json::json!({ "decimals": "2" })).format.decimals,
            Decimals::Auto
        );
        // An average out of range as the nearest on offer.
        let format = ValueFormat {
            average: 9,
            ..ValueFormat::default()
        }
        .sanitized();
        assert_eq!(format.average, 3);
        assert_eq!(
            ValueFormat {
                average: 0,
                ..format
            }
            .sanitized()
            .average,
            1
        );
    }

    #[test]
    fn names_are_cut_as_kept_and_a_map_that_does_not_read_is_empty() {
        assert_eq!(taskbar_name("  CPU 温度 "), Some("CPU 温度".into()));
        assert_eq!(taskbar_name("a\tb\n"), Some("a b".into()));
        assert_eq!(taskbar_name(" \u{7} "), None);
        // Cut to twelve characters, not bytes, without a space at the end.
        assert_eq!(
            taskbar_name("显卡温度显卡温度显卡温度显卡"),
            Some("显卡温度显卡温度显卡温度".into())
        );
        assert_eq!(taskbar_name("Graphics     d"), Some("Graphics".into()));
        let names = BTreeMap::from([
            ("cpuTemperature".to_owned(), " CPU 温度 ".to_owned()),
            ("gpu@pci:10de".to_owned(), "dGPU".to_owned()),
            ("cpu@nothing".to_owned(), "CPU".to_owned()),
            ("memory".to_owned(), "   ".to_owned()),
            ("sideways".to_owned(), "?".to_owned()),
        ]);
        assert_eq!(
            taskbar_names(&names),
            BTreeMap::from([
                // A device on a metric that reads none is left out.
                ("cpu".to_owned(), "CPU".to_owned()),
                ("cpuTemperature".to_owned(), "CPU 温度".to_owned()),
                ("gpu@pci:10de".to_owned(), "dGPU".to_owned()),
            ])
        );
        let read = |names: serde_json::Value| -> TaskbarMonitor {
            serde_json::from_value(serde_json::json!({ "style": "curves", "names": names }))
                .unwrap()
        };
        assert_eq!(read(serde_json::json!({ "cpu": "处理器" })).names.len(), 1);
        let edited = read(serde_json::json!({ "cpu": 3 }));
        assert_eq!(edited.style, TaskbarStyle::Curves);
        assert!(edited.names.is_empty());
    }

    #[test]
    fn only_pairs_of_rates_are_kept_swapped_and_a_set_that_does_not_read_is_empty() {
        let swapped = [
            "network",
            "disk@nvme|Contoso|1",
            "cpu",
            "network@",
            "sideways",
        ]
        .map(str::to_owned)
        .into_iter()
        .collect::<BTreeSet<_>>();
        assert_eq!(
            taskbar_swapped(&swapped),
            // An empty device is the default one's; a single value and an
            // unknown metric go.
            ["disk@nvme|Contoso|1", "network"]
                .map(str::to_owned)
                .into_iter()
                .collect()
        );
        let read = |swapped: serde_json::Value| -> TaskbarMonitor {
            serde_json::from_value(serde_json::json!({ "style": "curves", "swapped": swapped }))
                .unwrap()
        };
        assert_eq!(read(serde_json::json!(["network"])).swapped.len(), 1);
        let edited = read(serde_json::json!({ "network": true }));
        assert_eq!(edited.style, TaskbarStyle::Curves);
        assert!(edited.swapped.is_empty());
        assert!(TaskbarMonitor::default().swapped.is_empty());
    }

    #[test]
    fn memory_in_use_follows_the_share_and_uptime_has_no_limits() {
        assert_eq!(Metric::MemoryUsed.limited_by(), Some(Metric::Memory));
        for metric in [
            Metric::Network,
            Metric::CpuClock,
            Metric::CpuPower,
            Metric::GpuClock,
            Metric::GpuPower,
            Metric::GpuFan,
            Metric::Disk,
        ] {
            assert_eq!(metric.limited_by(), Some(metric), "{metric:?}");
        }
        assert_eq!(Metric::Uptime.limited_by(), None);
    }

    #[test]
    fn a_metric_without_limits_set_keeps_the_built_in_ones() {
        let thresholds: Thresholds = serde_json::from_value(serde_json::json!({
            "memory": { "high": 90, "hold": 5 },
            "cpuTemperature": { "critical": 95 },
        }))
        .unwrap();
        assert_eq!(thresholds.limit(Metric::Cpu), Limit::default());
        let memory = thresholds.limit(Metric::MemoryUsed);
        assert_eq!(
            (memory.high, memory.critical, memory.hold),
            (Some(90.), None, 5)
        );
        assert_eq!(thresholds.limit(Metric::CpuTemperature).critical, Some(95.));
        assert_eq!(thresholds.limit(Metric::CpuClock), Limit::default());
    }

    #[test]
    fn unusable_limits_are_dropped_and_built_in_ones_not_kept() {
        let thresholds: Thresholds = serde_json::from_value(serde_json::json!({
            "cpu": { "high": -3, "critical": 95, "hold": 7 },
            "gpu": {},
            "uptime": { "high": 4000 },
            "fromANewerVersion": { "high": 1 },
        }))
        .unwrap();
        let kept = thresholds.sanitized();
        assert_eq!(kept.limit(Metric::Uptime), Limit::default());
        assert_eq!(
            kept.limit(Metric::Cpu),
            Limit {
                high: None,
                critical: Some(95.),
                hold: 0,
                ..Default::default()
            }
        );
        // Saved only as changed.
        assert_eq!(
            serde_json::to_value(&kept).unwrap(),
            serde_json::json!({
                "cpu": { "critical": 95.0 },
                "uptime": { "high": 4000.0 },
                "fromANewerVersion": { "high": 1.0 },
            })
        );
    }

    #[test]
    fn a_limit_turned_off_keeps_its_value_until_turned_on() {
        let thresholds: Thresholds = serde_json::from_value(serde_json::json!({
            "network": { "highOff": 3e6, "criticalOff": 1.2e7 },
            "cpuClock": { "high": 4.8, "highOff": 4.5, "criticalOff": -1 },
        }))
        .unwrap();
        let kept = thresholds.sanitized();
        // Kept, but coloring nothing: the limits stay off.
        let network = kept.limit(Metric::Network);
        assert_eq!((network.high, network.critical), (None, None));
        assert_eq!(
            (network.high_off, network.critical_off),
            (Some(3e6), Some(1.2e7))
        );
        // A limit that is on keeps no value for when it is off.
        assert_eq!(
            kept.limit(Metric::CpuClock),
            Limit {
                high: Some(4.8),
                ..Default::default()
            }
        );
        assert_eq!(
            serde_json::to_value(&kept).unwrap(),
            serde_json::json!({
                "network": { "highOff": 3e6, "criticalOff": 1.2e7 },
                "cpuClock": { "high": 4.8 },
            })
        );
    }

    #[test]
    fn taskbar_background_card_defaults_and_lenient_deserialization() {
        let default = TaskbarMonitor::default();
        assert!(!default.background_enabled);
        assert_eq!(
            default.background_color_mode,
            TaskbarBackgroundColorMode::Theme
        );
        assert_eq!(default.background_color, DEFAULT_TASKBAR_BACKGROUND_COLOR);
        assert_eq!(
            default.background_opacity,
            DEFAULT_TASKBAR_BACKGROUND_OPACITY
        );

        // Older settings without background keys stay compatible.
        let legacy: TaskbarMonitor =
            serde_json::from_value(serde_json::json!({ "style": "capsules" })).unwrap();
        assert!(!legacy.background_enabled);
        assert_eq!(
            legacy.background_color_mode,
            TaskbarBackgroundColorMode::Theme
        );
        assert_eq!(legacy.background_color, DEFAULT_TASKBAR_BACKGROUND_COLOR);
        assert_eq!(
            legacy.background_opacity,
            DEFAULT_TASKBAR_BACKGROUND_OPACITY
        );

        // Invalid fields fall back safely and out-of-range opacity clamps.
        let edited: TaskbarMonitor = serde_json::from_value(serde_json::json!({
            "backgroundEnabled": true,
            "backgroundColorMode": "unknown",
            "backgroundColor": "not-a-color",
            "backgroundOpacity": 150,
        }))
        .unwrap();
        assert!(edited.background_enabled);
        assert_eq!(
            edited.background_color_mode,
            TaskbarBackgroundColorMode::Theme
        );
        assert_eq!(edited.background_color, DEFAULT_TASKBAR_BACKGROUND_COLOR);
        assert_eq!(edited.background_opacity, 100);

        let wrong_type: TaskbarMonitor = serde_json::from_value(serde_json::json!({
            "backgroundColor": 123,
            "backgroundOpacity": "oops",
        }))
        .unwrap();
        assert_eq!(
            wrong_type.background_color,
            DEFAULT_TASKBAR_BACKGROUND_COLOR
        );
        assert_eq!(
            wrong_type.background_opacity,
            DEFAULT_TASKBAR_BACKGROUND_OPACITY
        );

        let custom: TaskbarMonitor = serde_json::from_value(serde_json::json!({
            "backgroundColorMode": "custom",
            "backgroundColor": " #2b3a4c ",
            "backgroundOpacity": 65.4,
        }))
        .unwrap();
        assert_eq!(
            custom.background_color_mode,
            TaskbarBackgroundColorMode::Custom
        );
        assert_eq!(custom.background_color, "#2B3A4C");
        assert_eq!(custom.background_opacity, 65);
    }
}
