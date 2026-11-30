//! User settings that the native side needs before the UI loads (language,
//! theme, hotkey, close behavior, autostart, process rules, history recording,
//! updates and what a new version shows first, onboarding), persisted as JSON
//! in the app config dir.
//!
//! A save writes only what differs from the defaults (`saved`): a setting
//! never changed follows the default of whichever version reads it, so a
//! changed default needs no migration. Files earlier versions wrote in full
//! shrink to that with their next save, and every version saves on its first
//! start (`seen_version`).

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use argus_core::history::{HistoryDetail, HistoryLimit, HistoryOptions, RecordGroups, Recording};
use argus_core::i18n::Locale;
use argus_core::rules::ProcessRule;
use serde::{Deserialize, Serialize};

pub const DEFAULT_HOTKEY: &str = "Ctrl+Alt+Escape";
/// The cadences on offer while minimized or in the tray, ms (Settings and the
/// onboarding offer the same list).
pub const BACKGROUND_INTERVALS: [u64; 6] = [500, 1000, 2000, 5000, 10_000, 30_000];
pub const DEFAULT_BACKGROUND_INTERVAL: u64 = 5000;

/// The UI language: a locale, or the Windows display language. Stored as the
/// tag; one this version does not know (from a newer Argus) reads as `System`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(from = "String", into = "String")]
pub enum Language {
    #[default]
    System,
    Locale(Locale),
}

impl Language {
    pub fn resolve(self) -> Locale {
        match self {
            Language::System => Locale::system(),
            Language::Locale(locale) => locale,
        }
    }
}

impl From<String> for Language {
    fn from(tag: String) -> Self {
        Locale::from_tag(&tag).map_or(Language::System, Language::Locale)
    }
}

impl From<Language> for String {
    fn from(language: Language) -> Self {
        match language {
            Language::System => "system".into(),
            Language::Locale(locale) => locale.tag().into(),
        }
    }
}

/// The color theme: light, dark, or the Windows app mode. Stored as its name;
/// one this version does not know reads as `System`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(from = "String", into = "String")]
pub enum Theme {
    #[default]
    System,
    Light,
    Dark,
}

impl From<String> for Theme {
    fn from(name: String) -> Self {
        match name.as_str() {
            "light" => Theme::Light,
            "dark" => Theme::Dark,
            _ => Theme::System,
        }
    }
}

impl From<Theme> for String {
    fn from(theme: Theme) -> Self {
        match theme {
            Theme::System => "system",
            Theme::Light => "light",
            Theme::Dark => "dark",
        }
        .into()
    }
}

/// What the tray icon shows: the app's icon, or the CPU load live as the
/// recent samples (`Load`), as the share of a hundred dots, as a figure, or
/// as a runner whose pace follows the load. Stored as its name; one this
/// version does not know reads as the default.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(from = "String", into = "String")]
pub enum TrayIcon {
    #[default]
    Logo,
    Load,
    Share,
    Number,
    Runner,
}

impl From<String> for TrayIcon {
    fn from(name: String) -> Self {
        match name.as_str() {
            "logo" => TrayIcon::Logo,
            "load" => TrayIcon::Load,
            "share" => TrayIcon::Share,
            "number" => TrayIcon::Number,
            "runner" => TrayIcon::Runner,
            _ => Self::default(),
        }
    }
}

impl From<TrayIcon> for String {
    fn from(icon: TrayIcon) -> Self {
        match icon {
            TrayIcon::Logo => "logo",
            TrayIcon::Load => "load",
            TrayIcon::Share => "share",
            TrayIcon::Number => "number",
            TrayIcon::Runner => "runner",
        }
        .into()
    }
}

/// What a right click on the tray icon opens. Stored as its name; one this
/// version does not know reads as the default.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(from = "String", into = "String")]
pub enum TrayMenu {
    /// The quick panel: readings, the busiest processes and common actions.
    #[default]
    Panel,
    /// The system menu with the common actions only.
    Menu,
}

impl From<String> for TrayMenu {
    fn from(name: String) -> Self {
        match name.as_str() {
            "menu" => TrayMenu::Menu,
            _ => TrayMenu::Panel,
        }
    }
}

impl From<TrayMenu> for String {
    fn from(menu: TrayMenu) -> Self {
        match menu {
            TrayMenu::Panel => "panel",
            TrayMenu::Menu => "menu",
        }
        .into()
    }
}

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
    Gpu,
    GpuTemperature,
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
    /// The battery's charge.
    Battery,
    /// Time since Windows started.
    Uptime,
}

impl Metric {
    /// Every metric, in the order the components page offers them and the
    /// monitors show them: by device.
    pub const ALL: [Metric; 18] = [
        Metric::Cpu,
        Metric::CpuTemperature,
        Metric::CpuClock,
        Metric::CpuPower,
        Metric::Memory,
        Metric::MemoryUsed,
        Metric::Gpu,
        Metric::GpuTemperature,
        Metric::GpuMemory,
        Metric::GpuClock,
        Metric::GpuPower,
        Metric::GpuFan,
        Metric::Disk,
        Metric::DiskActive,
        Metric::DiskTemperature,
        Metric::Network,
        Metric::Battery,
        Metric::Uptime,
    ];
}

impl Metric {
    /// The metric reads one device of several when given one: a GPU, a
    /// disk or a network adapter.
    pub fn per_device(self) -> bool {
        matches!(
            self,
            Metric::Gpu
                | Metric::GpuTemperature
                | Metric::GpuMemory
                | Metric::GpuClock
                | Metric::GpuPower
                | Metric::GpuFan
                | Metric::Disk
                | Metric::DiskActive
                | Metric::DiskTemperature
                | Metric::Network
        )
    }

    /// Its saved name, `cpuTemperature` say.
    pub fn name(self) -> String {
        match serde_json::to_value(self) {
            Ok(serde_json::Value::String(name)) => name,
            _ => String::new(),
        }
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
fn lenient_metrics<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<Reading>, D::Error> {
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
fn lenient_order<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<Metric>, D::Error> {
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
    }
}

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
    /// Percent; one of `MONITOR_OPACITIES`.
    pub opacity: u8,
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
            opacity: 100,
            position: None,
        }
    }
}

/// Where on the taskbar the taskbar monitor sits. Stored as its name; one
/// this version does not know reads as the default.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(from = "String", into = "String")]
pub enum TaskbarPlace {
    /// Beside the notification area.
    #[default]
    Tray,
    /// At the start of the taskbar; only on Windows 11 with the taskbar's
    /// buttons centred, beside the tray otherwise.
    Start,
}

impl From<String> for TaskbarPlace {
    fn from(name: String) -> Self {
        match name.as_str() {
            "start" => TaskbarPlace::Start,
            _ => TaskbarPlace::Tray,
        }
    }
}

