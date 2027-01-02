//! User settings that the native side needs before the UI loads (language,
//! theme, hotkey, close behavior, autostart, process rules, history recording,
//! updates and what a new version shows first, onboarding), persisted as JSON
//! in the app config dir.
//!
//! A save writes only what differs from the defaults (`saved`): a setting
//! never changed follows the default of whichever version reads it, so a
//! changed default needs no migration. A file that holds more shrinks to
//! that with its next save, and every version saves on its first start
//! (`seen_version`).

mod closing;
mod graphics;
mod monitors;
mod store;
pub mod transfer;

use std::path::PathBuf;
use std::time::Duration;

use argus_core::history::{HistoryDetail, HistoryLimit, HistoryOptions, RecordGroups, Recording};
use argus_core::i18n::Locale;
use argus_core::rules::ProcessRule;
pub use closing::ShownMonitors;
pub use graphics::{GraphicsAdapter, SelectedAdapter, adapter_ordinals};
pub use monitors::{DesktopMonitorPatch, TaskbarMonitorPatch, ThresholdsPatch};
use serde::{Deserialize, Serialize};
#[cfg(test)]
use store::saved;
pub use store::{HistoryLeftBehind, SettingsStore, SettingsView, Unsaved};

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

/// What the tray icon shows: the app's icon, or a live reading as the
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

/// Percentage readings supported by every live tray style. Older settings
/// and unknown choices keep the original CPU reading.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TrayMetric {
    Memory,
    Gpu,
    GpuMemory,
    DiskActive,
    Npu,
    CpuTemperature,
    #[default]
    #[serde(other)]
    Cpu,
}

impl TrayMetric {
    pub const ALL: [Self; 7] = [
        Self::Cpu,
        Self::Memory,
        Self::Gpu,
        Self::GpuMemory,
        Self::DiskActive,
        Self::Npu,
        Self::CpuTemperature,
    ];

    /// Shares the corresponding monitor's label and thresholds.
    pub fn metric(self) -> Metric {
        match self {
            Self::Cpu => Metric::Cpu,
            Self::CpuTemperature => Metric::CpuTemperature,
            Self::Memory => Metric::Memory,
            Self::Gpu => Metric::Gpu,
            Self::Npu => Metric::Npu,
            Self::GpuMemory => Metric::GpuMemory,
            Self::DiskActive => Metric::DiskActive,
        }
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

/// A change to the tray's settings (`commands::set_tray`): each one given
/// changes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrayPatch {
    /// Whether the icon shows (`Settings::tray_visible`).
    pub visible: Option<bool>,
    pub icon: Option<TrayIcon>,
    pub metric: Option<TrayMetric>,
    pub card: Option<bool>,
    pub card_hints: Option<bool>,
    pub menu: Option<TrayMenu>,
}

pub use argus_core::monitors::{
    Align, BarGraph, BarPlate, ColorMode, DEFAULT_CORNER, DEFAULT_LABEL_COLOR, DEFAULT_TILES_WIDTH,
    DEFAULT_VALUE_COLOR, DESK_ZOOM, Decimals, Density, DeskArrange, DeskColorMode, DeskColumns,
    DeskGraph, DeskGrouping, DeskLayout, DeskPairs, DeskStyle, DesktopLook, DesktopMonitor, Gap,
    Gaps, LIMIT_HOLDS, Limit, MAX_AVERAGE, MAX_CORNER, MAX_LOOK_NAME, MAX_LOOKS, MAX_TASKBAR_NAME,
    MAX_TASKBAR_OFFSET, MONITOR_OPACITIES, Metric, MonitorGroup, Rate, Reading, SavedLook,
    Separator, TASKBAR_FONT_WEIGHTS, TILES_WIDTH, TaskbarLook, TaskbarMonitor, TaskbarOffsets,
    TaskbarPlace, TaskbarSize, TaskbarStyle, Thresholds, ValueFormat, desk_name_of, font_family,
    lenient_metrics, lenient_monitor, lenient_order, look_name, normalize_hex_color, own_of,
    parse_hex_color, taskbar_name, taskbar_names, taskbar_swapped,
};

/// Which releases count as updates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum UpdateChannel {
    #[default]
    Stable,
    /// Prereleases as well as stable releases.
    Beta,
}

/// Which release sources the updater may contact.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum UpdateRoute {
    /// Prefer recent first-party successes, then fall back to proxies.
    #[default]
    Auto,
    Direct,
    /// Only the Argus mirror, including manifests and release notes.
    Official,
    /// Only the chosen proxy.
    Proxy,
}

impl UpdateRoute {
    pub fn uses_proxy(self) -> bool {
        matches!(self, Self::Auto | Self::Proxy)
    }
}

#[test]
fn update_route_persists_the_mirror_and_keeps_existing_choices() {
    for (name, route) in [
        ("auto", UpdateRoute::Auto),
        ("direct", UpdateRoute::Direct),
        ("proxy", UpdateRoute::Proxy),
        ("official", UpdateRoute::Official),
    ] {
        let parsed: Settings =
            serde_json::from_value(serde_json::json!({"updateRoute":name})).unwrap();
        assert_eq!(parsed.update_route, route);
        assert_eq!(serde_json::to_value(route).unwrap(), name);
    }
    assert_eq!(UpdateRoute::default(), UpdateRoute::Auto);
}

