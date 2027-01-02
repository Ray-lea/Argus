//! Domain models and settings types for the desktop and taskbar monitors.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

/// Settings stored by name: a name this version does not know reads as the
/// default.
macro_rules! named {
    ($(#[$meta:meta])* $name:ident { $($(#[$variant_meta:meta])* $variant:ident = $text:literal),+ $(,)? }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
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

mod groups;
mod look;
mod spacing;
pub use groups::{
    MonitorGroup, free_id, in_order, numbered, regrouped, shown_readings, tidy, whole_readings,
};
pub use look::{
    BarGraph, BarPlate, DEFAULT_CORNER, DesktopLook, MAX_CORNER, MAX_LOOK_NAME, MAX_LOOKS,
    SavedLook, TaskbarLook, by_reading, distinct_looks, look_name, own_of, reading_tones,
};
pub use spacing::{Align, Density, Gap, Gaps, Separator};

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
    Npu,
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
    pub const ALL: [Metric; 24] = [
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
        Metric::Npu,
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
                | Metric::Npu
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
    pub const LIMITED: [Metric; 21] = [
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
        Metric::Npu,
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
/// when it has one: `diskTemperature@disk:nvme|Samsung SSD 990 PRO 2TB|2000398934016`;
/// one rate of a pair, which only a group arranged by hand holds
/// (`MonitorGroup`), after `in:` or `out:`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Reading {
    pub metric: Metric,
    /// The device's key, as the interface makes it from what the device
    /// reports (its model, its name), so that it outlasts restarts.
    pub device: Option<String>,
    /// The one rate of a pair it is; none for both, and for a metric of one
    /// value.
    pub rate: Option<Rate>,
}

/// One rate of a pair.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Rate {
    /// Received, or read.
    In,
    /// Sent, or written.
    Out,
}

impl Rate {
    pub const BOTH: [Self; 2] = [Self::In, Self::Out];

    /// Before the reading, as saved.
    fn mark(self) -> &'static str {
        match self {
            Self::In => "in:",
            Self::Out => "out:",
        }
    }
}

impl From<Metric> for Reading {
    fn from(metric: Metric) -> Self {
        Self::of(metric, None)
    }
}

impl Reading {
    /// `metric` of `device`, a pair of rates whole.
    pub fn of(metric: Metric, device: Option<String>) -> Self {
        Self {
            metric,
            device,
            rate: None,
        }
    }

    /// It with both rates of its pair.
    pub fn whole(&self) -> Self {
        Self {
            rate: None,
            ..self.clone()
        }
    }

    /// The two rates of a pair each by itself; any other reading as it is.
    pub fn halves(&self) -> Vec<Self> {
        if self.rate.is_some() || !self.metric.paired() {
            return vec![self.clone()];
        }
        Rate::BOTH
            .map(|rate| Self {
                rate: Some(rate),
                ..self.clone()
            })
            .into()
    }

    /// What tells its device apart: the kind, and which one where it names
    /// one. The motherboard's fans count as one device.
    pub fn device_key(&self) -> String {
        let kind = match self.metric {
            Metric::Cpu | Metric::CpuTemperature | Metric::CpuClock | Metric::CpuPower => "cpu",
            Metric::Memory | Metric::MemoryUsed | Metric::MemoryTemperature => "memory",
            Metric::Gpu
            | Metric::GpuTemperature
            | Metric::GpuHotspot
            | Metric::GpuMemoryTemperature
            | Metric::GpuMemory
            | Metric::GpuClock
            | Metric::GpuPower
            | Metric::GpuFan => "gpu",
            Metric::Npu => "npu",
            Metric::Disk | Metric::DiskActive | Metric::DiskTemperature => "disk",
            Metric::Network => "network",
            Metric::BoardFan => return "fan".into(),
            Metric::Battery | Metric::BatteryPower => "battery",
            Metric::Uptime => "uptime",
        };
        match &self.device {
            Some(device) => format!("{kind}@{device}"),
            None => kind.into(),
        }
    }

    /// A reading as saved; none for a metric this version does not know, or
    /// for one rate of a metric that has none. A device on a metric that
    /// reads none is left out.
    pub fn parse(text: &str) -> Option<Self> {
        let rate = Rate::BOTH
            .into_iter()
            .find(|rate| text.starts_with(rate.mark()));
        let text = rate.map_or(text, |rate| &text[rate.mark().len()..]);
        let (name, device) = match text.split_once('@') {
            Some((name, device)) => (name, Some(device)),
            None => (text, None),
        };
        let metric: Metric = serde_json::from_value(serde_json::Value::String(name.into())).ok()?;
        (rate.is_none() || metric.paired()).then(|| Self {
            metric,
            device: device
                .filter(|device| !device.is_empty() && metric.per_device())
                .map(str::to_owned),
            rate,
        })
    }

    pub fn text(&self) -> String {
        let mark = self.rate.map_or("", Rate::mark);
        match &self.device {
            Some(device) => format!("{mark}{}@{device}", self.metric.name()),
            None => format!("{mark}{}", self.metric.name()),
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
                && reading.rate.is_none()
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
    /// How the desktop monitor shows a group: a panel in any style but the
    /// last, a strip as `DeskStyle::STRIP` has it.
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
        /// Names and values alone, all in one low line: of the strip only
        /// (`DesktopMonitor::shown_style`).
        Plain = "plain",
    }
}

impl DeskStyle {
    /// The styles of a panel, in the order they are offered.
    pub const PANEL: [Self; 5] = [
        Self::Tiles,
        Self::Matrix,
        Self::List,
        Self::Curves,
        Self::Gauges,
    ];
    /// Those of a strip: the list stands for the styles it shows alike.
    pub const STRIP: [Self; 4] = [Self::Tiles, Self::Matrix, Self::List, Self::Plain];

    /// It shows a block a device (`desk_blocks`), in the strip too; in the
    /// other styles the strip looks one way.
    pub fn blocks(self) -> bool {
        matches!(self, Self::Tiles | Self::Matrix | Self::Plain)
    }
}

named! {
    /// How the strip sets out the two rates of a pair.
    DeskPairs {
        /// One over the other, what they start with, end with and count in
        /// each in a column.
        #[default]
        Stacked = "stacked",
        /// After one another.
        Beside = "beside",
    }
}

named! {
    /// What the desktop monitor's tiles show beside a device's values.
    DeskGraph {
        /// The recent values, the tile's top edge their upper limit.
        #[default]
        Curve = "curve",
        /// The same beside the values rather than behind them.
        Side = "side",
        /// A bar filled as far as the latest value goes towards that limit.
        Bar = "bar",
        /// A ring filled as far.
        Ring = "ring",
        None = "none",
    }
}

impl DeskGraph {
    /// In the order they are offered.
    pub const ALL: [Self; 5] = [Self::None, Self::Curve, Self::Side, Self::Bar, Self::Ring];

    /// It draws recent values.
    pub fn curves(self) -> bool {
        matches!(self, Self::Curve | Self::Side)
    }
}

named! {
    /// How the desktop monitor's tiles set a group's readings out.
    DeskArrange {
        /// The first large where they are of one device, else side by side.
        #[default]
        Auto = "auto",
        /// The first large, the others small.
        Lead = "lead",
        /// Alike in columns, each under its name.
        Side = "side",
        /// Alike, a line each.
        Lines = "lines",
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
    /// How the panel's tiles, list and curves set one group apart from the
    /// next.
    DeskGrouping {
        #[default]
        Cards = "cards",
        /// Nothing but the space between them.
        Plain = "plain",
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
    /// Its readings as grouped by hand; empty while each device's are a
    /// group. They then say what it shows (`readings`), and `metrics` names
    /// the same.
    #[serde(deserialize_with = "lenient_monitor")]
    pub groups: Vec<MonitorGroup>,
    pub layout: DeskLayout,
    pub style: DeskStyle,
    pub grouping: DeskGrouping,
    /// The same for the tiles, which had cards alone before.
    pub plate: DeskGrouping,
    /// How far the corners of its cards are rounded, pixels at 100 % scale.
    #[serde(deserialize_with = "lenient_corner")]
    pub corner: u8,
    /// Which side the tiles keep their values to, and the groups that keep
    /// to another.
    #[serde(deserialize_with = "lenient_monitor")]
    pub align: Align,
    #[serde(deserialize_with = "look::lenient_own")]
    pub aligns: BTreeMap<String, Align>,
    /// It stays above other windows.
    pub topmost: bool,
    /// It cannot be dragged.
    pub locked: bool,
    /// Clicks pass through it to the windows below.
    pub click_through: bool,
    /// The pointer resting on a group of readings opens the card of its
    /// device beside the window.
    pub card: bool,
    /// How its normal values are colored: `monochrome`, `colored` (every
    /// reading takes its device's color), `level` or `custom`.
    #[serde(deserialize_with = "lenient_monitor")]
    pub value_color_mode: DeskColorMode,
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
    /// How a strip sets out pairs of rates; the plain one always has them
    /// over one another.
    pub pairs: DeskPairs,
    /// How dense the tiles and the matrix are, and the gaps set by hand
    /// over that.
    #[serde(deserialize_with = "lenient_monitor")]
    pub density: Density,
    #[serde(deserialize_with = "lenient_monitor")]
    pub gaps: Gaps,
    /// What the tiles show beside their values, and the devices that show
    /// another, by group (`desk_blocks::Block::key`).
    pub graph: DeskGraph,
    #[serde(deserialize_with = "lenient_monitor")]
    pub graphs: BTreeMap<String, DeskGraph>,
    /// Readings drawn another way than the rest of their tile, where it
    /// shows its values alike; as `TaskbarMonitor::graphs`.
    #[serde(deserialize_with = "look::lenient_own")]
    pub drawn: BTreeMap<String, DeskGraph>,
    /// How the tiles set their readings out, and the groups set out another
    /// way.
    pub arrange: DeskArrange,
    #[serde(deserialize_with = "lenient_monitor")]
    pub arranges: BTreeMap<String, DeskArrange>,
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
    /// Readings' own colours, and those without their units, as the
    /// taskbar monitor's.
    #[serde(deserialize_with = "look::lenient_own")]
    pub tones: BTreeMap<String, String>,
    #[serde(deserialize_with = "lenient_monitor")]
    pub unitless: BTreeSet<String>,
    /// Readings put beside their tile's name (true) or kept from there; the
    /// first temperature stands there of itself.
    #[serde(deserialize_with = "look::lenient_own")]
    pub raised: BTreeMap<String, bool>,
    /// The family its text is set in, and how its values are written, as the
    /// taskbar monitor's.
    #[serde(deserialize_with = "lenient_monitor")]
    pub font: String,
    #[serde(deserialize_with = "lenient_monitor")]
    pub format: ValueFormat,
    /// Looks of one's own.
    #[serde(deserialize_with = "look::lenient_looks")]
    pub looks: Vec<SavedLook<DesktopLook>>,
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
            groups: Vec::new(),
            layout: DeskLayout::default(),
            style: DeskStyle::default(),
            grouping: DeskGrouping::default(),
            plate: DeskGrouping::default(),
            corner: DEFAULT_CORNER,
            align: Align::default(),
            aligns: BTreeMap::new(),
            topmost: true,
            locked: false,
            click_through: false,
            card: true,
            value_color_mode: DeskColorMode::Monochrome,
            value_color: DEFAULT_VALUE_COLOR.to_owned(),
            opacity: 100,
            background: 100,
            zoom: 100,
            tiles_width: DEFAULT_TILES_WIDTH,
            columns: DeskColumns::default(),
            pairs: DeskPairs::default(),
            density: Density::default(),
            gaps: Gaps::default(),
            graph: DeskGraph::default(),
            graphs: BTreeMap::new(),
            drawn: BTreeMap::new(),
            arrange: DeskArrange::default(),
            arranges: BTreeMap::new(),
            wide: BTreeSet::new(),
            titles: BTreeMap::new(),
            names: BTreeMap::new(),
            swapped: BTreeSet::new(),
            tones: BTreeMap::new(),
            unitless: BTreeSet::new(),
            raised: BTreeMap::new(),
            font: String::new(),
            format: ValueFormat::default(),
            looks: Vec::new(),
            position: None,
        }
    }
}

impl DesktopMonitor {
    /// Whether it is on the desktop: turned on, and with something to show.
    pub fn shown(&self) -> bool {
        self.enabled && !self.metrics.is_empty()
    }

    /// What it shows, in turn, a pair of rates whole or in its halves.
    pub fn readings(&self) -> Vec<Reading> {
        shown_readings(&self.metrics, &self.groups)
    }

    /// Groups its readings as `groups` has them, which then say what it
    /// shows; with none, each device's are a group again.
    pub fn set_groups(&mut self, groups: Vec<MonitorGroup>) {
        self.groups = group(&mut self.metrics, groups);
    }

    /// Shows `metrics` in place of what it showed: groups made by hand stay
    /// for what is still shown.
    pub fn set_metrics(&mut self, metrics: Vec<Reading>) {
        self.metrics = metrics;
        let groups = regrouped(&self.groups, &self.metrics);
        self.set_groups(groups);
    }

    /// The style it is drawn in: a panel shows the strip's own as a list.
    pub fn shown_style(&self) -> DeskStyle {
        match (self.layout, self.style) {
            (DeskLayout::Panel, DeskStyle::Plain) => DeskStyle::List,
            (_, style) => style,
        }
    }

    /// Whether it sets the two rates of a pair over one another.
    pub fn stacks(&self) -> bool {
        self.layout == DeskLayout::Strip
            && (self.pairs == DeskPairs::Stacked || self.style == DeskStyle::Plain)
    }

    /// Whether dragging its left or right edge changes its width: the
    /// tiles take any, the matrix the one of its forms (`DeskColumns`).
    pub fn stretches(&self) -> bool {
        !self.locked && self.layout == DeskLayout::Panel && self.shown_style().blocks()
    }

    /// What the tile of `group` shows beside its values.
    pub fn graph_of(&self, group: &str) -> DeskGraph {
        self.graphs.get(group).copied().unwrap_or(self.graph)
    }

    /// How the tile of `group` sets its readings out.
    pub fn arrange_of(&self, group: &str) -> DeskArrange {
        self.arranges.get(group).copied().unwrap_or(self.arrange)
    }

    /// Sizes and names out of range (a hand edit) as the nearest on offer.
    pub fn sanitize(&mut self) {
        self.background = self.background.min(100);
        self.zoom = self.zoom.clamp(*DESK_ZOOM.start(), *DESK_ZOOM.end());
        self.corner = self.corner.min(MAX_CORNER);
        self.format = self.format.sanitized();
        self.font = font_family(&self.font).unwrap_or_default();
        self.tiles_width = self
            .tiles_width
            .clamp(*TILES_WIDTH.start(), *TILES_WIDTH.end());
        // One that says what every device shows anyway says nothing.
        let (graph, arrange, align) = (self.graph, self.arrange, self.align);
        self.graphs.retain(|_, own| *own != graph);
        self.arranges.retain(|_, own| *own != arrange);
        self.aligns.retain(|_, own| *own != align);
        self.drawn = by_reading(std::mem::take(&mut self.drawn));
        self.raised = by_reading(std::mem::take(&mut self.raised));
        self.tones = reading_tones(std::mem::take(&mut self.tones));
        self.unitless = known_readings(&self.unitless);
        self.looks = distinct_looks(std::mem::take(&mut self.looks));
        self.titles = own_names(&self.titles, |group| Some(group.to_owned()));
        self.names = own_names(&self.names, desk_name_key);
        self.swapped = taskbar_swapped(&self.swapped);
        let metrics = std::mem::take(&mut self.metrics);
        self.set_metrics(metrics);
        // What was set for a group made by hand goes with it, or the next
        // one made would take it over; a device's stays for its return.
        let there =
            |id: &String| numbered(id).is_none() || self.groups.iter().any(|group| group.id == *id);
        self.graphs.retain(|id, _| there(id));
        self.arranges.retain(|id, _| there(id));
        self.aligns.retain(|id, _| there(id));
        self.wide.retain(there);
        self.titles.retain(|id, _| there(id));
    }
}

/// `groups` tidied, with `metrics` naming what they show.
fn group(metrics: &mut Vec<Reading>, groups: Vec<MonitorGroup>) -> Vec<MonitorGroup> {
    let groups = tidy(groups);
    if !groups.is_empty() {
        *metrics = whole_readings(shown_readings(&[], &groups));
    }
    groups
}

/// Own names as kept: each under the key `key` makes of its own, cut as
/// `taskbar_name` cuts it; one without a key goes.
fn own_names(
    names: &BTreeMap<String, String>,
    key: impl Fn(&str) -> Option<String>,
) -> BTreeMap<String, String> {
    names
        .iter()
        .filter_map(|(of, name)| Some((key(of)?, taskbar_name(name))))
        .collect()
}

/// Before a pair's reading, the key of its second rate's own name.
const SECOND: char = '+';

/// What `DesktopMonitor::names` holds the own name of `reading`'s value
/// `at` under: the reading as saved, after a `+` for a pair's second rate,
/// whether it stands with the first or by itself.
pub fn desk_name_of(reading: &Reading, at: usize) -> String {
    let whole = reading.whole().text();
    if at == 0 && reading.rate != Some(Rate::Out) {
        whole
    } else {
        format!("{SECOND}{whole}")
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

/// How far corners are rounded as saved; one that does not read is the
/// default.
fn lenient_corner<'de, D: serde::Deserializer<'de>>(d: D) -> Result<u8, D::Error> {
    let value = serde_json::Value::deserialize(d)?;
    Ok(serde_json::from_value(value).unwrap_or(DEFAULT_CORNER))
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
    /// Rates to three figures (1.25, 12.5, 125), as wide whatever they are;
    /// percents and degrees as `Auto`.
    Even,
}

impl From<String> for Decimals {
    fn from(name: String) -> Self {
        match name.as_str() {
            "0" => Decimals::None,
            "1" => Decimals::One,
            "even" => Decimals::Even,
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
            Decimals::Even => "even",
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

/// How the taskbar colors its labels or normal values.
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

/// How the desktop monitor colors its normal values. A name this version
/// does not know leaves the text's own color.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(from = "String", into = "String")]
pub enum DeskColorMode {
    #[default]
    Monochrome,
    /// Every reading takes the color of its own device.
    Device,
    /// A calm success color while a value is past no limit, so a column
    /// reads by state.
    Level,
    /// The color in `DesktopMonitor::value_color`.
    Custom,
}

impl From<String> for DeskColorMode {
    fn from(name: String) -> Self {
        match name.as_str() {
            // `colored` is what a saved setting calls this, and `device`
            // what the editor does.
            "device" | "colored" => DeskColorMode::Device,
            "level" => DeskColorMode::Level,
            "custom" => DeskColorMode::Custom,
            _ => DeskColorMode::Monochrome,
        }
    }
}

impl From<DeskColorMode> for String {
    fn from(mode: DeskColorMode) -> Self {
        match mode {
            DeskColorMode::Monochrome => "monochrome",
            // Kept as `colored` so a saved setting reads the same as before.
            DeskColorMode::Device => "colored",
            DeskColorMode::Level => "level",
            DeskColorMode::Custom => "custom",
        }
        .into()
    }
}

/// Default custom color for labels (pure black) and values (status green).
pub const DEFAULT_LABEL_COLOR: &str = "#000000";
pub const DEFAULT_VALUE_COLOR: &str = "#1F9D55";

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
    /// Its readings as grouped by hand, as the desktop monitor's `groups`.
    #[serde(deserialize_with = "lenient_monitor")]
    pub groups: Vec<MonitorGroup>,
    /// Where it was chosen to sit; none until a place is chosen, which
    /// leaves it to the taskbar it sits on (`TaskbarPlace::usual`).
    #[serde(deserialize_with = "lenient_place")]
    pub place: Option<TaskbarPlace>,
    /// How far it keeps from where it sits, on each side; offsets that do
    /// not read (a hand edit) are none.
    #[serde(deserialize_with = "lenient_monitor")]
    pub offsets: TaskbarOffsets,
    pub style: TaskbarStyle,
    /// What it draws of its values and puts behind them, in place of what
    /// its style does.
    #[serde(deserialize_with = "lenient_monitor")]
    pub graph: Option<BarGraph>,
    #[serde(deserialize_with = "lenient_monitor")]
    pub plate: Option<BarPlate>,
    /// Readings drawn another way, by reading as saved in `metrics`; a rate
    /// by itself is drawn as its pair is unless it is here too.
    #[serde(deserialize_with = "look::lenient_own")]
    pub graphs: BTreeMap<String, BarGraph>,
    /// Groups with something else behind them, or that keep to another side
    /// than `align` says, by group (`monitor_groups::bar_groups`).
    #[serde(deserialize_with = "look::lenient_own")]
    pub plates: BTreeMap<String, BarPlate>,
    #[serde(deserialize_with = "look::lenient_own")]
    pub aligns: BTreeMap<String, Align>,
    /// Readings' own colours, `#RRGGBB`: of what is drawn of them and of
    /// their names. By reading, as `graphs`.
    #[serde(deserialize_with = "look::lenient_own")]
    pub tones: BTreeMap<String, String>,
    /// Readings whose values show without their units, by reading.
    #[serde(deserialize_with = "lenient_monitor")]
    pub unitless: BTreeSet<String>,
    /// Looks of one's own.
    #[serde(deserialize_with = "look::lenient_looks")]
    pub looks: Vec<SavedLook<TaskbarLook>>,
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
    /// Tighter spacing, independent of type size and value format.
    #[serde(deserialize_with = "lenient_monitor")]
    pub compact_layout: bool,
    /// Wider spacing, where it is not compact (`TaskbarMonitor::density`).
    #[serde(deserialize_with = "lenient_monitor")]
    pub loose_layout: bool,
    /// The gaps set by hand over those of its density.
    #[serde(deserialize_with = "lenient_monitor")]
    pub gaps: Gaps,
    /// Which side a column's text keeps to.
    #[serde(deserialize_with = "lenient_monitor")]
    pub align: Align,
    /// What stands between two devices.
    #[serde(deserialize_with = "lenient_monitor")]
    pub separator: Separator,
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
    /// taskbar's own background always shows through.
    pub opacity: u8,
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
    /// parameter's, which follow the language, and an empty one hides them.
    /// A name stays while its reading is not shown, for when it shows
    /// again. A map that does not read (a hand edit) is empty, keeping the
    /// other settings.
    #[serde(deserialize_with = "lenient_monitor")]
    pub names: BTreeMap<String, String>,
    /// Pairs of rates shown the other way up on the taskbar, sent above
    /// received, written above read; by reading as saved in `metrics`. A
    /// reading stays here while it is not shown, as a name does. A set that
    /// does not read (a hand edit) is empty, keeping the other settings.
    #[serde(deserialize_with = "lenient_monitor")]
    pub swapped: BTreeSet<String>,
}

impl TaskbarMonitor {
    /// What it shows, as `DesktopMonitor::readings`.
    pub fn readings(&self) -> Vec<Reading> {
        shown_readings(&self.metrics, &self.groups)
    }

    /// As `DesktopMonitor::set_groups`.
    pub fn set_groups(&mut self, groups: Vec<MonitorGroup>) {
        self.groups = group(&mut self.metrics, groups);
    }

    /// As `DesktopMonitor::set_metrics`.
    pub fn set_metrics(&mut self, metrics: Vec<Reading>) {
        self.metrics = metrics;
        let groups = regrouped(&self.groups, &self.metrics);
        self.set_groups(groups);
    }

    /// How dense it is: compact as versions before the loose spacing save
    /// it, which reads the same in either.
    pub fn density(&self) -> Density {
        if self.compact_layout {
            Density::Compact
        } else if self.loose_layout {
            Density::Loose
        } else {
            Density::Standard
        }
    }

    pub fn set_density(&mut self, density: Density) {
        self.compact_layout = density == Density::Compact;
        self.loose_layout = density == Density::Loose;
    }

    /// What was set of single readings and groups, and the looks saved, as
    /// kept (a hand edit).
    pub fn sanitize(&mut self) {
        self.graphs = by_reading(std::mem::take(&mut self.graphs));
        self.tones = reading_tones(std::mem::take(&mut self.tones));
        self.unitless = known_readings(&self.unitless);
        self.looks = distinct_looks(std::mem::take(&mut self.looks));
        // One that says what the style or every reading or group has anyway
        // says nothing.
        self.graph = self.graph.filter(|own| *own != self.style.graph());
        self.plate = self.plate.filter(|own| *own != self.style.plate());
        let (graph, plate, align) = (self.graph(), self.plate(), self.align);
        // A rate that differs from its pair is not one of these.
        let pairs = self.graphs.clone();
        self.graphs.retain(|key, own| {
            let pair = Reading::parse(key).map(|reading| reading.whole().text());
            let of = pair.filter(|pair| pair != key);
            *own != of
                .and_then(|pair| pairs.get(&pair))
                .copied()
                .unwrap_or(graph)
        });
        let groups = &self.groups;
        let there =
            |id: &String| numbered(id).is_none() || groups.iter().any(|group| group.id == *id);
        self.plates.retain(|id, own| *own != plate && there(id));
        self.aligns.retain(|id, own| *own != align && there(id));
    }
}

/// Readings marked as kept: each as saved (`Reading::text`); one this
/// version does not know goes.
fn known_readings(marked: &BTreeSet<String>) -> BTreeSet<String> {
    let known = marked.iter().filter_map(|key| Reading::parse(key));
    known.map(|reading| reading.text()).collect()
}

/// The most characters a reading's own name on the taskbar takes.
pub const MAX_TASKBAR_NAME: usize = 12;

/// A reading's own name on the taskbar as typed: control characters as
/// spaces, without spaces around it, cut to `MAX_TASKBAR_NAME` characters.
/// Empty when nothing is left: the reading then shows no name, where one
/// without a name of its own shows its usual one.
pub fn taskbar_name(typed: &str) -> String {
    let plain = typed
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect::<String>();
    let name = plain
        .trim()
        .chars()
        .take(MAX_TASKBAR_NAME)
        .collect::<String>();
    name.trim_end().to_owned()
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
/// this version knows goes.
pub fn taskbar_names(names: &BTreeMap<String, String>) -> BTreeMap<String, String> {
    names
        .iter()
        .filter_map(|(key, name)| Some((Reading::parse(key)?.text(), taskbar_name(name))))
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
        .map(|reading| reading.whole().text())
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
            groups: Vec::new(),
            place: None,
            offsets: TaskbarOffsets::default(),
            style: TaskbarStyle::default(),
            graph: None,
            plate: None,
            graphs: BTreeMap::new(),
            plates: BTreeMap::new(),
            aligns: BTreeMap::new(),
            tones: BTreeMap::new(),
            unitless: BTreeSet::new(),
            looks: Vec::new(),
            size: TaskbarSize::default(),
            font: String::new(),
            font_weight: 0,
            rows: 2,
            compact_layout: false,
            loose_layout: false,
            gaps: Gaps::default(),
            align: Align::default(),
            separator: Separator::default(),
            label_color_mode: ColorMode::Colored,
            label_color: DEFAULT_LABEL_COLOR.to_owned(),
            value_color_mode: ColorMode::Monochrome,
            value_color: DEFAULT_VALUE_COLOR.to_owned(),
            opacity: 100,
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

#[cfg(test)]
mod tests {
    use super::{
        ColorMode, Decimals, DeskColorMode, DeskGraph, DeskLayout, DeskPairs, DeskStyle,
        DesktopMonitor, Limit, Metric, TaskbarMonitor, TaskbarStyle, Thresholds, ValueFormat,
        font_family, taskbar_name, taskbar_names, taskbar_swapped,
    };
    use std::collections::{BTreeMap, BTreeSet};

    #[test]
    fn a_color_mode_round_trips_and_a_name_from_another_version_is_monochrome() {
        for mode in [ColorMode::Monochrome, ColorMode::Colored, ColorMode::Custom] {
            let stored: String = mode.into();
            assert_eq!(ColorMode::from(stored), mode);
        }
        // The name the taskbar used before it had a separate label mode.
        assert_eq!(ColorMode::from("device".to_owned()), ColorMode::Colored);
        assert_eq!(ColorMode::from("colored".to_owned()), ColorMode::Colored);
        assert_eq!(ColorMode::from("contoso".to_owned()), ColorMode::Monochrome);
    }

    #[test]
    fn the_desk_color_mode_round_trips_and_reads_the_older_names() {
        for mode in [
            DeskColorMode::Monochrome,
            DeskColorMode::Device,
            DeskColorMode::Level,
            DeskColorMode::Custom,
        ] {
            let stored: String = mode.into();
            assert_eq!(DeskColorMode::from(stored), mode);
        }
        // The desktop kept the taskbar's names until it had its own.
        assert_eq!(
            DeskColorMode::from("device".to_owned()),
            DeskColorMode::Device
        );
        assert_eq!(
            DeskColorMode::from("colored".to_owned()),
            DeskColorMode::Device
        );
        assert_eq!(
            DeskColorMode::from("level".to_owned()),
            DeskColorMode::Level
        );
        assert_eq!(
            DeskColorMode::from("custom".to_owned()),
            DeskColorMode::Custom
        );
        assert_eq!(
            DeskColorMode::from("contoso".to_owned()),
            DeskColorMode::Monochrome
        );
        // The name a saved device choice goes back out as.
        assert_eq!(String::from(DeskColorMode::Device), "colored");
    }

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
        // An empty title hides the device's.
        assert_eq!(
            edited.titles,
            [("cpu", "处理器"), ("memory", "")]
                .map(|(key, name)| (key.to_owned(), name.to_owned()))
                .into()
        );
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
    fn a_style_of_the_strip_alone_is_a_list_as_a_panel_and_comes_back() {
        let mut monitor: DesktopMonitor =
            serde_json::from_value(serde_json::json!({ "style": "plain", "layout": "strip" }))
                .unwrap();
        assert_eq!(monitor.shown_style(), DeskStyle::Plain);
        monitor.layout = DeskLayout::Panel;
        assert_eq!(monitor.shown_style(), DeskStyle::List);
        assert!(!monitor.stretches());
        monitor.layout = DeskLayout::Strip;
        assert_eq!(monitor.shown_style(), DeskStyle::Plain);
        for style in DeskStyle::PANEL {
            let panel = DesktopMonitor {
                style,
                ..DesktopMonitor::default()
            };
            assert_eq!(panel.shown_style(), style);
        }
    }

    #[test]
    fn a_strip_has_pairs_over_one_another_unless_set_beside() {
        // One saved before there was a choice says nothing of it.
        let mut monitor: DesktopMonitor =
            serde_json::from_value(serde_json::json!({ "style": "matrix", "layout": "strip" }))
                .unwrap();
        assert!(monitor.stacks());
        monitor.pairs = DeskPairs::Beside;
        assert!(!monitor.stacks());
        // The plain one has one line and no room beside.
        monitor.style = DeskStyle::Plain;
        assert!(monitor.stacks());
        monitor.layout = DeskLayout::Panel;
        monitor.pairs = DeskPairs::Stacked;
        assert!(!monitor.stacks());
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
        assert_eq!(taskbar_name("  CPU 温度 "), "CPU 温度");
        assert_eq!(taskbar_name("a\tb\n"), "a b");
        assert_eq!(taskbar_name(" \u{7} "), "");
        // Cut to twelve characters, not bytes, without a space at the end.
        assert_eq!(
            taskbar_name("显卡温度显卡温度显卡温度显卡"),
            "显卡温度显卡温度显卡温度"
        );
        assert_eq!(taskbar_name("Graphics     d"), "Graphics");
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
                // An empty one hides the name.
                ("memory".to_owned(), String::new()),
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
}