impl From<TaskbarPlace> for String {
    fn from(place: TaskbarPlace) -> Self {
        match place {
            TaskbarPlace::Tray => "tray",
            TaskbarPlace::Start => "start",
        }
        .into()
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
    pub place: TaskbarPlace,
    pub style: TaskbarStyle,
    /// The text's size, for every style.
    pub size: TaskbarSize,
    /// One row of labels or two on a horizontal taskbar; the other styles
    /// need two rows and ignore it.
    pub rows: u8,
    /// Values in their device's colour rather than the taskbar's own, in the
    /// labels style (`false` by default, matching the taskbar text as the
    /// other styles do).
    pub colored: bool,
    /// How opaque the monitor is, percent; one of `MONITOR_OPACITIES`. The
    /// taskbar's own background always shows through.
    pub opacity: u8,
    /// The display whose taskbar it sits on, by what keeps that display
    /// apart across restarts (its monitor's device path); empty for the
    /// primary display, whichever that is. While that display is away or
    /// shows no taskbar, it sits on the primary display's.
    pub display: String,
}

impl Default for TaskbarMonitor {
    fn default() -> Self {
        Self {
            enabled: false,
            metrics: [Metric::Cpu, Metric::Memory, Metric::Network]
                .map(Reading::from)
                .to_vec(),
            order: Vec::new(),
            place: TaskbarPlace::default(),
            style: TaskbarStyle::default(),
            size: TaskbarSize::default(),
            rows: 2,
            colored: false,
            opacity: 100,
            display: String::new(),
        }
    }
}

/// A monitor's settings as saved, or its defaults when they do not read
/// (a hand edit), keeping the other settings.
fn lenient_monitor<'de, D, T>(d: D) -> Result<T, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::de::DeserializeOwned + Default,
{
    Ok(serde_json::from_value(serde_json::Value::deserialize(d)?).unwrap_or_default())
}

/// Which releases count as updates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum UpdateChannel {
    #[default]
    Stable,
    /// Prereleases as well as stable releases.
    Beta,
}

/// How update requests reach GitHub.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum UpdateRoute {
    /// GitHub first, then the proxies.
    #[default]
    Auto,
    Direct,
    /// Only the chosen proxy.
    Proxy,
}

/// Hardware identifiers and display name of a selectable graphics adapter.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SelectedAdapter {
    pub vendor_id: u32,
    pub device_id: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sub_sys_id: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pci: Option<(u32, u32, u32)>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
}

impl SelectedAdapter {
    /// Finds the matching adapter among `candidates`: exact PCI address and
    /// device IDs first, then unique device IDs when moved to another slot.
    pub fn select(&self, candidates: &[Self]) -> Option<usize> {
        if let Some(pci) = self.pci {
            if let Some(sub_sys_id) = self.sub_sys_id
                && let Some(index) = candidates.iter().position(|c| {
                    c.vendor_id == self.vendor_id
                        && c.device_id == self.device_id
                        && c.sub_sys_id == Some(sub_sys_id)
                        && c.pci == Some(pci)
                })
            {
                return Some(index);
            }
            if let Some(index) = candidates.iter().position(|c| {
                c.vendor_id == self.vendor_id && c.device_id == self.device_id && c.pci == Some(pci)
            }) {
                return Some(index);
            }
        }
        if let Some(sub_sys_id) = self.sub_sys_id {
            let mut matches = candidates.iter().enumerate().filter(|(_, c)| {
                c.vendor_id == self.vendor_id
                    && c.device_id == self.device_id
                    && c.sub_sys_id == Some(sub_sys_id)
            });
            if let Some((index, _)) = matches.next()
                && matches.next().is_none()
            {
                return Some(index);
            }
        }
        let mut matches = candidates
            .iter()
            .enumerate()
            .filter(|(_, c)| c.vendor_id == self.vendor_id && c.device_id == self.device_id);
        let (index, _) = matches.next()?;
        matches.next().is_none().then_some(index)
    }
}

/// 1-based ordinal for each adapter whose `name` appears more than once among
/// `adapters`, or `None` when its `name` is unique.
pub fn adapter_ordinals(adapters: &[SelectedAdapter]) -> Vec<Option<usize>> {
    let mut totals = std::collections::HashMap::<&str, usize>::new();
    for adapter in adapters {
        *totals.entry(adapter.name.as_str()).or_insert(0) += 1;
    }
    let mut seen = std::collections::HashMap::<&str, usize>::new();
    adapters
        .iter()
        .map(|adapter| {
            if totals.get(adapter.name.as_str()).copied().unwrap_or(0) > 1 {
                let next = seen.entry(adapter.name.as_str()).or_insert(0);
                *next += 1;
                Some(*next)
            } else {
                None
            }
        })
        .collect()
}

/// Which graphics adapter draws the interface while hardware acceleration is on.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum GraphicsAdapter {
    /// Follow the system's adapter order (including Windows Graphics Settings).
    #[default]
    Auto,
    /// A specific hardware adapter.
    Adapter(SelectedAdapter),
}

impl Serialize for GraphicsAdapter {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            GraphicsAdapter::Auto => serializer.serialize_str("auto"),
            GraphicsAdapter::Adapter(adapter) => adapter.serialize(serializer),
        }
    }
}

impl<'de> Deserialize<'de> for GraphicsAdapter {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        match serde_json::Value::deserialize(d)? {
            serde_json::Value::String(text) if text == "auto" => Ok(GraphicsAdapter::Auto),
            value @ serde_json::Value::Object(_) => {
                let adapter: SelectedAdapter =
                    serde_json::from_value(value).map_err(serde::de::Error::custom)?;
                if adapter.vendor_id == 0 && adapter.device_id == 0 {
                    return Err(serde::de::Error::custom("missing adapter device IDs"));
                }
                Ok(GraphicsAdapter::Adapter(adapter))
            }
            _ => Err(serde::de::Error::custom("unknown graphics adapter")),
        }
    }
}