/// Groups of settings in it (the monitors, what history records) are saved
/// without their defaults too: their structs read a missing field as its
/// default (`#[serde(default)]`).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    pub language: Language,
    /// The language plugin whose texts stand in front of `language`'s, by
    /// its id. What is not in this field or cannot be used leaves
    /// `language`.
    #[serde(deserialize_with = "lenient_monitor")]
    pub language_plugin: Option<String>,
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
    /// Whether the tray icon shows. Off, Argus still runs in the
    /// background; its hover card, quick panel, menu and Windows
    /// notifications go with the icon.
    pub tray_visible: bool,
    /// What the tray icon shows.
    pub tray_icon: TrayIcon,
    /// The selected reading is kept even while the app icon is shown.
    pub tray_metric: TrayMetric,
    /// Hovering the tray icon shows a card of live readings; off, the
    /// system tooltip shows them.
    pub tray_card: bool,
    /// Show the click and right-click hints at the bottom of the hover card.
    pub tray_card_hints: bool,
    /// What a right click on the tray icon opens.
    pub tray_menu: TrayMenu,
    /// How often to sample while the window is minimized, ms; one of
    /// `BACKGROUND_INTERVALS`.
    pub minimized_interval: u64,
    /// How often to sample while Argus is in the tray, ms.
    pub tray_interval: u64,
    #[serde(deserialize_with = "lenient_monitor")]
    pub desktop_monitor: DesktopMonitor,
    #[serde(
        deserialize_with = "read_taskbar_monitor",
        serialize_with = "write_taskbar_monitor"
    )]
    pub taskbar_monitor: TaskbarMonitor,
    /// When the readings of the monitors and the tray icon count as high or
    /// critical; only the limits changed from the built-in ones.
    #[serde(deserialize_with = "lenient_monitor")]
    pub thresholds: Thresholds,
    /// Global shortcut that shows/hides the window, e.g. `Ctrl+Alt+Escape`
    /// (see hotkey.rs); empty disables it.
    #[serde(deserialize_with = "lenient_hotkey")]
    pub hotkey: String,
    /// Whether `hotkey` is registered; turning it off keeps the combination.
    pub hotkey_enabled: bool,
    /// The priorities, efficiency mode and cores programs get as they start.
    #[serde(default, deserialize_with = "argus_core::rules::read_rules")]
    pub rules: Vec<ProcessRule>,
    /// None before the first split. False preserves both inactive lists.
    pub separate_power_rules: Option<bool>,
    /// Record history for the history page.
    pub history: bool,
    /// Keep recording while the console display is off on AC power.
    pub history_screen_off_on_ac: bool,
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
    /// A reminder only. Never authorizes setup, replacement or sampling.
    pub sensor_setup_pending: bool,
    /// Answer AI clients' read-only questions (`argus --mcp`) over the
    /// user's local pipe; off, the pipe does not exist.
    pub ai_access: bool,
    /// Which scope of AI access the user agreed to
    /// (`automation::SCOPE`); an earlier one answers nothing until they
    /// agree again. 0 in the files of versions before there were scopes.
    pub ai_access_scope: u32,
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
            language_plugin: None,
            theme: Theme::default(),
            onboarding: 0,
            seen_version: String::new(),
            close_to_tray: true,
            tray_visible: true,
            tray_icon: TrayIcon::default(),
            tray_metric: TrayMetric::default(),
            tray_card: true,
            tray_card_hints: true,
            tray_menu: TrayMenu::default(),
            minimized_interval: DEFAULT_BACKGROUND_INTERVAL,
            tray_interval: DEFAULT_BACKGROUND_INTERVAL,
            desktop_monitor: DesktopMonitor::default(),
            taskbar_monitor: TaskbarMonitor::default(),
            thresholds: Thresholds::default(),
            hotkey: DEFAULT_HOTKEY.into(),
            hotkey_enabled: true,
            rules: Vec::new(),
            separate_power_rules: None,
            history: true,
            history_screen_off_on_ac: false,
            history_keep_days: HistoryLimit::default().days,
            history_keep_bytes: HistoryLimit::default().bytes,
            history_detail: HistoryDetail::default(),
            history_dir: None,
            history_record: RecordGroups::default(),
            history_processes: Recording::default().processes,
            kernel_sensors: false,
            sensor_setup_pending: false,
            ai_access: false,
            ai_access_scope: 0,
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

fn read_taskbar_monitor<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<TaskbarMonitor, D::Error> {
    let mut raw = serde_json::Value::deserialize(d)?;
    // Earlier versions kept this choice even while another style was selected.
    if raw.get("valueColorMode").is_none() && raw["colored"].as_bool() == Some(true) {
        raw["valueColorMode"] = "colored".into();
    }
    Ok(serde_json::from_value(raw).unwrap_or_default())
}