/// Groups of settings in it (the monitors, what history records) are saved
/// without their defaults too: their structs read a missing field as its
/// default (`#[serde(default)]`).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    pub language: Language,
    pub theme: Theme,
    /// The onboarding version last completed or skipped; 0 before the first.
    /// The UI owns the numbering (`onboardingVersion` in resources/desktop.json).
    pub onboarding: u32,
    /// The version whose first start has been dealt with: its changes shown
    /// or announced, or nothing to show (a fresh install). Empty until a
    /// version that records it has run.
    pub seen_version: String,
    /// Closing the window keeps Argus running in the tray.
    pub close_to_tray: bool,
    /// What the tray icon shows.
    pub tray_icon: TrayIcon,
    /// Hovering the tray icon shows a card of live readings; off, the
    /// system tooltip shows them.
    pub tray_card: bool,
    /// What a right click on the tray icon opens.
    pub tray_menu: TrayMenu,
    /// How often to sample while the window is minimized, ms; one of
    /// `BACKGROUND_INTERVALS`.
    pub minimized_interval: u64,
    /// How often to sample while Argus is in the tray, ms.
    pub tray_interval: u64,
    #[serde(deserialize_with = "lenient_monitor")]
    pub desktop_monitor: DesktopMonitor,
    #[serde(deserialize_with = "lenient_monitor")]
    pub taskbar_monitor: TaskbarMonitor,
    /// Global shortcut that shows/hides the window, e.g. `Ctrl+Alt+Escape`
    /// (see hotkey.rs); empty disables it.
    #[serde(deserialize_with = "lenient_hotkey")]
    pub hotkey: String,
    /// Whether `hotkey` is registered; turning it off keeps the combination.
    pub hotkey_enabled: bool,
    /// Priority and efficiency mode rules, applied as programs start.
    pub rules: Vec<ProcessRule>,
    /// Record history for the history page.
    pub history: bool,
    pub history_keep_days: Option<u32>,
    pub history_keep_bytes: Option<u64>,
    #[serde(deserialize_with = "lenient_monitor")]
    pub history_detail: HistoryDetail,
    pub history_dir: Option<PathBuf>,
    #[serde(deserialize_with = "lenient_monitor")]
    pub history_record: RecordGroups,
    pub history_processes: u32,
    /// Opt-in CPU sensors; an explicit enable action prepares PawnIO if needed.
    pub kernel_sensors: bool,
    /// Check for updates in the background.
    pub update_check: bool,
    /// Say in a Windows notification that an update waits while the window
    /// is not the one in use; off, only the window says it once shown.
    pub update_notify: bool,
    pub update_channel: UpdateChannel,
    pub update_route: UpdateRoute,
    /// GitHub proxy prefix, e.g. `https://gh-proxy.com/`.
    pub update_proxy: String,
    /// Show what a new version changed on its first start; off, a notice
    /// says it was updated instead.
    pub whats_new: bool,
    /// Draw the interface with the graphics card; off, the system's software
    /// rasterizer draws it on the processor.
    pub hardware_acceleration: bool,
    /// Which graphics card draws the interface while `hardware_acceleration` is on.
    #[serde(deserialize_with = "lenient_monitor")]
    pub graphics_adapter: GraphicsAdapter,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            language: Language::default(),
            theme: Theme::default(),
            onboarding: 0,
            seen_version: String::new(),
            close_to_tray: true,
            tray_icon: TrayIcon::default(),
            tray_card: true,
            tray_menu: TrayMenu::default(),
            minimized_interval: DEFAULT_BACKGROUND_INTERVAL,
            tray_interval: DEFAULT_BACKGROUND_INTERVAL,
            desktop_monitor: DesktopMonitor::default(),
            taskbar_monitor: TaskbarMonitor::default(),
            hotkey: DEFAULT_HOTKEY.into(),
            hotkey_enabled: true,
            rules: Vec::new(),
            history: true,
            history_keep_days: HistoryLimit::default().days,
            history_keep_bytes: HistoryLimit::default().bytes,
            history_detail: HistoryDetail::default(),
            history_dir: None,
            history_record: RecordGroups::default(),
            history_processes: Recording::default().processes,
            kernel_sensors: false,
            update_check: true,
            update_notify: true,
            update_channel: UpdateChannel::default(),
            update_route: UpdateRoute::default(),
            update_proxy: crate::config::PROXY_PRESETS[0].into(),
            whats_new: true,
            hardware_acceleration: true,
            graphics_adapter: GraphicsAdapter::default(),
        }
    }
}

/// A missing limit is unchanged. An explicit JSON null clears that limit.
fn nullable_limit<'de, D: serde::Deserializer<'de>, T: Deserialize<'de>>(
    d: D,
) -> Result<Option<Option<T>>, D::Error> {
    Option::<T>::deserialize(d).map(Some)
}
#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct HistoryOptionsPatch {
    #[serde(deserialize_with = "nullable_limit")]
    keep_days: Option<Option<u32>>,
    #[serde(deserialize_with = "nullable_limit")]
    keep_bytes: Option<Option<u64>>,
    detail: Option<HistoryDetail>,
    record: Option<RecordPatch>,
    processes: Option<u32>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
struct RecordPatch {
    cpu_extra: Option<bool>,
    sensors: Option<bool>,
    memory_detail: Option<bool>,
    counts: Option<bool>,
    disks: Option<bool>,
    nics: Option<bool>,
    gpus: Option<bool>,
    battery_detail: Option<bool>,
    process_disk: Option<bool>,
    process_network: Option<bool>,
    process_gpu: Option<bool>,
}
impl HistoryOptionsPatch {
    pub fn valid(&self) -> bool {
        self.processes.is_none_or(|p| matches!(p, 0 | 20 | 40))
    }
    pub fn apply(self, s: &mut Settings) {
        if let Some(n) = self.keep_days {
            s.history_keep_days = n;
        }
        if let Some(n) = self.keep_bytes {
            s.history_keep_bytes = n;
        }
        if let Some(detail) = self.detail {
            s.history_detail = detail;
        }
        if let Some(n) = self.processes {
            s.history_processes = n;
        }
        if let Some(p) = self.record {
            if let Some(on) = p.cpu_extra {
                s.history_record.cpu_extra = on;
            }
            if let Some(on) = p.sensors {
                s.history_record.sensors = on;
            }
            if let Some(on) = p.memory_detail {
                s.history_record.memory_detail = on;
            }
            if let Some(on) = p.counts {
                s.history_record.counts = on;
            }
            if let Some(on) = p.disks {
                s.history_record.disks = on;
            }
            if let Some(on) = p.nics {
                s.history_record.nics = on;
            }
            if let Some(on) = p.gpus {
                s.history_record.gpus = on;
            }
            if let Some(on) = p.battery_detail {
                s.history_record.battery_detail = on;
            }
            if let Some(on) = p.process_disk {
                s.history_record.process_disk = on;
            }
            if let Some(on) = p.process_network {
                s.history_record.process_network = on;
            }
            if let Some(on) = p.process_gpu {
                s.history_record.process_gpu = on;
            }
        }
    }
}

impl Settings {
    pub fn history_options(&self) -> HistoryOptions {
        HistoryOptions {
            limit: HistoryLimit {
                days: self.history_keep_days,
                bytes: self.history_keep_bytes,
            },
            detail: self.history_detail,
            recording: Recording {
                groups: self.history_record,
                processes: self.history_processes,
            },
        }
    }

    /// Brings settings saved by an older version up to date, in memory; they
    /// are written back with the next change. It runs with every load, so it
    /// only puts right what no version saves on purpose.
    fn migrate(&mut self) {
        if !matches!(self.history_processes, 0 | 20 | 40) {
            self.history_processes = 20;
        }
        if self.history_dir.as_ref().is_some_and(|p| !p.is_absolute()) {
            self.history_dir = None;
        }
        if self.hotkey.trim().is_empty() {
            self.hotkey = DEFAULT_HOTKEY.into();
        }
        // A hand edit to an interval on offer nowhere.
        for ms in [&mut self.minimized_interval, &mut self.tray_interval] {
            if !BACKGROUND_INTERVALS.contains(ms) {
                *ms = DEFAULT_BACKGROUND_INTERVAL;
            }
        }
        if !MONITOR_OPACITIES.contains(&self.desktop_monitor.opacity) {
            self.desktop_monitor.opacity = 100;
        }
        if !MONITOR_OPACITIES.contains(&self.taskbar_monitor.opacity) {
            self.taskbar_monitor.opacity = 100;
        }
        self.taskbar_monitor.rows = self.taskbar_monitor.rows.clamp(1, 2);
    }

    /// The sampler's cadences while minimized and while in the tray.
    pub fn background_intervals(&self) -> crate::sampler::Control {
        crate::sampler::Control::SetBackgroundIntervals {
            minimized: Duration::from_millis(self.minimized_interval),
            tray: Duration::from_millis(self.tray_interval),
        }
    }
}

/// A hotkey that is not text (a hand edit) reads as the default instead of
/// sending every other setting back to its default too.
fn lenient_hotkey<'de, D: serde::Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    Ok(match serde_json::Value::deserialize(d)? {
        serde_json::Value::String(hotkey) => hotkey,
        _ => DEFAULT_HOTKEY.into(),
    })
}