fn write_taskbar_monitor<S: serde::Serializer>(
    monitor: &TaskbarMonitor,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    let mut raw = serde_json::to_value(monitor).map_err(serde::ser::Error::custom)?;
    raw["colored"] = (monitor.value_color_mode == argus_core::monitors::ColorMode::Colored).into();
    raw.serialize(serializer)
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
    screen_off_on_ac: Option<bool>,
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
    npus: Option<bool>,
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
        if let Some(enabled) = self.screen_off_on_ac {
            s.history_screen_off_on_ac = enabled;
        }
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
            if let Some(on) = p.npus {
                s.history_record.npus = on;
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
    pub fn uses_power_rules(&self) -> bool {
        self.separate_power_rules.unwrap_or_else(|| {
            self.rules
                .iter()
                .any(|rule| rule.schedule.power != argus_core::rules::RulePower::Normal)
        })
    }
    pub fn set_power_rules(&mut self, separate: bool) {
        if separate && self.separate_power_rules.is_none() && !self.uses_power_rules() {
            argus_core::rules::split_rules(&mut self.rules);
        }
        self.separate_power_rules = Some(separate);
    }
    pub fn active_rules(&self) -> Vec<ProcessRule> {
        let separate = self.uses_power_rules();
        self.rules
            .iter()
            .filter(|rule| {
                (rule.schedule.power != argus_core::rules::RulePower::Normal) == separate
            })
            .cloned()
            .collect()
    }

    /// AI access is on, by an agreement to an earlier scope: clients are
    /// answered again once the user agrees to the current one.
    pub fn ai_access_unconfirmed(&self) -> bool {
        self.ai_access && self.ai_access_scope < crate::automation::SCOPE
    }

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
    pub(super) fn migrate(&mut self) {
        if self.separate_power_rules.is_none() && self.uses_power_rules() {
            self.separate_power_rules = Some(true);
        }
        if !matches!(self.history_processes, 0 | 20 | 40) {
            self.history_processes = 20;
        }
        if self.history_dir.as_ref().is_some_and(|p| !p.is_absolute()) {
            self.history_dir = None;
        }
        if self.hotkey.trim().is_empty() {
            self.hotkey = DEFAULT_HOTKEY.into();
        }
        // Chosen from the list of 0.9.2 or earlier, which no longer has it.
        if self.update_proxy == crate::config::RETIRED_PROXY {
            self.update_proxy = crate::config::PROXY_PRESETS[0].into();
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
        self.desktop_monitor.sanitize();
        if !MONITOR_OPACITIES.contains(&self.taskbar_monitor.opacity) {
            self.taskbar_monitor.opacity = 100;
        }
        self.taskbar_monitor.rows = self.taskbar_monitor.rows.clamp(1, 2);
        self.taskbar_monitor.format = self.taskbar_monitor.format.sanitized();
        self.taskbar_monitor.names = taskbar_names(&self.taskbar_monitor.names);
        self.taskbar_monitor.swapped = taskbar_swapped(&self.taskbar_monitor.swapped);
        let metrics = std::mem::take(&mut self.taskbar_monitor.metrics);
        self.taskbar_monitor.set_metrics(metrics);
        self.taskbar_monitor.sanitize();
        let norm_or =
            |s: &str, fallback: &str| normalize_hex_color(s).unwrap_or_else(|| fallback.to_owned());
        self.desktop_monitor.value_color =
            norm_or(&self.desktop_monitor.value_color, DEFAULT_VALUE_COLOR);
        self.taskbar_monitor.font = font_family(&self.taskbar_monitor.font).unwrap_or_default();
        self.taskbar_monitor.label_color =
            norm_or(&self.taskbar_monitor.label_color, DEFAULT_LABEL_COLOR);
        self.taskbar_monitor.value_color =
            norm_or(&self.taskbar_monitor.value_color, DEFAULT_VALUE_COLOR);
        if !TASKBAR_FONT_WEIGHTS.contains(&self.taskbar_monitor.font_weight) {
            self.taskbar_monitor.font_weight = 0;
        }
        // A hand edit to a limit: values that cannot be used, holds on offer
        // nowhere.
        self.thresholds = std::mem::take(&mut self.thresholds).sanitized();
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_and_separate_rules_remain_independent_after_reload() {
        let mut s = Settings::default();
        s.rules.push(ProcessRule {
            id: "shared".into(),
            name: "vlc.exe".into(),
            enabled: true,
            ..Default::default()
        });
        assert!(!s.uses_power_rules());
        s.set_power_rules(true);
        assert_eq!(s.active_rules().len(), 2);
        s.rules[1].enabled = false;
        s.set_power_rules(false);
        assert!(s.active_rules()[0].enabled);
        let mut s: Settings = serde_json::from_value(serde_json::to_value(&s).unwrap()).unwrap();
        assert!(!s.uses_power_rules());
        s.set_power_rules(true);
        assert_eq!(s.active_rules().len(), 2);
        assert!(!s.active_rules()[0].enabled);
        assert!(s.active_rules()[1].enabled);
    }

    #[test]
    fn failed_save_does_not_enable_kernel_sensors_in_memory() {
        let directory = scratch();
        let store = SettingsStore::holding(directory.clone(), Settings::default());
        assert!(
            store
                .update(|settings| settings.kernel_sensors = true)
                .is_err()
        );
        assert!(!store.get().kernel_sensors);
        std::fs::remove_dir(directory).unwrap();
    }

    #[test]
    fn a_read_does_not_wait_for_a_save_in_progress() {
        use std::sync::{Arc, mpsc};
        let directory = scratch();
        let store = Arc::new(SettingsStore::load(directory.join("settings.json")));
        let (entered, has_entered) = mpsc::channel();
        let (release, gate) = mpsc::channel::<()>();
        // Stands for the time the file takes to reach the disk.
        let saver = std::thread::spawn({
            let store = store.clone();
            move || {
                store.update(|settings| {
                    settings.onboarding = 7;
                    entered.send(()).unwrap();
                    gate.recv().unwrap();
                })
            }
        });
        has_entered.recv_timeout(Duration::from_secs(5)).unwrap();

        let (read, seen) = mpsc::channel();
        std::thread::spawn({
            let store = store.clone();
            move || read.send(store.get().onboarding).unwrap()
        });
        // What was saved last, at once: the change shows when it is on disk.
        assert_eq!(seen.recv_timeout(Duration::from_secs(5)), Ok(0));

        release.send(()).unwrap();
        assert_eq!(saver.join().unwrap().unwrap().onboarding, 7);
        assert_eq!(store.get().onboarding, 7);
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn changes_made_at_once_all_last() {
        use std::sync::Arc;
        let directory = scratch();
        let path = directory.join("settings.json");
        let store = Arc::new(SettingsStore::load(path.clone()));
        let changes: Vec<_> = (0..8)
            .map(|n| {
                let store = store.clone();
                std::thread::spawn(move || {
                    if n % 2 == 0 {
                        store.update(|settings| settings.onboarding += 1).unwrap();
                    } else {
                        store.amend(|settings| settings.onboarding += 1);
                    }
                })
            })
            .collect();
        for change in changes {
            change.join().unwrap();
        }
        assert_eq!(store.get().onboarding, 8);
        // What was only changed in memory reaches the file with the next save.
        store.update(|settings| settings.whats_new = false).unwrap();
        assert_eq!(SettingsStore::load(path).get().onboarding, 8);
        std::fs::remove_dir_all(directory).unwrap();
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
        assert!(settings.tray_visible);
        assert_eq!(settings.tray_icon, TrayIcon::Logo);
        assert_eq!(settings.tray_metric, TrayMetric::Cpu);
        assert!(settings.tray_card);
        assert!(settings.tray_card_hints);
        assert_eq!(settings.tray_menu, TrayMenu::Panel);
        let hidden = Settings {
            tray_visible: false,
            ..Settings::default()
        };
        let read: Settings =
            serde_json::from_str(&serde_json::to_string(&hidden).unwrap()).unwrap();
        assert!(!read.tray_visible);
        // Names from a newer version keep the other settings.
        let settings: Settings = serde_json::from_str(
            r#"{"trayIcon":"sparkline","trayMetric":"power","trayMenu":"wheel","closeToTray":false}"#,
        )
        .unwrap();
        assert_eq!(settings.tray_icon, TrayIcon::Logo);
        assert_eq!(settings.tray_metric, TrayMetric::Cpu);
        assert_eq!(settings.tray_menu, TrayMenu::Panel);
        assert!(!settings.close_to_tray);
        for metric in TrayMetric::ALL {
            let settings = Settings {
                tray_metric: metric,
                ..Default::default()
            };
            let written = serde_json::to_value(&settings).unwrap();
            assert_eq!(written["trayMetric"], metric.metric().name());
            assert_eq!(
                serde_json::from_value::<Settings>(written)
                    .unwrap()
                    .tray_metric,
                metric
            );
        }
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
                    tray_card_hints: false,
                    tray_menu: menu,
                    ..Settings::default()
                };
                let read: Settings =
                    serde_json::from_str(&serde_json::to_string(&saved).unwrap()).unwrap();
                assert_eq!(
                    (
                        read.tray_icon,
                        read.tray_card,
                        read.tray_card_hints,
                        read.tray_menu
                    ),
                    (icon, false, false, menu)
                );
            }
        }
    }

    #[test]
    fn a_monitors_density_goes_over_the_gaps_set_by_hand() {
        // Compact as versions before the loose spacing saved it.
        let mut settings: Settings =
            serde_json::from_str(r#"{"taskbarMonitor":{"compactLayout":true}}"#).unwrap();
        assert_eq!(settings.taskbar_monitor.density(), Density::Compact);
        let gap = |gap: Gap, width| Some(Box::new([(gap.name().to_owned(), width)].into()));
        let mut patch = TaskbarMonitorPatch::default();
        for newer in [
            TaskbarMonitorPatch {
                gaps: gap(Gap::Groups, Some(20)),
                ..Default::default()
            },
            TaskbarMonitorPatch {
                density: Some(Density::Loose),
                ..Default::default()
            },
            TaskbarMonitorPatch {
                gaps: gap(Gap::Unit, Some(60)),
                align: Some(Align::Center),
                separator: Some(Separator::Line),
                ..Default::default()
            },
        ] {
            patch.merge(newer);
        }
        patch.apply(&mut settings.taskbar_monitor);
        let monitor = &settings.taskbar_monitor;
        assert_eq!(monitor.density(), Density::Loose);
        assert_eq!(monitor.gaps.get(Gap::Groups), None);
        assert_eq!(monitor.gaps.get(Gap::Unit), Some(*Gap::Unit.range().end()));
        assert_eq!(monitor.align, Align::Center);
        assert_eq!(monitor.separator, Separator::Line);

        let mut patch = DesktopMonitorPatch {
            density: Some(Density::Compact),
            gaps: gap(Gap::Inside, Some(16)),
            ..Default::default()
        };
        patch.merge(DesktopMonitorPatch {
            gaps: Some(Box::new(
                [("edge".to_owned(), Some(0)), ("newer".to_owned(), Some(1))].into(),
            )),
            ..Default::default()
        });
        patch.apply(&mut settings.desktop_monitor);
        assert_eq!(settings.desktop_monitor.density, Density::Compact);
        let saved = serde_json::to_value(&settings).unwrap();
        assert_eq!(
            saved["desktopMonitor"]["gaps"],
            serde_json::json!({ "edge": 0, "inside": 16 })
        );
        let mut restored: Settings = serde_json::from_value(saved).unwrap();
        assert_eq!(restored.taskbar_monitor, settings.taskbar_monitor);
        assert_eq!(restored.desktop_monitor, settings.desktop_monitor);
        // A gap put back follows the density again; the others stay.
        DesktopMonitorPatch {
            gaps: gap(Gap::Edge, None),
            ..Default::default()
        }
        .apply(&mut restored.desktop_monitor);
        assert_eq!(restored.desktop_monitor.gaps.get(Gap::Edge), None);
        assert_eq!(restored.desktop_monitor.gaps.get(Gap::Inside), Some(16));
    }

    #[test]
    fn taskbar_compact_layout_is_independent_of_format_and_text_size() {
        let mut settings: Settings =
            serde_json::from_str(r#"{"taskbarMonitor":{"size":"large","format":{"brief":true}}}"#)
                .unwrap();
        let monitor = &mut settings.taskbar_monitor;
        assert!(!monitor.compact_layout);
        let format = monitor.format;
        let mut patch = TaskbarMonitorPatch::default();
        patch.merge(TaskbarMonitorPatch {
            density: Some(Density::Compact),
            ..Default::default()
        });
        patch.merge(TaskbarMonitorPatch {
            rows: Some(1),
            ..Default::default()
        });
        patch.apply(monitor);
        assert!(monitor.compact_layout);
        assert_eq!(monitor.size, TaskbarSize::Large);
        assert_eq!(monitor.format, format);
        let saved = serde_json::to_value(&settings).unwrap();
        assert_eq!(saved["taskbarMonitor"]["compactLayout"], true);
        let restored: Settings = serde_json::from_value(saved).unwrap();
        assert_eq!(restored.taskbar_monitor, settings.taskbar_monitor);
    }

    #[test]
    fn taskbar_font_weight_defaults_and_accepts_partial_updates() {
        let mut settings: Settings =
            serde_json::from_str(r#"{"taskbarMonitor":{"fontWeight":350}}"#).unwrap();
        settings.migrate();
        assert_eq!(settings.taskbar_monitor.font_weight, 0);

        let mut patch = TaskbarMonitorPatch {
            font_weight: Some(700),
            ..Default::default()
        };
        assert!(patch.valid());
        patch.merge(TaskbarMonitorPatch {
            rows: Some(1),
            ..Default::default()
        });
        patch.apply(&mut settings.taskbar_monitor);
        assert_eq!(settings.taskbar_monitor.font_weight, 700);
        assert_eq!(settings.taskbar_monitor.rows, 1);

        let invalid = TaskbarMonitorPatch {
            font_weight: Some(350),
            ..Default::default()
        };
        assert!(!invalid.valid());

        TaskbarMonitorPatch {
            font_weight: Some(0),
            ..Default::default()
        }
        .apply(&mut settings.taskbar_monitor);
        assert_eq!(settings.taskbar_monitor.font_weight, 0);
    }

    #[test]
    fn legacy_colored_only_sets_a_missing_value_mode() {
        for (input, expected) in [
            (r#"{"colored":false}"#, ColorMode::Monochrome),
            (r#"{"colored":true}"#, ColorMode::Colored),
            (
                r#"{"style":"curves","colored":true,"valueColorMode":"monochrome"}"#,
                ColorMode::Monochrome,
            ),
            (
                r#"{"colored":true,"valueColorMode":"system"}"#,
                ColorMode::Monochrome,
            ),
            (
                r#"{"colored":true,"valueColorMode":"custom"}"#,
                ColorMode::Custom,
            ),
        ] {
            let settings: Settings =
                serde_json::from_str(&format!(r#"{{"taskbarMonitor":{input}}}"#)).unwrap();
            let monitor = settings.taskbar_monitor;
            assert_eq!(monitor.value_color_mode, expected);
            assert!(
                serde_json::to_value(monitor)
                    .unwrap()
                    .get("colored")
                    .is_none()
            );
        }
    }

    #[test]
    fn legacy_color_survives_an_unrelated_save_and_return_to_labels() {
        for style in ["labels", "curves", "capsules", "figures"] {
            let mut settings: Settings = serde_json::from_value(serde_json::json!({
                "taskbarMonitor": {"style": style, "colored": true}
            }))
            .unwrap();
            settings.migrate();
            settings.close_to_tray = !settings.close_to_tray;
            let mut restored: Settings =
                serde_json::from_slice(&saved(&settings).unwrap()).unwrap();
            TaskbarMonitorPatch {
                style: Some(TaskbarStyle::Labels),
                ..Default::default()
            }
            .apply(&mut restored.taskbar_monitor);
            assert_eq!(
                restored.taskbar_monitor.value_color_mode,
                ColorMode::Colored,
                "{style}"
            );
        }
    }

    #[test]
    fn saved_color_keeps_the_old_version_setting() {
        for (mode, old_colored) in [
            (ColorMode::Monochrome, false),
            (ColorMode::Colored, true),
            (ColorMode::Custom, false),
        ] {
            let mut settings = Settings::default();
            settings.taskbar_monitor.value_color_mode = mode;
            let saved = serde_json::to_value(&settings).unwrap();
            assert_eq!(saved["taskbarMonitor"]["colored"], old_colored);
            let read: Settings = serde_json::from_value(saved).unwrap();
            assert_eq!(read.taskbar_monitor.value_color_mode, mode);
            let stored: serde_json::Value =
                serde_json::from_slice(&super::store::saved(&settings).unwrap()).unwrap();
            assert_eq!(
                stored["taskbarMonitor"]["colored"]
                    .as_bool()
                    .unwrap_or(false),
                old_colored
            );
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
        // none chosen; the rest of the monitor stays.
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
        assert_eq!(newer.taskbar_monitor.place, None);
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
        assert_eq!(sized.taskbar_monitor.label_color_mode, ColorMode::Colored);
        assert_eq!(sized.taskbar_monitor.value_color_mode, ColorMode::Colored);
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
        sparse.taskbar_monitor.value_color_mode = ColorMode::Colored;
        sparse.taskbar_monitor.opacity = 60;
        sparse.taskbar_monitor.format.average = 3;
        sparse
            .taskbar_monitor
            .names
            .insert("cpuTemperature".into(), "CPU 温度".into());
        sparse.taskbar_monitor.swapped.insert("network".into());
        let written: serde_json::Value = serde_json::from_slice(&saved(&sparse).unwrap()).unwrap();
        assert_eq!(
            written["taskbarMonitor"]["format"],
            serde_json::json!({ "average": 3 })
        );
        assert_eq!(
            written["taskbarMonitor"]["names"],
            serde_json::json!({ "cpuTemperature": "CPU 温度" })
        );
        assert_eq!(
            written["taskbarMonitor"]["swapped"],
            serde_json::json!(["network"])
        );
        let usual =
            serde_json::from_slice::<serde_json::Value>(&saved(&Settings::default()).unwrap())
                .unwrap();
        assert!(usual.pointer("/taskbarMonitor/names").is_none());
        assert!(usual.pointer("/taskbarMonitor/swapped").is_none());
        let restored: Settings = serde_json::from_slice(&saved(&sparse).unwrap()).unwrap();
        assert_eq!(restored.taskbar_monitor, sparse.taskbar_monitor);
        // Everything round-trips.
        let gaps = |widths: [(Gap, u8); 2]| {
            let mut gaps = Gaps::default();
            for (gap, width) in widths {
                gaps.set(gap, Some(width));
            }
            gaps
        };
        let sensor =
            Reading::parse("diskTemperature@disk:nvme|Samsung SSD 990 PRO 2TB|2000398934016#1")
                .unwrap();
        let temperatures = vec![Reading::from(Metric::GpuTemperature), sensor];
        let saved = Settings {
            desktop_monitor: DesktopMonitor {
                enabled: true,
                metrics: Metric::ALL.map(Reading::from).to_vec(),
                order: vec![Metric::Disk, Metric::DiskTemperature, Metric::Cpu],
                groups: vec![MonitorGroup::new(
                    "2:cpu",
                    Metric::ALL.map(Reading::from).to_vec(),
                )],
                layout: DeskLayout::Strip,
                style: DeskStyle::Curves,
                grouping: DeskGrouping::Stripes,
                plate: DeskGrouping::Plain,
                corner: 10,
                align: Align::Right,
                aligns: [("memory".into(), Align::Center)].into(),
                topmost: false,
                locked: true,
                click_through: true,
                card: false,
                value_color_mode: DeskColorMode::Custom,
                value_color: "#46CFF4".into(),
                opacity: 70,
                background: 45,
                zoom: 120,
                tiles_width: 500,
                columns: DeskColumns::Double,
                pairs: DeskPairs::Beside,
                density: Density::Loose,
                gaps: gaps([(Gap::Edge, 0), (Gap::Inside, 16)]),
                graph: DeskGraph::Bar,
                graphs: [("memory".into(), DeskGraph::None)].into(),
                drawn: [("gpu".into(), DeskGraph::Ring)].into(),
                arrange: DeskArrange::Side,
                arranges: [("2:cpu".into(), DeskArrange::Lines)].into(),
                wide: ["cpu".into()].into(),
                titles: [("network".into(), "宽带".into())].into(),
                names: [("+network".into(), "发".into())].into(),
                swapped: ["network".into()].into(),
                tones: [("in:network".into(), "#4FD18B".into())].into(),
                unitless: ["cpu".into()].into(),
                raised: [("cpuPower".into(), true), ("cpuTemperature".into(), false)].into(),
                font: "Contoso Sans".into(),
                format: ValueFormat {
                    decimals: Decimals::Even,
                    ..ValueFormat::default()
                },
                looks: vec![SavedLook {
                    name: "夜间".into(),
                    look: DesktopLook::plain(DeskStyle::Tiles, DeskLayout::Panel),
                }],
                position: Some([10, 20]),
            },
            taskbar_monitor: TaskbarMonitor {
                enabled: true,
                metrics: temperatures.clone(),
                order: vec![Metric::Network, Metric::Memory],
                groups: vec![MonitorGroup::new("gpu", temperatures)],
                place: Some(TaskbarPlace::Start),
                offsets: TaskbarOffsets {
                    tray: 24,
                    start: 112,
                },
                style: TaskbarStyle::Curves,
                graph: Some(BarGraph::Bar),
                plate: Some(BarPlate::None),
                graphs: [("gpuTemperature".into(), BarGraph::Curve)].into(),
                plates: [("gpu".into(), BarPlate::Capsule)].into(),
                aligns: [("gpu".into(), Align::Right)].into(),
                tones: [("gpuTemperature".into(), "#46CFF4".into())].into(),
                unitless: ["gpuTemperature".into()].into(),
                looks: vec![SavedLook {
                    name: "夜间".into(),
                    look: TaskbarLook::plain(TaskbarStyle::Figures),
                }],
                size: TaskbarSize::Large,
                rows: 1,
                compact_layout: false,
                loose_layout: true,
                gaps: gaps([(Gap::Groups, 20), (Gap::Unit, 0)]),
                align: Align::Center,
                separator: Separator::Dot,
                label_color_mode: ColorMode::Custom,
                label_color: "#111111".into(),
                value_color_mode: ColorMode::Custom,
                value_color: "#4FD18B".into(),
                opacity: 70,
                card: false,
                display: r"\\?\DISPLAY#ACM0001#5&1&UID4353#{e6f07b5f-ee97-4a90-b076-33f57bf4eaa7}"
                    .into(),
                format: ValueFormat {
                    brief: true,
                    megabytes: true,
                    decimals: Decimals::None,
                    bare: true,
                    average: 2,
                },
                names: std::collections::BTreeMap::from([("gpuTemperature".into(), "显卡".into())]),
                swapped: std::collections::BTreeSet::from(["disk".into()]),
                font: "Contoso Sans".into(),
                font_weight: 700,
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
    fn a_retired_proxy_gives_way_to_the_default_and_others_stay() {
        let mut settings: Settings = serde_json::from_value(serde_json::json!({
            "updateRoute": "proxy", "updateProxy": crate::config::RETIRED_PROXY,
        }))
        .unwrap();
        settings.migrate();
        assert_eq!(settings.update_proxy, crate::config::PROXY_PRESETS[0]);
        assert_eq!(settings.update_route, UpdateRoute::Proxy);
        for kept in [crate::config::PROXY_PRESETS[1], "https://example.org/"] {
            settings.update_proxy = kept.into();
            settings.migrate();
            assert_eq!(settings.update_proxy, kept);
        }
        assert!(!crate::config::PROXY_PRESETS.contains(&crate::config::RETIRED_PROXY));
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
    fn what_changed_defaults_to_on_and_keeps_the_saved_choice_and_version() {
        let defaults: Settings =
            serde_json::from_str(r#"{"closeToTray": true, "onboarding": 1}"#).unwrap();
        assert!(defaults.whats_new);
        assert_eq!(defaults.seen_version, "");
        let saved: Settings =
            serde_json::from_str(r#"{"whatsNew": false, "seenVersion": "0.8.0"}"#).unwrap();
        assert!(!saved.whats_new);
        assert_eq!(saved.seen_version, "0.8.0");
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
        assert!(!old.history_screen_off_on_ac);
        assert_eq!(old.history_keep_days, Some(30));
        assert_eq!(old.history_keep_bytes, Some(2_u64 << 30));
        assert_eq!(old.history_detail, HistoryDetail::Minute7);
        assert_eq!(old.history_processes, 20);
        assert_eq!(old.history_record, RecordGroups::default());
        assert!(old.history_dir.is_none());
        for json in [
            r#"{"keepDays":null,"detail":"full","record":{"sensors":false},"processes":40,"screenOffOnAc":true}"#,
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
        assert!(again.history_screen_off_on_ac && !again.history);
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
            value_color_mode: Some(ColorMode::Colored),
            ..Default::default()
        });
        let mut tb_state = TaskbarMonitor::default();
        taskbar.apply(&mut tb_state);
        assert!(tb_state.enabled && tb_state.rows == 2);
        assert_eq!(tb_state.value_color_mode, ColorMode::Colored);
        // Names replace those saved, cut as kept.
        tb_state.names.insert("memory".into(), "RAM".into());
        TaskbarMonitorPatch {
            names: Some([("cpu".to_owned(), " 处理器 ".to_owned())].into()),
            ..Default::default()
        }
        .apply(&mut tb_state);
        assert_eq!(
            tb_state.names,
            [("cpu".to_owned(), "处理器".to_owned())].into()
        );
        // Swapped pairs replace those saved, single values left out.
        tb_state.swapped.insert("disk".into());
        TaskbarMonitorPatch {
            swapped: Some(["network".to_owned(), "memory".to_owned()].into()),
            ..Default::default()
        }
        .apply(&mut tb_state);
        assert_eq!(tb_state.swapped, ["network".to_owned()].into());
        // Changed one by one: a reading renamed, another given back its
        // usual name, a pair turned back and another the other way up.
        tb_state.names.insert("memory".into(), "RAM".into());
        let mut one_by_one = TaskbarMonitorPatch {
            rename: Some([("cpu".to_owned(), Some(" CPU ".to_owned()))].into()),
            swap: Some([("network".to_owned(), false)].into()),
            ..Default::default()
        };
        one_by_one.merge(TaskbarMonitorPatch {
            rename: Some([("memory".to_owned(), None)].into()),
            swap: Some([("disk".to_owned(), true), ("cpu".to_owned(), true)].into()),
            ..Default::default()
        });
        one_by_one.apply(&mut tb_state);
        assert_eq!(
            tb_state.names,
            [("cpu".to_owned(), "CPU".to_owned())].into()
        );
        assert_eq!(tb_state.swapped, ["disk".to_owned()].into());
        // A font by its trimmed name; an empty one is the default again.
        let font = |name: &str, state: &mut TaskbarMonitor| {
            TaskbarMonitorPatch {
                font: Some(name.to_owned()),
                ..Default::default()
            }
            .apply(state)
        };
        font(" Contoso Sans ", &mut tb_state);
        assert_eq!(tb_state.font, "Contoso Sans");
        font("", &mut tb_state);
        assert_eq!(tb_state.font, "");
    }

    #[test]
    fn a_taskbar_place_is_saved_once_chosen_whichever_it_is() {
        // None chosen: nothing saved, so the monitor goes by its taskbar.
        let mut settings = Settings::default();
        assert_eq!(settings.taskbar_monitor.place, None);
        let file: serde_json::Value = serde_json::from_slice(&saved(&settings).unwrap()).unwrap();
        assert!(file.get("taskbarMonitor").is_none());
        // Either place chosen is saved, and stays the one chosen.
        for (place, name) in [(TaskbarPlace::Tray, "tray"), (TaskbarPlace::Start, "start")] {
            let patch = TaskbarMonitorPatch {
                place: Some(place),
                ..Default::default()
            };
            patch.apply(&mut settings.taskbar_monitor);
            let file = saved(&settings).unwrap();
            let value: serde_json::Value = serde_json::from_slice(&file).unwrap();
            assert_eq!(value["taskbarMonitor"], serde_json::json!({"place": name}));
            let read: Settings = serde_json::from_slice(&file).unwrap();
            assert_eq!(read.taskbar_monitor.place, Some(place));
        }
    }

    #[test]
    fn taskbar_offsets_change_one_side_at_a_time_and_save_only_when_set() {
        let mut state = TaskbarMonitor::default();
        let mut patch = TaskbarMonitorPatch::offset(TaskbarPlace::Start, 112);
        patch.merge(TaskbarMonitorPatch::offset(TaskbarPlace::Tray, 24));
        patch.apply(&mut state);
        assert_eq!((state.offsets.start, state.offsets.tray), (112, 24));
        // One side changed keeps the other; past the most, the most.
        TaskbarMonitorPatch::offset(TaskbarPlace::Tray, u16::MAX).apply(&mut state);
        assert_eq!(state.offsets.start, 112);
        assert_eq!(state.offsets.of(TaskbarPlace::Tray), MAX_TASKBAR_OFFSET);
        // Saved, only the side set shows; none set, nothing does.
        let mut settings = Settings::default();
        settings.taskbar_monitor.offsets = TaskbarOffsets::default().with(TaskbarPlace::Tray, 24);
        let file: serde_json::Value = serde_json::from_slice(&saved(&settings).unwrap()).unwrap();
        assert_eq!(
            file["taskbarMonitor"],
            serde_json::json!({"offsets": {"tray": 24}})
        );
        settings.taskbar_monitor.offsets = TaskbarOffsets::default();
        let file: serde_json::Value = serde_json::from_slice(&saved(&settings).unwrap()).unwrap();
        assert!(file.get("taskbarMonitor").is_none());
        // Offsets that do not read are none, the rest kept.
        let read: TaskbarMonitor =
            serde_json::from_str(r#"{"offsets": {"tray": -5}, "rows": 1}"#).unwrap();
        assert_eq!((read.offsets, read.rows), (TaskbarOffsets::default(), 1));
    }

    #[test]
    fn threshold_patches_set_put_back_and_reset_limits() {
        let hot = Limit {
            high: Some(85.),
            critical: Some(95.),
            hold: 5,
            ..Default::default()
        };
        let mut patch = ThresholdsPatch {
            limits: [("cpuTemperature".to_owned(), Some(hot))].into(),
            ..Default::default()
        };
        assert!(patch.valid());
        patch.merge(ThresholdsPatch {
            limits: [
                ("memory".to_owned(), Some(Limit::default())),
                ("network".to_owned(), None),
            ]
            .into(),
            ..Default::default()
        });
        let mut thresholds = Thresholds::default();
        thresholds.0.insert(
            "network".into(),
            Limit {
                high: Some(5e6),
                ..Default::default()
            },
        );
        patch.apply(&mut thresholds);
        // The built-in limits are not kept as if set.
        assert_eq!(thresholds.0.keys().collect::<Vec<_>>(), ["cpuTemperature"]);
        assert_eq!(thresholds.limit(Metric::CpuTemperature), hot);

        let mut reset = ThresholdsPatch {
            limits: [("gpu".to_owned(), Some(hot))].into(),
            ..Default::default()
        };
        reset.merge(ThresholdsPatch {
            reset: true,
            ..Default::default()
        });
        reset.apply(&mut thresholds);
        assert!(thresholds.0.is_empty());

        for wrong in [
            ThresholdsPatch {
                limits: [("uptime".to_owned(), Some(hot))].into(),
                ..Default::default()
            },
            ThresholdsPatch {
                limits: [("cpu".to_owned(), Some(Limit { hold: 4, ..hot }))].into(),
                ..Default::default()
            },
            ThresholdsPatch {
                limits: [(
                    "cpu".to_owned(),
                    Some(Limit {
                        high: Some(f64::NAN),
                        ..hot
                    }),
                )]
                .into(),
                ..Default::default()
            },
        ] {
            assert!(!wrong.valid(), "{wrong:?}");
        }
    }

    #[test]
    fn settings_save_keeps_valid_limits_even_when_unsupported() {
        let dir = scratch();
        let path = dir.join("settings.json");
        std::fs::write(
            &path,
            r#"{"thresholds": {"cpu": {"high": 90, "hold": 6}, "gpu": {"high": "hot"}}}"#,
        )
        .unwrap();
        // One limit that does not read drops the group, as with the monitors.
        assert!(
            SettingsStore::load(path.clone())
                .get()
                .thresholds
                .0
                .is_empty()
        );
        std::fs::write(
            &path,
            r#"{"thresholds": {"cpu": {"high": 90, "hold": 6}, "uptime": {"high": 1}}}"#,
        )
        .unwrap();
        let store = SettingsStore::load(path.clone());
        store
            .update(|settings| settings.close_to_tray = false)
            .unwrap();
        let loaded = SettingsStore::load(path).get();
        assert_eq!(
            loaded.thresholds.limit(Metric::Cpu),
            Limit {
                high: Some(90.),
                critical: None,
                hold: 0,
                ..Default::default()
            }
        );
        assert!(!loaded.close_to_tray);
        assert_eq!(loaded.thresholds.limit(Metric::Uptime), Limit::default());
        assert_eq!(loaded.thresholds.0["uptime"].high, Some(1.));
        std::fs::remove_dir_all(dir).unwrap();
    }
    fn scratch() -> PathBuf {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let directory = std::env::temp_dir().join(format!(
            "argus-settings-{}-{id}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        std::fs::create_dir(&directory).unwrap();
        directory
    }

    #[test]
    fn saves_keep_only_what_differs_from_the_defaults() {
        let dir = scratch();
        let path = dir.join("settings.json");
        // A file that holds defaults as well.
        std::fs::write(
            &path,
            serde_json::to_vec_pretty(&serde_json::json!({
                "language": "system", "theme": "dark", "onboarding": 1,
                "seenVersion": "0.9.0", "closeToTray": true, "minimizedInterval": 5000,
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
                s.seen_version = "0.9.2".into();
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
                "theme": "dark", "onboarding": 1, "seenVersion": "0.9.2", "trayInterval": 30000,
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