/// Kept in the order given, each entry at most once.
fn distinct<T: PartialEq>(items: Vec<T>) -> Vec<T> {
    let mut kept = Vec::with_capacity(items.len());
    for item in items {
        if !kept.contains(&item) {
            kept.push(item);
        }
    }
    kept
}

/// Partial update to [`DesktopMonitor`].
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct DesktopMonitorPatch {
    pub enabled: Option<bool>,
    pub metrics: Option<Vec<Reading>>,
    pub order: Option<Vec<Metric>>,
    pub layout: Option<DeskLayout>,
    pub style: Option<DeskStyle>,
    pub grouping: Option<DeskGrouping>,
    pub topmost: Option<bool>,
    pub locked: Option<bool>,
    pub click_through: Option<bool>,
    pub opacity: Option<u8>,
    pub position: Option<[i32; 2]>,
}

impl DesktopMonitorPatch {
    pub fn valid(&self) -> bool {
        self.opacity
            .is_none_or(|value| MONITOR_OPACITIES.contains(&value))
    }

    pub fn merge(&mut self, newer: Self) {
        if newer.enabled.is_some() {
            self.enabled = newer.enabled;
        }
        if newer.metrics.is_some() {
            self.metrics = newer.metrics;
        }
        if newer.order.is_some() {
            self.order = newer.order;
        }
        if newer.layout.is_some() {
            self.layout = newer.layout;
        }
        if newer.style.is_some() {
            self.style = newer.style;
        }
        if newer.grouping.is_some() {
            self.grouping = newer.grouping;
        }
        if newer.topmost.is_some() {
            self.topmost = newer.topmost;
        }
        if newer.locked.is_some() {
            self.locked = newer.locked;
        }
        if newer.click_through.is_some() {
            self.click_through = newer.click_through;
        }
        if newer.opacity.is_some() {
            self.opacity = newer.opacity;
        }
        if newer.position.is_some() {
            self.position = newer.position;
        }
    }

    pub fn apply(self, monitor: &mut DesktopMonitor) {
        if let Some(enabled) = self.enabled {
            monitor.enabled = enabled;
        }
        if let Some(metrics) = self.metrics {
            monitor.metrics = distinct(metrics);
        }
        if let Some(order) = self.order {
            monitor.order = distinct(order);
        }
        if let Some(layout) = self.layout {
            monitor.layout = layout;
        }
        if let Some(style) = self.style {
            monitor.style = style;
        }
        if let Some(grouping) = self.grouping {
            monitor.grouping = grouping;
        }
        if let Some(topmost) = self.topmost {
            monitor.topmost = topmost;
        }
        if let Some(locked) = self.locked {
            monitor.locked = locked;
        }
        if let Some(click_through) = self.click_through {
            monitor.click_through = click_through;
        }
        if let Some(opacity) = self.opacity {
            monitor.opacity = opacity;
        }
        if let Some(position) = self.position {
            monitor.position = Some(position);
        }
    }
}

/// Partial update to [`TaskbarMonitor`].
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct TaskbarMonitorPatch {
    pub enabled: Option<bool>,
    pub metrics: Option<Vec<Reading>>,
    pub order: Option<Vec<Metric>>,
    pub place: Option<TaskbarPlace>,
    pub style: Option<TaskbarStyle>,
    pub size: Option<TaskbarSize>,
    pub rows: Option<u8>,
    pub colored: Option<bool>,
    pub opacity: Option<u8>,
    pub display: Option<String>,
}

impl TaskbarMonitorPatch {
    pub fn valid(&self) -> bool {
        self.opacity
            .is_none_or(|value| MONITOR_OPACITIES.contains(&value))
    }

    pub fn merge(&mut self, newer: Self) {
        if newer.enabled.is_some() {
            self.enabled = newer.enabled;
        }
        if newer.metrics.is_some() {
            self.metrics = newer.metrics;
        }
        if newer.order.is_some() {
            self.order = newer.order;
        }
        if newer.place.is_some() {
            self.place = newer.place;
        }
        if newer.style.is_some() {
            self.style = newer.style;
        }
        if newer.size.is_some() {
            self.size = newer.size;
        }
        if newer.rows.is_some() {
            self.rows = newer.rows;
        }
        if newer.colored.is_some() {
            self.colored = newer.colored;
        }
        if newer.opacity.is_some() {
            self.opacity = newer.opacity;
        }
        if newer.display.is_some() {
            self.display = newer.display;
        }
    }

    pub fn apply(self, monitor: &mut TaskbarMonitor) {
        if let Some(enabled) = self.enabled {
            monitor.enabled = enabled;
        }
        if let Some(metrics) = self.metrics {
            monitor.metrics = distinct(metrics);
        }
        if let Some(order) = self.order {
            monitor.order = distinct(order);
        }
        if let Some(place) = self.place {
            monitor.place = place;
        }
        if let Some(style) = self.style {
            monitor.style = style;
        }
        if let Some(size) = self.size {
            monitor.size = size;
        }
        if let Some(rows) = self.rows {
            monitor.rows = rows.clamp(1, 2);
        }
        if let Some(colored) = self.colored {
            monitor.colored = colored;
        }
        if let Some(opacity) = self.opacity {
            monitor.opacity = opacity;
        }
        if let Some(display) = self.display {
            monitor.display = display;
        }
    }
}

fn default_hotkey_str() -> &'static str {
    DEFAULT_HOTKEY
}

/// What the settings page shows: stored settings plus live state.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SettingsView<E> {
    #[serde(flatten)]
    pub settings: Settings,
    pub autostart: bool,
    /// Why the hotkey is not active (e.g. taken by another app).
    pub hotkey_error: Option<E>,
    #[serde(skip_deserializing, default = "default_hotkey_str")]
    pub default_hotkey: &'static str,
    /// Usable hardware graphics adapters currently reported by the system.
    pub graphics_adapters: Vec<SelectedAdapter>,
}

impl<E> Default for SettingsView<E> {
    fn default() -> Self {
        Self {
            settings: Settings::default(),
            autostart: false,
            hotkey_error: None,
            default_hotkey: DEFAULT_HOTKEY,
            graphics_adapters: Vec::new(),
        }
    }
}

pub struct SettingsStore {
    path: PathBuf,
    pub current: Mutex<Settings>,
}

impl SettingsStore {
    pub fn load(path: PathBuf) -> Self {
        let mut current = read(&path).unwrap_or_default();
        current.migrate();
        Self {
            path,
            current: Mutex::new(current),
        }
    }

    pub fn get(&self) -> Settings {
        self.current.lock().unwrap().clone()
    }

    pub fn update(&self, f: impl FnOnce(&mut Settings)) -> std::io::Result<Settings> {
        let mut s = self.current.lock().unwrap();
        let mut next = s.clone();
        f(&mut next);
        write(&self.path, &saved(&next)?)?;
        *s = next;
        Ok(s.clone())
    }
}

/// The file's contents for `settings`: what differs from the defaults,
/// within groups of settings as well.
fn saved(settings: &Settings) -> serde_json::Result<Vec<u8>> {
    let mut value = serde_json::to_value(settings)?;
    without_defaults(&mut value, &serde_json::to_value(Settings::default())?);
    serde_json::to_vec_pretty(&value)
}

fn without_defaults(value: &mut serde_json::Value, default: &serde_json::Value) {
    let (serde_json::Value::Object(fields), serde_json::Value::Object(defaults)) = (value, default)
    else {
        return;
    };
    fields.retain(|name, field| match defaults.get(name) {
        Some(default) if field == default => false,
        Some(default) => {
            without_defaults(field, default);
            true
        }
        None => true,
    });
}

/// The saved settings; None means defaults. Whatever stands in the way is
/// logged by kind, never by content: settings lost across a restart can then
/// be told apart (no file, an empty or zeroed one, one that does not parse).
/// A file that does not parse is kept as `settings.json.bad`, since the next
/// change would overwrite it.
fn read(path: &Path) -> Option<Settings> {
    let mut retries = 3;
    let bytes = loop {
        match std::fs::read(path) {
            Ok(bytes) => break bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                log::info!("settings: none saved, using defaults");
                return None;
            }
            // Another program (a virus scanner, say) may hold it for a moment;
            // defaults now would overwrite it with the next change.
            Err(_) if retries > 0 => {
                retries -= 1;
                std::thread::sleep(Duration::from_millis(100));
            }
            Err(e) => {
                log::warn!(
                    "settings: not read ({}), path={}, using defaults",
                    argus_core::diagnostics::io(&e),
                    argus_core::diagnostics::path(path)
                );
                return None;
            }
        }
    };
    match serde_json::from_slice::<Settings>(&bytes) {
        Ok(settings) => {
            log::info!("settings: loaded (onboarding {})", settings.onboarding);
            Some(settings)
        }
        Err(e) => {
            let kind = if bytes.is_empty() {
                "empty"
            } else if bytes.iter().all(|&b| b == 0) {
                "all zero bytes"
            } else {
                "not valid"
            };
            log::warn!(
                "settings: {} bytes, {kind} ({:?} error at line {}, column {}), path={}, using defaults",
                bytes.len(),
                e.classify(),
                e.line(),
                e.column(),
                argus_core::diagnostics::path(path)
            );
            if let Err(error) = std::fs::rename(path, path.with_extension("json.bad")) {
                argus_core::diagnostics::warn(
                    "preserve invalid settings",
                    format!(
                        "{}; source={}; destination={}",
                        argus_core::diagnostics::io(&error),
                        argus_core::diagnostics::path(path),
                        argus_core::diagnostics::path(&path.with_extension("json.bad"))
                    ),
                );
            }
            None
        }
    }
}

/// Writes through a temporary file that reaches the disk before it replaces
/// the old one, so a crash, a forced restart or a power cut leaves the old
/// settings or the new ones, never an empty or cut-off file.
pub(crate) fn write(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut stage = "create settings directory";
    let result = write_with_stage(path, bytes, &mut stage);
    if let Err(error) = &result {
        argus_core::diagnostics::warn(
            stage,
            format!(
                "{}; path={}",
                argus_core::diagnostics::io(error),
                argus_core::diagnostics::path(path)
            ),
        );
    }
    result
}

fn write_with_stage(path: &Path, bytes: &[u8], stage: &mut &'static str) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let partial = path.with_extension("json.partial");
    *stage = "create temporary settings file";
    let result = std::fs::File::create(&partial)
        .and_then(|mut file| {
            *stage = "write temporary settings file";
            file.write_all(bytes)?;
            *stage = "flush settings file";
            file.sync_all()
        })
        .and_then(|_| {
            *stage = "replace settings file";
            std::fs::rename(&partial, path)
        });
    if result.is_err() {
        let _ = std::fs::remove_file(&partial);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_save_does_not_enable_kernel_sensors_in_memory() {
        let id = unsafe { windows::Win32::System::Com::CoCreateGuid() }.unwrap();
        let directory = std::env::temp_dir().join(format!("argus-settings-{id:?}"));
        std::fs::create_dir(&directory).unwrap();
        let store = SettingsStore {
            path: directory.clone(),
            current: Mutex::new(Settings::default()),
        };
        assert!(
            store
                .update(|settings| settings.kernel_sensors = true)
                .is_err()
        );
        assert!(!store.get().kernel_sensors);
        std::fs::remove_dir(directory).unwrap();
    }

    #[test]
    fn a_cleared_hotkey_reads_as_turned_off() {
        let mut settings: Settings = serde_json::from_str(r#"{"hotkey": ""}"#).unwrap();
        settings.migrate();
        assert_eq!(settings.hotkey, DEFAULT_HOTKEY);
        assert!(settings.hotkey_enabled);

        let mut settings: Settings =
            serde_json::from_str(r#"{"hotkey": "   ", "hotkeyEnabled": false}"#).unwrap();
        settings.migrate();
        assert_eq!(settings.hotkey, DEFAULT_HOTKEY);
        assert!(!settings.hotkey_enabled);

        let mut settings: Settings =
            serde_json::from_str(r#"{"hotkey": "Ctrl+Alt+KeyK"}"#).unwrap();
        settings.migrate();
        assert_eq!(settings.hotkey, "Ctrl+Alt+KeyK");
        assert!(settings.hotkey_enabled);
    }

    #[test]
    fn tray_choices_round_trip_and_unknown_names_read_as_defaults() {
        // Settings saved before the tray choices existed.
        let settings: Settings = serde_json::from_str(r#"{"closeToTray": false}"#).unwrap();
        assert_eq!(settings.tray_icon, TrayIcon::Logo);
        assert!(settings.tray_card);
        assert_eq!(settings.tray_menu, TrayMenu::Panel);
        // Names from a newer version keep the other settings.
        let settings: Settings = serde_json::from_str(
            r#"{"trayIcon": "sparkline", "trayMenu": "wheel", "closeToTray": false}"#,
        )
        .unwrap();
        assert_eq!(settings.tray_icon, TrayIcon::Logo);
        assert_eq!(settings.tray_menu, TrayMenu::Panel);
        assert!(!settings.close_to_tray);
        for icon in [
            TrayIcon::Logo,
            TrayIcon::Load,
            TrayIcon::Share,
            TrayIcon::Number,
            TrayIcon::Runner,
        ] {
            for menu in [TrayMenu::Panel, TrayMenu::Menu] {
                let saved = Settings {
                    tray_icon: icon,
                    tray_card: false,
                    tray_menu: menu,
                    ..Settings::default()
                };
                let read: Settings =
                    serde_json::from_str(&serde_json::to_string(&saved).unwrap()).unwrap();
                assert_eq!(
                    (read.tray_icon, read.tray_card, read.tray_menu),
                    (icon, false, menu)
                );
            }
        }
    }

    #[test]
    fn monitors_start_off_and_keep_what_they_know() {
        // Settings saved before the monitors existed.
        let old: Settings = serde_json::from_str(r#"{"closeToTray": false}"#).unwrap();
        assert_eq!(old.desktop_monitor, DesktopMonitor::default());
        assert_eq!(old.taskbar_monitor, TaskbarMonitor::default());
        assert!(!old.desktop_monitor.enabled && !old.taskbar_monitor.enabled);
        // Unknown and repeated metrics drop out; an unknown place reads as
        // the tray; the rest of the monitor stays.
        let newer: Settings = serde_json::from_str(
            r#"{"desktopMonitor": {"enabled": true, "metrics": ["fps", "network", "cpu", "network"], "position": [-1200, 40]},
                "taskbarMonitor": {"enabled": true, "metrics": [], "place": "middle"}}"#,
        )
        .unwrap();
        assert!(newer.desktop_monitor.enabled);
        assert_eq!(
            newer.desktop_monitor.metrics,
            [Metric::Network, Metric::Cpu].map(Reading::from)
        );
        assert_eq!(newer.desktop_monitor.position, Some([-1200, 40]));
        assert!(newer.desktop_monitor.topmost);
        assert!(newer.taskbar_monitor.enabled);
        assert!(newer.taskbar_monitor.metrics.is_empty());
        assert!(newer.desktop_monitor.order.is_empty() && newer.taskbar_monitor.order.is_empty());
        assert_eq!(newer.taskbar_monitor.place, TaskbarPlace::Tray);
        // An arrangement keeps the metrics it knows, each once.
        let arranged: Settings = serde_json::from_str(
            r#"{"taskbarMonitor": {"order": ["disk", "fps", "cpuPower", "disk", 3, "cpu"]}}"#,
        )
        .unwrap();
        assert_eq!(
            arranged.taskbar_monitor.order,
            [Metric::Disk, Metric::CpuPower, Metric::Cpu]
        );
        assert_eq!(newer.taskbar_monitor.style, TaskbarStyle::Labels);
        // Settings without the later appearance fields show the defaults.
        assert_eq!(newer.taskbar_monitor.size, TaskbarSize::Medium);
        assert_eq!(newer.taskbar_monitor.rows, 2);
        assert!(!newer.taskbar_monitor.colored);
        assert_eq!(newer.taskbar_monitor.opacity, 100);
        assert!(newer.taskbar_monitor.display.is_empty());
        let styled: Settings =
            serde_json::from_str(r#"{"taskbarMonitor": {"style": "figures"}}"#).unwrap();
        assert_eq!(styled.taskbar_monitor.style, TaskbarStyle::Figures);
        let sized: Settings = serde_json::from_str(
            r#"{"taskbarMonitor": {"size": "large", "rows": 1, "colored": true, "opacity": 70}}"#,
        )
        .unwrap();
        assert_eq!(sized.taskbar_monitor.size, TaskbarSize::Large);
        assert_eq!(sized.taskbar_monitor.rows, 1);
        assert!(sized.taskbar_monitor.colored);
        assert_eq!(sized.taskbar_monitor.opacity, 70);
        let unnamed: Settings =
            serde_json::from_str(r#"{"taskbarMonitor": {"size": "huge"}}"#).unwrap();
        assert_eq!(unnamed.taskbar_monitor.size, TaskbarSize::Medium);
        let capsules: Settings =
            serde_json::from_str(r#"{"taskbarMonitor": {"style": "capsules"}}"#).unwrap();
        assert_eq!(capsules.taskbar_monitor.style, TaskbarStyle::Capsules);
        let unknown: Settings =
            serde_json::from_str(r#"{"taskbarMonitor": {"style": "neon"}}"#).unwrap();
        assert_eq!(unknown.taskbar_monitor.style, TaskbarStyle::Labels);
        // The desktop monitor's look: a panel of cards in a list unless
        // saved otherwise; names it does not know read as those.
        assert_eq!(
            (
                newer.desktop_monitor.layout,
                newer.desktop_monitor.style,
                newer.desktop_monitor.grouping
            ),
            (DeskLayout::Panel, DeskStyle::List, DeskGrouping::Cards)
        );
        let look: Settings = serde_json::from_str(
            r#"{"desktopMonitor": {"layout": "strip", "style": "gauges", "grouping": "rules"}}"#,
        )
        .unwrap();
        assert_eq!(
            (
                look.desktop_monitor.layout,
                look.desktop_monitor.style,
                look.desktop_monitor.grouping
            ),
            (DeskLayout::Strip, DeskStyle::Gauges, DeskGrouping::Rules)
        );
        let strange: Settings = serde_json::from_str(
            r#"{"desktopMonitor": {"layout": "ring", "style": "3d", "grouping": "boxes"}}"#,
        )
        .unwrap();
        assert_eq!(strange.desktop_monitor, DesktopMonitor::default());
        assert_eq!(
            serde_json::to_value(&look.desktop_monitor).unwrap()["grouping"],
            "rules"
        );
        // A monitor that does not read at all keeps the other settings.
        let mut edited: Settings = serde_json::from_str(
            r#"{"desktopMonitor": {"opacity": "half"}, "taskbarMonitor": 3, "closeToTray": false}"#,
        )
        .unwrap();
        edited.migrate();
        assert_eq!(edited.desktop_monitor, DesktopMonitor::default());
        assert_eq!(edited.taskbar_monitor, TaskbarMonitor::default());
        assert!(!edited.close_to_tray);
        // An opacity on offer nowhere reads as opaque, and rows clamp to 1..=2.
        let mut odd: Settings =
            serde_json::from_str(r#"{"desktopMonitor": {"opacity": 55, "locked": true}}"#).unwrap();
        odd.migrate();
        assert_eq!(odd.desktop_monitor.opacity, 100);
        assert!(odd.desktop_monitor.locked);
        let mut dim: Settings =
            serde_json::from_str(r#"{"taskbarMonitor": {"opacity": 55, "rows": 0}}"#).unwrap();
        dim.migrate();
        assert_eq!(dim.taskbar_monitor.opacity, 100);
        assert_eq!(dim.taskbar_monitor.rows, 1);
        for (input, expected) in [(0, 1), (1, 1), (2, 2), (3, 2), (255, 2)] {
            dim.taskbar_monitor.rows = input;
            dim.migrate();
            assert_eq!(dim.taskbar_monitor.rows, expected);
        }
        // Sparse saving keeps non-default taskbar appearance fields intact.
        let mut sparse = Settings::default();
        sparse.taskbar_monitor.size = TaskbarSize::Small;
        sparse.taskbar_monitor.rows = 1;
        sparse.taskbar_monitor.colored = true;
        sparse.taskbar_monitor.opacity = 60;
        let restored: Settings = serde_json::from_slice(&saved(&sparse).unwrap()).unwrap();
        assert_eq!(restored.taskbar_monitor, sparse.taskbar_monitor);
        // Everything round-trips.
        let saved = Settings {
            desktop_monitor: DesktopMonitor {
                enabled: true,
                metrics: Metric::ALL.map(Reading::from).to_vec(),
                order: vec![Metric::Disk, Metric::DiskTemperature, Metric::Cpu],
                layout: DeskLayout::Strip,
                style: DeskStyle::Curves,
                grouping: DeskGrouping::Stripes,
                topmost: false,
                locked: true,
                click_through: true,
                opacity: 70,
                position: Some([10, 20]),
            },
            taskbar_monitor: TaskbarMonitor {
                enabled: true,
                metrics: vec![
                    Reading::from(Metric::GpuTemperature),
                    Reading::parse(
                        "diskTemperature@disk:nvme|Samsung SSD 990 PRO 2TB|2000398934016#1",
                    )
                    .unwrap(),
                ],
                order: vec![Metric::Network, Metric::Memory],
                place: TaskbarPlace::Start,
                style: TaskbarStyle::Curves,
                size: TaskbarSize::Large,
                rows: 1,
                colored: true,
                opacity: 70,
                display: r"\\?\DISPLAY#ACM0001#5&1&UID4353#{e6f07b5f-ee97-4a90-b076-33f57bf4eaa7}"
                    .into(),
            },
            ..Settings::default()
        };
        let read: Settings = serde_json::from_str(&serde_json::to_string(&saved).unwrap()).unwrap();
        assert_eq!(read.desktop_monitor, saved.desktop_monitor);
        assert_eq!(read.taskbar_monitor, saved.taskbar_monitor);
    }

    #[test]
    fn readings_name_a_device_only_where_a_metric_reads_one() {
        let keyed = Reading::parse("network@nic:Intel(R) Wi-Fi 6E AX211|WLAN").unwrap();
        assert_eq!(keyed.metric, Metric::Network);
        assert_eq!(
            keyed.device.as_deref(),
            Some("nic:Intel(R) Wi-Fi 6E AX211|WLAN")
        );
        assert_eq!(keyed.text(), "network@nic:Intel(R) Wi-Fi 6E AX211|WLAN");
        // A key may hold the separator itself: only the first one counts.
        assert_eq!(
            Reading::parse("gpu@gpu:A@B").unwrap().device.as_deref(),
            Some("gpu:A@B")
        );
        // The CPU and the rest read no device; an empty one is none.
        assert_eq!(Reading::parse("cpu@x"), Some(Reading::from(Metric::Cpu)));
        assert_eq!(Reading::parse("disk@"), Some(Reading::from(Metric::Disk)));
        assert_eq!(Reading::parse("fps@x"), None);
        // Saved lists keep a device's readings apart from the default's.
        let saved: Settings = serde_json::from_str(
            r#"{"taskbarMonitor": {"metrics": ["disk", "disk@disk:sata|WD|4", "disk", "cpu@gpu:x", 7]}}"#,
        )
        .unwrap();
        assert_eq!(
            saved.taskbar_monitor.metrics,
            [
                Reading::from(Metric::Disk),
                Reading::parse("disk@disk:sata|WD|4").unwrap(),
                Reading::from(Metric::Cpu),
            ]
        );
    }

    #[test]
    fn a_hotkey_that_is_not_text_keeps_the_other_settings() {
        let settings: Settings =
            serde_json::from_str(r#"{"hotkey": 5, "closeToTray": false}"#).unwrap();
        assert_eq!(settings.hotkey, DEFAULT_HOTKEY);
        assert!(!settings.close_to_tray);
    }

    #[test]
    fn background_intervals_default_to_5_s_and_drop_odd_values() {
        // Settings from before these existed.
        let mut old: Settings = serde_json::from_str(r#"{"closeToTray": true}"#).unwrap();
        old.migrate();
        assert_eq!((old.minimized_interval, old.tray_interval), (5000, 5000));
        let mut edited: Settings =
            serde_json::from_str(r#"{"minimizedInterval": 3000, "trayInterval": 30000}"#).unwrap();
        edited.migrate();
        assert_eq!(
            (edited.minimized_interval, edited.tray_interval),
            (5000, 30_000)
        );
    }

    #[test]
    fn what_changed_shows_by_default_and_old_settings_have_seen_no_version() {
        let old: Settings =
            serde_json::from_str(r#"{"closeToTray": true, "onboarding": 1}"#).unwrap();
        assert!(old.whats_new);
        assert_eq!(old.seen_version, "");
        let saved: Settings =
            serde_json::from_str(r#"{"whatsNew": false, "seenVersion": "0.2.0"}"#).unwrap();
        assert!(!saved.whats_new);
        assert_eq!(saved.seen_version, "0.2.0");
    }

    #[test]
    fn update_notifications_are_on_until_turned_off() {
        // Settings saved before the choice existed.
        let old: Settings = serde_json::from_str(r#"{"updateCheck": true}"#).unwrap();
        assert!(old.update_notify);
        let saved: Settings = serde_json::from_str(r#"{"updateNotify": false}"#).unwrap();
        assert!(!saved.update_notify);
    }

    #[test]
    fn hardware_acceleration_is_on_until_turned_off() {
        // Settings saved before the choice existed.
        let old: Settings = serde_json::from_str(r#"{"closeToTray": true}"#).unwrap();
        assert!(old.hardware_acceleration);
        assert_eq!(old.graphics_adapter, super::GraphicsAdapter::Auto);
        let saved = Settings {
            hardware_acceleration: false,
            ..Settings::default()
        };
        let read: Settings = serde_json::from_str(&serde_json::to_string(&saved).unwrap()).unwrap();
        assert!(!read.hardware_acceleration);
    }

    #[test]
    fn graphics_adapter_omits_auto_default_and_round_trips_selected_card() {
        let dir = scratch();
        let path = dir.join("settings.json");
        let store = SettingsStore::load(path.clone());
        store.update(|s| s.close_to_tray = false).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(!text.contains("graphicsAdapter"));

        let chosen = super::SelectedAdapter {
            vendor_id: 0x10DE,
            device_id: 0x28A0,
            sub_sys_id: Some(0x17431043),
            pci: Some((1, 0, 0)),
            name: "Contoso RTX 4060 Laptop GPU".into(),
        };
        store
            .update(|s| s.graphics_adapter = super::GraphicsAdapter::Adapter(chosen.clone()))
            .unwrap();
        let reloaded = SettingsStore::load(path.clone()).get();
        assert_eq!(
            reloaded.graphics_adapter,
            super::GraphicsAdapter::Adapter(chosen.clone())
        );

        // Hand-edited invalid values fall back to Auto without losing other settings.
        std::fs::write(&path, br#"{"closeToTray":false,"graphicsAdapter":123}"#).unwrap();
        let lenient = SettingsStore::load(path).get();
        assert!(!lenient.close_to_tray);
        assert_eq!(lenient.graphics_adapter, super::GraphicsAdapter::Auto);
        assert!(serde_json::from_str::<super::GraphicsAdapter>(r#"{}"#).is_err());

        let second = super::SelectedAdapter {
            pci: Some((65, 0, 0)),
            ..chosen.clone()
        };
        let igpu = super::SelectedAdapter {
            vendor_id: 0x1002,
            device_id: 0x15BF,
            sub_sys_id: Some(0x1F121043),
            pci: Some((101, 0, 0)),
            name: "Contoso Radeon 780M Graphics".into(),
        };
        assert_eq!(
            super::adapter_ordinals(&[chosen.clone(), igpu.clone()]),
            vec![None, None]
        );
        assert_eq!(
            super::adapter_ordinals(&[chosen.clone(), second.clone(), igpu]),
            vec![Some(1), Some(2), None]
        );
        assert_eq!(second.select(&[chosen, second.clone()]), Some(1));
    }

    #[test]
    fn history_settings_and_partial_edits_round_trip_through_old_files() {
        let dir = scratch();
        let path = dir.join("settings.json");
        std::fs::write(&path, br#"{"history":false,"closeToTray":false}"#).unwrap();
        let store = SettingsStore::load(path.clone());
        let old = store.get();
        assert!(!old.history && !old.close_to_tray);
        assert_eq!(old.history_keep_days, Some(30));
        assert_eq!(old.history_keep_bytes, Some(2_u64 << 30));
        assert_eq!(old.history_detail, HistoryDetail::Minute7);
        assert_eq!(old.history_processes, 20);
        assert_eq!(old.history_record, RecordGroups::default());
        assert!(old.history_dir.is_none());
        for json in [
            r#"{"keepDays":null,"detail":"full","record":{"sensors":false},"processes":40}"#,
            r#"{"keepBytes":null,"record":{"nics":false}}"#,
        ] {
            let patch: HistoryOptionsPatch = serde_json::from_str(json).unwrap();
            assert!(patch.valid());
            store
                .update(|s| {
                    patch.apply(s);
                    s.history_dir = Some(dir.clone());
                })
                .unwrap();
        }
        let again = SettingsStore::load(path).get();
        assert_eq!(again.history_detail, HistoryDetail::Full);
        assert_eq!(again.history_dir, Some(dir.clone()));
        assert_eq!(
            (
                again.history_keep_days,
                again.history_keep_bytes,
                again.history_processes
            ),
            (None, None, 40)
        );
        assert!(
            !again.history_record.sensors
                && !again.history_record.nics
                && again.history_record.disks
        );
        assert!(
            serde_json::from_str::<HistoryOptionsPatch>(r#"{"record":{"unknown":true}}"#).is_err()
        );
        assert!(
            !serde_json::from_str::<HistoryOptionsPatch>(r#"{"processes":21}"#)
                .unwrap()
                .valid()
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn monitor_patches_merge_validate_and_apply() {
        let mut desktop = DesktopMonitorPatch {
            enabled: Some(true),
            opacity: Some(90),
            ..Default::default()
        };
        assert!(desktop.valid());
        desktop.merge(DesktopMonitorPatch {
            opacity: Some(80),
            metrics: Some(vec![Reading::from(Metric::Cpu), Reading::from(Metric::Cpu)]),
            ..Default::default()
        });
        assert_eq!(desktop.enabled, Some(true));
        assert_eq!(desktop.opacity, Some(80));
        let mut state = DesktopMonitor::default();
        desktop.apply(&mut state);
        assert!(state.enabled);
        assert_eq!(state.opacity, 80);
        assert_eq!(state.metrics.len(), 1);
        assert!(
            !DesktopMonitorPatch {
                opacity: Some(79),
                ..Default::default()
            }
            .valid()
        );

        let mut taskbar = TaskbarMonitorPatch {
            enabled: Some(true),
            rows: Some(5),
            ..Default::default()
        };
        taskbar.merge(TaskbarMonitorPatch {
            colored: Some(true),
            ..Default::default()
        });
        let mut tb_state = TaskbarMonitor::default();
        taskbar.apply(&mut tb_state);
        assert!(tb_state.enabled && tb_state.colored && tb_state.rows == 2);
    }
    fn scratch() -> PathBuf {
        let id = unsafe { windows::Win32::System::Com::CoCreateGuid() }.unwrap();
        let directory = std::env::temp_dir().join(format!("argus-settings-{id:?}"));
        std::fs::create_dir(&directory).unwrap();
        directory
    }

    #[test]
    fn saves_keep_only_what_differs_from_the_defaults() {
        let dir = scratch();
        let path = dir.join("settings.json");
        // A file an earlier version wrote in full, defaults and all.
        std::fs::write(
            &path,
            serde_json::to_vec_pretty(&serde_json::json!({
                "language": "system", "theme": "dark", "onboarding": 1,
                "seenVersion": "0.5.0", "closeToTray": true, "minimizedInterval": 5000,
                "trayInterval": 30000, "hotkey": "Ctrl+Alt+Escape", "hotkeyEnabled": true,
                "rules": [], "history": true, "kernelSensors": false, "updateCheck": true,
                "updateChannel": "stable", "updateRoute": "auto",
                "updateProxy": crate::config::PROXY_PRESETS[0], "whatsNew": true,
            }))
            .unwrap(),
        )
        .unwrap();
        let store = SettingsStore::load(path.clone());
        store
            .update(|s| {
                s.seen_version = "0.6.0".into();
                s.history_keep_days = None;
                s.desktop_monitor.locked = true;
                s.taskbar_monitor.style = TaskbarStyle::Figures;
                s.history_record.sensors = false;
            })
            .unwrap();
        let file: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(
            file,
            serde_json::json!({
                "theme": "dark", "onboarding": 1, "seenVersion": "0.6.0", "trayInterval": 30000,
                "historyKeepDays": null,
                "desktopMonitor": {"locked": true},
                "taskbarMonitor": {"style": "figures"},
                "historyRecord": {"sensors": false},
            })
        );
        // What was left out reads back as the defaults, inside groups too.
        let again = SettingsStore::load(path).get();
        assert_eq!(
            serde_json::to_value(&again).unwrap(),
            serde_json::to_value(store.get()).unwrap()
        );
        assert_eq!(again.history_keep_days, None);
        assert_eq!(again.history_keep_bytes, HistoryLimit::default().bytes);
        assert!(again.desktop_monitor.locked && again.desktop_monitor.topmost);
        assert_eq!(
            again.taskbar_monitor.metrics,
            TaskbarMonitor::default().metrics
        );
        assert!(!again.history_record.sensors && again.history_record.disks);
        // Every group reads a missing field as its default.
        assert_eq!(
            serde_json::from_str::<DesktopMonitor>("{}").unwrap(),
            DesktopMonitor::default()
        );
        assert_eq!(
            serde_json::from_str::<TaskbarMonitor>("{}").unwrap(),
            TaskbarMonitor::default()
        );
        assert_eq!(
            serde_json::from_str::<RecordGroups>("{}").unwrap(),
            RecordGroups::default()
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn saved_settings_come_back_and_leave_no_temporary_file() {
        let directory = scratch();
        let path = directory.join("settings.json");
        let store = SettingsStore::load(path.clone());
        store.update(|s| s.onboarding = 1).unwrap();
        store
            .update(|s| s.language = Language::Locale(Locale::EnUs))
            .unwrap();
        let again = SettingsStore::load(path).get();
        assert_eq!(again.onboarding, 1);
        assert_eq!(again.language, Language::Locale(Locale::EnUs));
        let names: Vec<String> = std::fs::read_dir(&directory)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        assert_eq!(names, vec!["settings.json"]);
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn a_damaged_file_reads_as_defaults_and_is_kept_aside() {
        let directory = scratch();
        let path = directory.join("settings.json");
        let cut_off = b"{\"onboarding\": 1, \"lang";
        for damaged in [&b""[..], &[0; 300][..], &cut_off[..]] {
            std::fs::write(&path, damaged).unwrap();
            let store = SettingsStore::load(path.clone());
            assert_eq!(store.get().onboarding, 0);
            assert!(!path.exists());
            assert_eq!(
                std::fs::read(directory.join("settings.json.bad")).unwrap(),
                damaged
            );
            // The next change starts a new file and leaves the damaged one be.
            store.update(|s| s.onboarding = 1).unwrap();
            assert_eq!(SettingsStore::load(path.clone()).get().onboarding, 1);
            std::fs::remove_file(&path).unwrap();
        }
        std::fs::remove_dir_all(directory).unwrap();
    }
}
