//! Components: the parts of Argus that stay on the desktop outside its
//! window: the tray, the desktop monitor, the taskbar monitor and, as it
//! arrives, the lookout. Each available component has a section of its
//! settings, and the limits that colour their readings one of their own
//! (`thresholds`); a planned one is listed with what it will be. A list of
//! the sections on the left follows the scroll (`section_rail`).
mod color_picker;
mod names;
mod offset;
mod swap;
mod thresholds;
mod value_format;

pub(in crate::frontend) use color_picker::HEX_INPUT_KEY;
pub(in crate::frontend) use names::NAME_BOX;

use super::section_rail::{RailEntry, RailSection, SectionCard};
use super::*;
use crate::frontend::monitors::{
    Kind, Monitor, PagePreviews, absent_name, arrange, arranged, device_kind, devices,
    main_gpu_key, metric_color, metric_key, offered, sensor_backed, with_kinds, with_metrics,
};
use crate::frontend::reorder::{Flow, Lift, Lifted, Unseen};
use crate::frontend::shift;
use crate::frontend::state::ColorTarget;
use crate::frontend::widgets::Tone;
use crate::settings::{
    DeskLayout, DeskStyle, MONITOR_OPACITIES, Metric, Reading, TaskbarStyle, TrayIcon, TrayMenu,
    TrayPatch,
};

/// A component of the page: its key (`components.*` texts), its icon and
/// whether it is available yet. Settings of a component that ships go in a
/// section of its own, before the planned ones.
pub(in crate::frontend) struct Component {
    pub key: &'static str,
    pub glyph: &'static str,
    pub available: bool,
}

pub(in crate::frontend) const COMPONENTS: [Component; 4] = [
    Component {
        key: "tray",
        glyph: "TrayIcon",
        available: true,
    },
    Component {
        key: "desktop",
        glyph: "ComputerIcon",
        available: true,
    },
    Component {
        key: "taskbar",
        glyph: "GaugeIcon",
        available: true,
    },
    Component {
        key: "lookout",
        glyph: "NavTopIcon",
        available: false,
    },
];

/// The width of the device names beside the options.
const NAME_COLUMN: f32 = 240.;
/// An option to check, and the space between options across and down.
const OPTION: f32 = 32.;
const OPTION_GAP: f32 = 4.;
const OPTION_LINE_GAP: f32 = 2.;
/// What a block of options reaches past the table on either side: its grip
/// in the column of the card's icon on the left, room for its outline on
/// the right.
const BLOCK_START: f32 = 36.;
const BLOCK_END: f32 = 8.;
/// The space above and below a block's rows: a line between two blocks
/// sits in the middle of twice this.
const BLOCK_PAD: f32 = 8.;

/// A row of options: a device, the default one of its kind, or the CPU, the
/// memory and the rest.
struct OptionRow {
    /// Its place in the card's element ids and test anchors.
    id: String,
    title: String,
    detail: String,
    /// The device its readings name; none for the default.
    device: Option<String>,
    /// The device's own key, when the row holds the readings without one
    /// (the main GPU, or the only device of its kind): readings that name it
    /// are checked here too.
    alias: Option<String>,
    metrics: Vec<Metric>,
}

/// The page's sections, in order: one per available component, the limits
/// their readings share, then the planned ones.
pub(in crate::frontend) const SECTIONS: [&str; 5] =
    ["tray", "desktop", "taskbar", "thresholds", "planned"];
/// The icon of the thresholds' section, which is no component.
const THRESHOLDS_GLYPH: &str = "WarningIcon";

/// The height of a style's preview: the taskbar's middle band, up to
/// Large's 44 px.
const STYLE_PREVIEW: f32 = 44.;
const STYLE_GAP: f32 = 6.;
/// The height of a desktop monitor style's preview: its first group and a
/// part of the next.
const DESK_PREVIEW: f32 = 128.;

/// The taskbar monitor's styles, as saved, in the order offered.
pub(in crate::frontend) const TASKBAR_STYLES: [&str; 5] =
    ["labels", "graphs", "curves", "capsules", "figures"];

/// What a control of the taskbar monitor's panel does.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::frontend) enum TaskbarChoice {
    Style(&'static str),
    /// The readings with one added or taken away, as saved.
    Readings(Vec<String>),
    /// The kinds of reading in another order, by key (`monitors::KINDS`).
    Kinds(Vec<String>),
    /// A kind's metrics in another order, by name (`metric_key`).
    Metrics(Vec<String>),
    /// The display whose taskbar it sits on, by its key; empty for the
    /// primary display.
    Display(String),
    /// The components page in the window.
    Settings,
    /// The monitor moved along the taskbar by hand: the strip over it in
    /// place of the panel (`tray::Kind::Adjust`).
    Adjust,
    Hide,
}

/// A kind of reading in the taskbar monitor's panel: the CPU, the memory,
/// the GPUs, the disks, the network adapters or the rest.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::frontend) struct PanelKind {
    pub key: &'static str,
    pub title: String,
    /// What tells its only device apart, for its tip.
    pub tip: String,
    pub tone: Hsla,
    /// One with no tab, or a tab per device of several.
    pub devices: Vec<PanelDevice>,
    /// Its options are its metrics, which can be dragged into another
    /// order, rather than a device each (network adapters).
    pub sortable: bool,
}

/// A device's options, or all of a kind's when it has no tabs.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::frontend) struct PanelDevice {
    pub tab: String,
    pub tip: String,
    /// Some of its readings are chosen: its tab carries a dot.
    pub chosen: bool,
    pub options: Vec<PanelOption>,
}

/// A reading to check: its key (`Reading::text`), its name and tip,
/// whether it shows, and the readings with it added or taken away.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::frontend) struct PanelOption {
    pub key: String,
    /// Its metric's name (`metric_key`), what it is dragged by.
    pub metric: &'static str,
    pub text: String,
    pub tip: String,
    pub on: bool,
    /// Chosen, but the taskbar has no room for it (`shell::taskbar_cut`).
    pub cut: bool,
    pub readings: Vec<String>,
}

impl Desktop {
    pub(in crate::frontend) fn components_view(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if self.nav.located.is_some() {
            window.request_animation_frame();
        }
        let tray = self.tray_cards(window, cx);
        let desktop = self.desktop_cards(window, cx);
        let (taskbar, taskbar_overlays) = self.taskbar_cards(window, cx);
        let thresholds = self.threshold_cards(window, cx);
        let planned = COMPONENTS
            .iter()
            .filter(|component| !component.available)
            .map(|component| {
                let title = label(&format!("components.planned.{}.title", component.key));
                let desc = label(&format!("components.planned.{}.desc", component.key));
                let element = self.setting(
                    component.key,
                    self.glyph(component.glyph),
                    title.clone(),
                    Some(desc.clone().into_any_element()),
                    None,
                    vec![self.state_pill(label("components.planned.state"), "off")],
                );
                SectionCard::new(element, [title, desc])
            })
            .collect::<Vec<_>>();
        let section =
            |key: &'static str, cards: Vec<SectionCard>, overlays: Vec<AnyElement>| RailSection {
                entry: RailEntry {
                    key,
                    name: label(&format!("components.sections.{key}")),
                    icon: match key {
                        "thresholds" => THRESHOLDS_GLYPH,
                        key => COMPONENTS
                            .iter()
                            .find(|component| component.key == key)
                            .map_or("ComponentsIcon", |component| component.glyph),
                    },
                    dot: None,
                },
                cards,
                overlays,
            };
        let sections = vec![
            section("tray", tray, Vec::new()),
            section("desktop", desktop, Vec::new()),
            section("taskbar", taskbar, taskbar_overlays),
            section("thresholds", thresholds, Vec::new()),
            section("planned", planned, Vec::new()),
        ];
        let page = self.section_page(
            "components",
            |this| &mut this.nav.components_rail,
            sections,
            window,
            cx,
        );
        div()
            .size_full()
            .child(page)
            .children(self.color_picker_layer(window, cx))
            .into_any_element()
    }

    /// Opens the page at a section (`SECTIONS`), as the tray's and the
    /// monitors' settings entries do.
    pub(in crate::frontend) fn open_components(
        &mut self,
        section: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.clear_section_search("components", window, cx);
        if let Some(index) = SECTIONS.iter().position(|key| *key == section) {
            self.nav.components_rail.open_at(index);
        }
        if self.nav.page != Page::Components {
            self.act(FrontendAction::Page(Page::Components), window, cx);
        }
        cx.notify();
    }

    /// Whether the tray icon shows, its look, its hover card, what a right
    /// click opens, and whether closing the window keeps Argus running in
    /// the background. Hiding the icon asks first (`hideTray`) only when
    /// nothing but starting Argus again would open the window; while it is
    /// hidden the settings that go with it fold away. The descriptions of
    /// the icon and of closing the window say what closing does as set.
    fn tray_cards(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Vec<SectionCard> {
        let settings = &self.held.settings;
        let (visible, look, menu, card, resident) = (
            settings.tray_visible,
            settings.tray_icon,
            settings.tray_menu,
            settings.tray_card,
            settings.close_to_tray,
        );
        let hidden = !visible;
        let shown = self.toggle(
            "trayVisible",
            label("components.tray.show.title"),
            visible,
            false,
            |this, on, window, cx| {
                if on {
                    this.request(
                        crate::app_command::AppCommand::SetTray(TrayPatch {
                            visible: Some(true),
                            ..TrayPatch::default()
                        }),
                        Some(Answer::Settings),
                        crate::app_command::RequestMeta::default(),
                        window,
                        cx,
                    );
                } else if dialogs::hide_tray::Reopen::of(&this.held.settings).only_relaunch() {
                    this.open_dialog("hideTray", json!({}), window, cx);
                } else {
                    this.request(
                        crate::app_command::AppCommand::SetTray(TrayPatch {
                            visible: Some(false),
                            ..TrayPatch::default()
                        }),
                        Some(Answer::Settings),
                        crate::app_command::RequestMeta {
                            tray_hidden: true,
                            ..Default::default()
                        },
                        window,
                        cx,
                    );
                }
            },
            window,
            cx,
        );
        let looks = [
            ("logo", TrayIcon::Logo),
            ("load", TrayIcon::Load),
            ("share", TrayIcon::Share),
            ("number", TrayIcon::Number),
            ("runner", TrayIcon::Runner),
        ];
        let icon = self.select(
            "setting-trayIcon",
            label("components.tray.icon.title"),
            looks
                .iter()
                .map(|(name, _)| label(&format!("components.tray.icon.{name}")))
                .collect(),
            looks.iter().position(|(_, value)| *value == look),
            false,
            move |this, index, window, cx| {
                this.request(
                    crate::app_command::AppCommand::SetTray(TrayPatch {
                        icon: Some(looks[index].1),
                        ..TrayPatch::default()
                    }),
                    Some(Answer::Settings),
                    crate::app_command::RequestMeta::default(),
                    window,
                    cx,
                );
            },
            cx,
        );
        let menu = self.segments(
            "setting-trayMenu",
            [("panel", TrayMenu::Panel), ("menu", TrayMenu::Menu)]
                .iter()
                .map(|&(name, value)| {
                    (
                        label(&format!("components.tray.menu.{name}")),
                        None,
                        FrontendAction::Invoke(crate::app_command::UiCommand::SetTray(TrayPatch {
                            menu: Some(value),
                            ..TrayPatch::default()
                        })),
                        menu == value,
                    )
                })
                .collect(),
            cx,
        );
        let card = self.setting_toggle(
            "trayCard",
            "components.tray.card.title",
            card,
            |card| {
                crate::app_command::AppCommand::SetTray(TrayPatch {
                    card: Some(card),
                    ..TrayPatch::default()
                })
            },
            window,
            cx,
        );
        let close = self.setting_toggle(
            "closeToTray",
            "settings.startup.closeToTray.title",
            resident,
            |enabled| crate::app_command::AppCommand::SetCloseToTray { enabled },
            window,
            cx,
        );
        let interval = self.background_card(
            "components",
            "trayInterval",
            "TimerIcon",
            "tray",
            window,
            cx,
        );
        let icon_terms = looks
            .iter()
            .map(|(name, _)| label(&format!("components.tray.icon.{name}")));
        let shown_title = label("components.tray.show.title");
        // Argus runs on without the icon, though in the background only
        // while closing the window keeps it running.
        let shown_desc = label(if resident {
            "components.tray.show.desc"
        } else {
            "components.tray.show.exits"
        });
        let shown = SectionCard::new(
            self.setting(
                "trayVisible",
                self.glyph(if visible { "EyeIcon" } else { "EyeOffIcon" }),
                shown_title.clone(),
                Some(
                    div()
                        .child(shown_desc.clone())
                        .children(hidden.then(|| self.tray_hidden_note()).flatten())
                        .into_any_element(),
                ),
                None,
                vec![shown],
            ),
            [shown_title, shown_desc],
        );
        // The icon's look, its hover card and its right click fold away
        // with it.
        vec![
            shown,
            self.setting_text(
                "trayIcon",
                "TrayIcon",
                "components.tray.icon.title",
                "components.tray.icon.desc",
                vec![icon],
            )
            .with_terms(icon_terms)
            .folded("trayIcon", visible),
            self.setting_text(
                "trayCard",
                "PointerIcon",
                "components.tray.card.title",
                "components.tray.card.desc",
                vec![card],
            )
            .folded("trayCard", visible),
            self.setting_text(
                "trayMenu",
                "DashboardIcon",
                "components.tray.menu.title",
                "components.tray.menu.desc",
                vec![menu],
            )
            .folded("trayMenu", visible),
            // What closing the window does, as it is set: off, it exits.
            self.setting_text(
                "closeToTray",
                "CloseIcon",
                "settings.startup.closeToTray.title",
                if resident {
                    "settings.startup.closeToTray.desc"
                } else {
                    "settings.startup.closeToTray.off"
                },
                vec![close],
            ),
            self.tray_page_setting(cx),
            interval,
        ]
    }

    /// The rows of options for one kind of reading, from the sample: one row
    /// for the CPU, the memory and the rest; for GPUs, disks and network
    /// adapters one row for the only device, or with several a row for the
    /// default (all of them, or the main GPU) and one for each, and a row
    /// for each device chosen before that is away now.
    fn option_rows(&self, kind: &Kind, chosen: &[Reading]) -> Vec<OptionRow> {
        let (group, metrics) = (kind.key, kind.metrics.as_slice());
        let snapshot = self.snapshot.as_deref();
        let hardware = snapshot.map(|s| &s.hardware);
        let group_title = label(&format!("components.metrics.group.{group}"));
        let row = |id: String, title: String, detail: String, device: Option<String>| OptionRow {
            id,
            title,
            detail,
            device,
            alias: None,
            metrics: metrics.to_vec(),
        };
        // Readings this computer does not report are left out unless chosen
        // before, and so is a row left without any.
        let offer = |mut row: OptionRow| {
            row.metrics.retain(|metric| {
                offered(snapshot, *metric, row.device.as_deref())
                    || chosen.iter().any(|reading| {
                        reading.metric == *metric
                            && (reading.device == row.device
                                || reading.device.is_some() && reading.device == row.alias)
                    })
            });
            (!row.metrics.is_empty()).then_some(row)
        };
        let Some(kind) = metrics.first().and_then(|metric| device_kind(*metric)) else {
            let detail = match group {
                "cpu" => hardware
                    .map(|h| h.cpu.name.trim().to_owned())
                    .unwrap_or_default(),
                "memory" => {
                    let total = snapshot.map_or(0., |s| s.system.mem_total as f64);
                    if total > 0. {
                        theme::bytes(total, false)
                    } else {
                        String::new()
                    }
                }
                _ => String::new(),
            };
            let mut only = row(group.into(), group_title, detail, None);
            // Battery metrics are offered where there is a battery, or once chosen.
            if group == "other" && hardware.is_none_or(|h| h.batteries.is_empty()) {
                only.metrics.retain(|metric| {
                    !matches!(metric, Metric::Battery | Metric::BatteryPower)
                        || chosen.iter().any(|reading| reading.metric == *metric)
                });
            }
            return offer(only).into_iter().collect();
        };
        let devices = devices(snapshot, kind);
        let mut rows = match devices.as_slice() {
            [] => vec![row(group.into(), group_title, String::new(), None)],
            [only] => {
                let detail = if kind == "gpu" {
                    only.title.clone()
                } else {
                    [only.title.as_str(), only.detail.as_str()]
                        .into_iter()
                        .filter(|part| !part.is_empty())
                        .collect::<Vec<_>>()
                        .join(" · ")
                };
                // Readings chosen under its key while there were several,
                // such as a docked GPU's, stay visible and removable here.
                let mut only_row = row(group.into(), group_title, detail, None);
                only_row.alias = Some(only.key.clone());
                vec![only_row]
            }
            many if kind == "gpu" => {
                // The main GPU's row holds the readings without a device,
                // which follow it; the others name theirs.
                let main = main_gpu_key(snapshot, many);
                let mut rows = Vec::new();
                for (index, device) in many.iter().enumerate() {
                    let is_main = main.as_deref() == Some(device.key.as_str());
                    let detail = if is_main {
                        tr!("components.metrics.gpuMain", memory = device.detail.clone())
                    } else {
                        device.detail.clone()
                    };
                    let mut gpu = row(
                        format!("gpu-{index}"),
                        device.title.clone(),
                        detail,
                        (!is_main).then(|| device.key.clone()),
                    );
                    if is_main {
                        gpu.alias = Some(device.key.clone());
                        rows.insert(0, gpu);
                    } else {
                        rows.push(gpu);
                    }
                }
                rows
            }
            many => std::iter::once(row(
                group.into(),
                label(&format!("components.metrics.all.{group}")),
                label(&format!("components.metrics.all.{group}Detail")),
                None,
            ))
            .chain(many.iter().enumerate().map(|(index, device)| {
                row(
                    format!("{group}-{index}"),
                    device.title.clone(),
                    device.detail.clone(),
                    Some(device.key.clone()),
                )
            }))
            .collect(),
        };
        // Devices chosen before and away now, so that they can be unchosen.
        let mut away: Vec<&str> = Vec::new();
        for reading in chosen {
            if let Some(key) = reading.device.as_deref()
                && device_kind(reading.metric) == Some(kind)
                && !devices.iter().any(|device| device.key == key)
                && !away.contains(&key)
            {
                away.push(key);
            }
        }
        for (index, key) in away.into_iter().enumerate() {
            rows.push(row(
                format!("{group}-away-{index}"),
                absent_name(key),
                label("components.metrics.absent"),
                Some(key.to_owned()),
            ));
        }
        rows.into_iter().filter_map(offer).collect()
    }

    /// `metric` of `row`: its reading, whether it is among `chosen`, and
    /// the readings with it added or taken away, as saved, in the order
    /// `order` arranges.
    fn toggled(
        &self,
        chosen: &[Reading],
        order: &[Metric],
        row: &OptionRow,
        metric: Metric,
    ) -> (Reading, bool, Vec<String>) {
        let reading = Reading {
            metric,
            device: row.device.clone(),
        };
        let alias = row.alias.clone().map(|device| Reading {
            metric,
            device: Some(device),
        });
        let on =
            chosen.contains(&reading) || alias.as_ref().is_some_and(|alias| chosen.contains(alias));
        let mut next = chosen
            .iter()
            .filter(|other| **other != reading && Some(*other) != alias.as_ref())
            .cloned()
            .collect::<Vec<_>>();
        if !on {
            next.push(reading.clone());
        }
        let next = arrange(self.snapshot.as_deref(), order, next)
            .iter()
            .map(Reading::text)
            .collect::<Vec<_>>();
        (reading, on, next)
    }

    /// The readings the taskbar monitor's panel offers, as the components
    /// page offers them and in the order arranged there: per kind, one set
    /// of options, or with several devices of a kind a tab per device (the
    /// GPUs, the disks); network adapters, with one reading each, are
    /// options of their own.
    pub(in crate::frontend) fn taskbar_panel_kinds(&self) -> Vec<PanelKind> {
        let (chosen, order) = self.monitor_readings(Monitor::Taskbar);
        let cut = crate::shell::taskbar_cut();
        let option = |row: &OptionRow, metric: Metric, text: String, tip: String| {
            let (reading, on, readings) = self.toggled(chosen, order, row, metric);
            // Chosen under its device's other key, it is cut under that.
            let alias = row.alias.clone().map(|device| {
                Reading {
                    metric,
                    device: Some(device),
                }
                .text()
            });
            let cut = on
                && (cut.contains(&reading.text())
                    || alias.is_some_and(|alias| cut.contains(&alias)));
            PanelOption {
                key: reading.text(),
                metric: metric_key(metric),
                text,
                tip,
                on,
                cut,
                readings,
            }
        };
        let metric_name =
            |metric: Metric| label(&format!("components.metric.{}.option", metric_key(metric)));
        let mut kinds = Vec::new();
        for kind in arranged(order) {
            let group = kind.key;
            let rows = self.option_rows(&kind, chosen);
            let sortable = !(rows.len() > 1 && rows.iter().all(|row| row.metrics.len() == 1));
            let devices = match rows.as_slice() {
                [] => continue,
                [row] => vec![PanelDevice {
                    tab: String::new(),
                    tip: String::new(),
                    chosen: false,
                    options: row
                        .metrics
                        .iter()
                        .map(|metric| option(row, *metric, metric_name(*metric), String::new()))
                        .collect(),
                }],
                rows if rows.iter().all(|row| row.metrics.len() == 1) => vec![PanelDevice {
                    tab: String::new(),
                    tip: String::new(),
                    chosen: false,
                    options: rows
                        .iter()
                        .map(|row| {
                            option(row, row.metrics[0], row.title.clone(), row.detail.clone())
                        })
                        .collect(),
                }],
                rows => rows
                    .iter()
                    .map(|row| {
                        let options = row
                            .metrics
                            .iter()
                            .map(|metric| option(row, *metric, metric_name(*metric), String::new()))
                            .collect::<Vec<_>>();
                        PanelDevice {
                            tab: row.title.clone(),
                            tip: row.detail.clone(),
                            chosen: options.iter().any(|option| option.on),
                            options,
                        }
                    })
                    .collect(),
            };
            kinds.push(PanelKind {
                key: group,
                title: label(&format!("components.metrics.group.{group}")),
                tip: match rows.as_slice() {
                    [row] => row.detail.clone(),
                    _ => String::new(),
                },
                tone: metric_color(kind.metrics[0], self.nav.palette),
                devices,
                sortable,
            });
        }
        kinds
    }

    /// What the control the tests name by `key` does: "style:curves",
    /// "reading:<reading>" (as saved), "kinds:<kind>,<kind>…" or
    /// "metrics:<metric>,<metric>…" (as dragged into that order),
    /// "display:<display>" (empty for the primary one), "settings" or
    /// "hide".
    pub(in crate::frontend) fn taskbar_panel_choice(&self, key: &str) -> Option<TaskbarChoice> {
        let list = |keys: &str| keys.split(',').map(str::to_owned).collect::<Vec<_>>();
        if let Some(keys) = key.strip_prefix("kinds:") {
            return Some(TaskbarChoice::Kinds(list(keys)));
        }
        if let Some(keys) = key.strip_prefix("metrics:") {
            return Some(TaskbarChoice::Metrics(list(keys)));
        }
        if let Some(display) = key.strip_prefix("display:") {
            return Some(TaskbarChoice::Display(display.to_owned()));
        }
        if let Some(style) = key.strip_prefix("style:") {
            return TASKBAR_STYLES
                .iter()
                .find(|value| **value == style)
                .map(|value| TaskbarChoice::Style(value));
        }
        if let Some(reading) = key.strip_prefix("reading:") {
            return self
                .taskbar_panel_kinds()
                .into_iter()
                .flat_map(|kind| kind.devices)
                .flat_map(|device| device.options)
                .find(|option| option.key == reading)
                .map(|option| TaskbarChoice::Readings(option.readings));
        }
        match key {
            "settings" => Some(TaskbarChoice::Settings),
            "adjust" => Some(TaskbarChoice::Adjust),
            "hide" => Some(TaskbarChoice::Hide),
            _ => None,
        }
    }

    /// A monitor's readings, checked in a table under its card's
    /// description: a block per kind of reading (the CPU, the memory, the
    /// GPUs …) with a row per device in it, its name and what tells it apart
    /// on the left, its options in fixed columns on the right. A click adds
    /// or removes one; checking changes only its box. A block dragged by its
    /// grip or its names, or an option dragged, takes another place, and the
    /// monitor shows its readings in that order (`order`, as saved).
    #[allow(clippy::too_many_arguments)]
    fn metric_card(
        &self,
        id: &'static str,
        monitor: Monitor,
        command: &'static str,
        chosen: &[Reading],
        order: &[Metric],
        window: &Window,
        cx: &mut Context<Self>,
    ) -> SectionCard {
        let p = self.nav.palette;
        let reorder = &self.perf.readings_order;
        let now = Instant::now();
        let lift = reorder.lifted(id);
        // Let go where nothing takes the drop: it ends all the same.
        if lift.is_some() && !cx.has_active_drag() {
            cx.defer_in(window, move |this, window, cx| {
                this.finish_readings_drag(id, monitor, command, window, cx)
            });
        }
        if reorder.moving(now) {
            window.request_animation_frame();
        }
        // The kinds, and each one's options, as the drag has arranged them.
        let mut kinds = arranged(order);
        if let Some(lift) = &lift {
            if lift.list == id {
                kinds = lift
                    .order
                    .iter()
                    .filter_map(|key| kinds.iter().find(|kind| kind.key == *key).cloned())
                    .collect();
            } else if let Some(kind) = kinds
                .iter_mut()
                .find(|kind| lift.list == format!("{id}/{}", kind.key))
            {
                // Other devices of the kind may have readings the dragged
                // row does not.
                let order = with_metrics(order, &metrics_named(&lift.order));
                if let Some(moved) = arranged(&order).into_iter().find(|of| of.key == kind.key) {
                    *kind = moved;
                }
            }
        }
        // A kind this computer reports nothing of is left out.
        let kinds = kinds
            .into_iter()
            .map(|kind| {
                let rows = self.option_rows(&kind, chosen);
                (kind, rows)
            })
            .filter(|(_, rows)| !rows.is_empty())
            .collect::<Vec<_>>();
        let kind_keys = kinds
            .iter()
            .map(|(kind, _)| kind.key.to_owned())
            .collect::<Vec<_>>();
        let desktop = cx.entity().downgrade();
        let animate = !cx.reduce_motion();
        let test = self.options.test;
        // What tests take hold of.
        let anchor = |name: String| {
            let anchors = self.nav.anchors.clone();
            let name = SharedString::from(name);
            canvas(
                move |bounds, _, _| {
                    anchors.borrow_mut().insert(name.clone(), bounds);
                },
                |_, _, _, _| {},
            )
            .absolute()
            .inset_0()
        };
        let record = |list: &str, part: &str, key: &str| {
            canvas(reorder.recorder(list, part, key), |_, _, _, _| {})
                .absolute()
                .inset_0()
        };
        // An option as it looks: its box and its name.
        let face = |on: bool, name: String| {
            div()
                .h(px(OPTION))
                .min_w_0()
                .flex()
                .items_center()
                .gap(px(8.))
                .px(px(8.))
                .rounded(px(4.))
                .text_size(theme::font(13.))
                .text_color(p.ink)
                .child(self.check_box(on, false))
                .child(div().min_w_0().truncate().child(name))
        };
        let name_cell = |row: &OptionRow| {
            div()
                .w(px(NAME_COLUMN))
                .max_w_full()
                .flex_shrink_0()
                .min_h(px(OPTION))
                .flex()
                .flex_col()
                .justify_center()
                .child(
                    div()
                        .truncate()
                        .text_size(theme::font(13.))
                        .text_color(p.ink)
                        .child(row.title.clone()),
                )
                .when(!row.detail.is_empty(), |cell| {
                    cell.child(
                        div()
                            .truncate()
                            .text_size(theme::font(12.))
                            .text_color(p.muted)
                            .child(row.detail.clone()),
                    )
                })
        };
        // The widest option: its box, name and sensor mark, and on the
        // taskbar the buttons a chosen one shows, as if all were chosen, so
        // that choosing one does not move the others.
        let least = kinds
            .iter()
            .flat_map(|(_, rows)| rows.iter().flat_map(|row| row.metrics.iter().copied()))
            .map(|metric| {
                let name = label(&format!("components.metric.{}.option", metric_key(metric)));
                let mark = if sensor_backed(metric) { 8. + 13. } else { 0. };
                let buttons = match monitor {
                    Monitor::Taskbar if metric.paired() => 8. + names::MORE + 8. + swap::SWAP,
                    Monitor::Taskbar => 8. + names::MORE,
                    _ => 0.,
                };
                f32::from(theme::text_width(&name, theme::font(13.), window, cx).ceil())
                    + 8.
                    + 18.
                    + 8.
                    + mark
                    + buttons
                    + 8.
            })
            .fold(0., f32::max);
        // Too narrow for three whole options beside the name, the options
        // go on under it, across the row.
        let grid = || {
            div()
                .flex_grow_1()
                .flex_basis(px(least * 3. + OPTION_GAP * 2.))
                .min_w_0()
                .grid()
                .grid_cols(3)
                .gap_x(px(OPTION_GAP))
                .gap_y(px(OPTION_LINE_GAP))
        };
        let option_name =
            |metric: Metric| label(&format!("components.metric.{}.option", metric_key(metric)));
        // An option to check and to drag along its row.
        let option = |kind: &Kind, row: &OptionRow, metric: Metric| {
            let (_, on, next) = self.toggled(chosen, order, row, metric);
            let key = metric_key(metric);
            let list = format!("{id}/{}", kind.key);
            let lifted = lift
                .as_ref()
                .is_some_and(|lift| lift.list == list && lift.key == key);
            let offset = reorder.offset(&list, &row.id, key, now);
            if lifted && lift.as_ref().is_some_and(|lift| lift.part == row.id) {
                // Its place in the row it was taken from, tinted, to drop it into.
                return div()
                    .relative()
                    .h(px(OPTION))
                    .rounded(px(4.))
                    .bg(p.accent.opacity(0.08))
                    .child(record(&list, &row.id, key))
                    .into_any_element();
            }
            let name = option_name(metric);
            // A reading that says why it has no value until the kernel
            // sensors are on, or mended, says so where it is chosen.
            let sensors = sensor_backed(metric)
                && self
                    .preview_gauges(&[Reading {
                        metric,
                        device: row.device.clone(),
                    }])
                    .first()
                    .is_some_and(|gauge| self.needs_sensors(gauge));
            let anchor_name = format!("{id}-{}-{key}", row.id);
            // A reading the taskbar shows can be named there, and a pair of
            // rates turned the other way up.
            let named = (monitor == Monitor::Taskbar && on).then(|| {
                let group = SharedString::from(format!("{anchor_name}-option"));
                let key = names::chosen_text(chosen, row, metric);
                let swap = metric.paired().then(|| {
                    self.swap_control(
                        key.clone(),
                        format!("{anchor_name}-swap"),
                        group.clone(),
                        cx,
                    )
                });
                let controls =
                    self.name_controls(key, format!("{anchor_name}-name"), group.clone(), swap, cx);
                (group, controls)
            });
            let keys = row
                .metrics
                .iter()
                .map(|metric| metric_key(*metric).to_owned())
                .collect::<Vec<_>>();
            let part = row.id.clone();
            let desktop = desktop.clone();
            let (group, controls) = named.unzip();
            let element = Button::new(SharedString::from(anchor_name.clone()))
                .when_some(group, |option, group| option.group(group))
                .relative()
                .h(px(OPTION))
                .min_w_0()
                .flex()
                .items_center()
                .justify_start()
                .gap(px(8.))
                .px(px(8.))
                .rounded(px(4.))
                .text_size(theme::font(13.))
                .line_height(theme::line_height())
                .text_color(p.ink)
                .role(Role::CheckBox)
                .aria_toggled(if on { Toggled::True } else { Toggled::False })
                .accessibility_label(if sensors {
                    format!("{} {name} {}", row.title, label("common.sensorGap.tag"))
                } else {
                    format!("{} {name}", row.title)
                })
                .when(!lifted, |option| {
                    option
                        .hover(move |style| style.bg(p.hover))
                        .active(move |style| style.bg(p.press))
                })
                .child(self.check_box(on, false))
                .child(div().min_w_0().truncate().child(name))
                .when(sensors, |option| {
                    option.child(self.sensor_mark(format!("{anchor_name}-sensors").into()))
                })
                .children(controls)
                .child(record(&list, &row.id, key))
                .when(test, |option| option.child(anchor(anchor_name)))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, event: &MouseDownEvent, _, cx| {
                        this.perf.readings_order.press(event.position);
                        cx.stop_propagation();
                    }),
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.choose_metrics(monitor, next.clone(), window, cx);
                }))
                .when(row.metrics.len() > 1, |option| {
                    option.on_drag(Lifted, move |_, _, window, cx| {
                        let pointer = window.mouse_position();
                        let flow = Flow::Lines {
                            gap: OPTION_GAP,
                            line_gap: OPTION_LINE_GAP,
                        };
                        let _ = desktop.update(cx, |this, cx| {
                            this.perf.readings_order.take(
                                &list,
                                &part,
                                key,
                                flow,
                                keys.clone(),
                                pointer,
                            );
                            cx.notify();
                        });
                        cx.new(|_| Unseen)
                    })
                });
            shift::shifted(element, offset, 1.).into_any_element()
        };
        let row_element = |kind: &Kind, row: &OptionRow| {
            let full = if row.detail.is_empty() {
                row.title.clone()
            } else {
                format!("{}\n{}", row.title, row.detail)
            };
            div()
                .flex()
                .flex_wrap()
                .items_start()
                .gap_x(px(12.))
                .gap_y(px(OPTION_LINE_GAP))
                .child(
                    name_cell(row)
                        .id(SharedString::from(format!("{id}-{}-name", row.id)))
                        .cursor_grab()
                        .tooltip(move |window, cx| widgets::tooltip(full.clone(), window, cx)),
                )
                .child(
                    grid()
                        .relative()
                        .child(record(&format!("{id}/{}", kind.key), &row.id, ""))
                        .children(row.metrics.iter().map(|metric| option(kind, row, *metric))),
                )
        };
        // A block as it looks, taking no input: drawn under the pointer
        // while it is dragged.
        let block_face = |rows: &[OptionRow]| {
            div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .children(rows.iter().map(|row| {
                    div()
                        .flex()
                        .flex_wrap()
                        .items_start()
                        .gap_x(px(12.))
                        .gap_y(px(OPTION_LINE_GAP))
                        .child(name_cell(row))
                        .child(grid().children(row.metrics.iter().map(|metric| {
                            let (_, on, _) = self.toggled(chosen, order, row, *metric);
                            face(on, option_name(*metric))
                        })))
                }))
        };
        let grip = |color: Hsla| {
            div()
                .absolute()
                .left_0()
                .top(px(BLOCK_PAD))
                .w(px(20.))
                .h(px(OPTION))
                .flex()
                .items_center()
                .justify_center()
                .child(icon("GripIcon", color).size(px(14.)))
        };
        let block_lifted = lift.as_ref().filter(|lift| lift.list == id);
        let mut raised = None;
        let blocks = kinds
            .iter()
            .enumerate()
            .map(|(index, (kind, rows))| {
                let lifted = block_lifted.is_some_and(|lift| lift.key == kind.key);
                let group = SharedString::from(format!("{id}-block-{}", kind.key));
                let block = div()
                    .id(group.clone())
                    .group(group.clone())
                    .relative()
                    .ml(px(-BLOCK_START))
                    .mr(px(-BLOCK_END))
                    .pl(px(BLOCK_START))
                    .pr(px(BLOCK_END))
                    .py(px(BLOCK_PAD))
                    .rounded(px(6.))
                    .child(record(id, "", kind.key))
                    .when(test, |block| block.child(anchor(group.to_string())));
                if lifted {
                    // Its place, tinted, to drop it into; the block itself
                    // rises under the pointer.
                    if let Some((lift, body)) = block_lifted.zip(reorder.bounds(id, "", "")) {
                        let at = lift.origin() - body.origin;
                        raised = Some(
                            div()
                                .absolute()
                                .left_at(at.x)
                                .top(at.y)
                                .w(lift.start.size.width)
                                // Its content where the slot's is, inside its border.
                                .pl(px(BLOCK_START - 1.))
                                .pr(px(BLOCK_END - 1.))
                                .py(px(BLOCK_PAD - 1.))
                                .rounded(px(6.))
                                .border_1()
                                .border_color(p.accent.opacity(0.6))
                                .bg(widgets::solid(p.flyout))
                                .cursor_grabbing()
                                .child(grip(p.muted).left(px(-1.)).top(px(BLOCK_PAD - 1.)))
                                .child(block_face(rows)),
                        );
                    }
                    return block
                        .bg(p.accent.opacity(0.08))
                        .child(block_face(rows).invisible())
                        .into_any_element();
                }
                let keys = kind_keys.clone();
                let key = kind.key;
                let desktop = desktop.clone();
                let block = block
                    // A line between two blocks.
                    .when(index > 0, |block| {
                        block.child(
                            div()
                                .absolute()
                                .top_0()
                                .left(px(BLOCK_START))
                                .right(px(BLOCK_END))
                                .h(px(1.))
                                .bg(p.stroke),
                        )
                    })
                    .child(grip(p.faint).cursor_grab().when(test, |grip| {
                        grip.child(anchor(format!("{id}-grip-{}", kind.key)))
                    }))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(6.))
                            .children(rows.iter().map(|row| row_element(kind, row))),
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, event: &MouseDownEvent, _, _| {
                            this.perf.readings_order.press(event.position);
                        }),
                    )
                    .on_drag(Lifted, move |_, _, window, cx| {
                        let pointer = window.mouse_position();
                        let _ = desktop.update(cx, |this, cx| {
                            this.perf.readings_order.take(
                                id,
                                "",
                                key,
                                Flow::Stack { gap: 0. },
                                keys.clone(),
                                pointer,
                            );
                            cx.notify();
                        });
                        cx.new(|_| Unseen)
                    });
                shift::shifted(block, reorder.offset(id, "", kind.key, now), 1.).into_any_element()
            })
            .collect::<Vec<_>>();
        // An option dragged: drawn under the pointer, over the others.
        let raised = raised.or_else(|| {
            let lift = lift.as_ref().filter(|lift| lift.list != id)?;
            let body = reorder.bounds(id, "", "")?;
            let metric = *metrics_named(std::slice::from_ref(&lift.key)).first()?;
            let (_, rows) = kinds
                .iter()
                .find(|(kind, _)| kind.metrics.contains(&metric))?;
            let row = rows.iter().find(|row| row.id == lift.part)?;
            let (_, on, _) = self.toggled(chosen, order, row, metric);
            let at = lift.origin() - body.origin;
            Some(
                face(on, option_name(metric))
                    .absolute()
                    .left_at(at.x)
                    .top(at.y)
                    .w(lift.start.size.width)
                    .px(px(7.))
                    .border_1()
                    .border_color(p.accent.opacity(0.6))
                    .bg(widgets::solid(p.flyout))
                    .cursor_grabbing(),
            )
        });
        let sensors = self.chosen_sensor_bar(
            match monitor {
                Monitor::Taskbar => "taskbar-sensors",
                Monitor::Desktop => "desk-sensors",
            },
            chosen,
            cx,
        );
        let body = div()
            .relative()
            .flex()
            .flex_col()
            .children(sensors.map(|bar| div().mb(px(10.)).child(bar)))
            .child(record(id, "", ""))
            .children(blocks)
            .children(raised)
            // A drag of this card's blocks or options follows the pointer.
            .on_drag_move(
                cx.listener(move |this, event: &DragMoveEvent<Lifted>, _, cx| {
                    let reorder = &this.perf.readings_order;
                    if reorder.lifted(id).is_some() {
                        reorder.follow(event.event.position, animate, Instant::now());
                        cx.notify();
                    }
                }),
            )
            .on_drop(cx.listener(move |this, _: &Lifted, window, cx| {
                this.finish_readings_drag(id, monitor, command, window, cx);
            }))
            .into_any_element();
        self.setting_with_body(
            id,
            "ListIcon",
            "components.metrics.title",
            match monitor {
                Monitor::Desktop => "components.metrics.desc",
                // How to name a reading on the taskbar, too.
                Monitor::Taskbar => "components.metrics.taskbarDesc",
            },
            body,
        )
    }

    /// Lets go of a block or an option dragged on `card`: it glides into
    /// its place, and the monitor shows its readings in the order arranged.
    fn finish_readings_drag(
        &mut self,
        card: &str,
        monitor: Monitor,
        _command: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let reorder = &self.perf.readings_order;
        if reorder.lifted(card).is_none() {
            return;
        }
        let released = reorder.release(!cx.reduce_motion(), Instant::now());
        if let Some(lift) = released
            && let Some(order) = lift.moved()
        {
            let (_, saved) = self.monitor_readings(monitor);
            let arranged = arranged_order(&lift, card, saved, order);
            self.arrange_readings(monitor, arranged, window, cx);
        }
        cx.notify();
    }

    /// The desktop monitor: on or off, its metrics, how it sits among the
    /// other windows and how it answers the pointer.
    fn desktop_cards(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Vec<SectionCard> {
        use crate::settings::DesktopMonitorPatch;
        let monitor = self.held.settings.desktop_monitor.clone();
        // Everything after the switch folds away while the monitor is off.
        let on = monitor.enabled;
        let command = "set_desktop_monitor";
        let mut toggle =
            |id: &str,
             title: &str,
             value: bool,
             make: fn(bool) -> crate::app_command::AppCommand| {
                self.setting_toggle(id, title, value, make, window, cx)
            };
        let enabled = toggle(
            "desktopMonitor",
            "components.desktop.title",
            monitor.enabled,
            |enabled| {
                crate::app_command::AppCommand::SetDesktopMonitor(DesktopMonitorPatch {
                    enabled: Some(enabled),
                    ..Default::default()
                })
            },
        );
        let topmost = toggle(
            "desktopTopmost",
            "components.desktop.topmost.title",
            monitor.topmost,
            |topmost| {
                crate::app_command::AppCommand::SetDesktopMonitor(DesktopMonitorPatch {
                    topmost: Some(topmost),
                    ..Default::default()
                })
            },
        );
        let locked = toggle(
            "desktopLocked",
            "components.desktop.locked.title",
            monitor.locked,
            |locked| {
                crate::app_command::AppCommand::SetDesktopMonitor(DesktopMonitorPatch {
                    locked: Some(locked),
                    ..Default::default()
                })
            },
        );
        let through = toggle(
            "desktopClickThrough",
            "components.desktop.clickThrough.title",
            monitor.click_through,
            |click_through| {
                crate::app_command::AppCommand::SetDesktopMonitor(DesktopMonitorPatch {
                    click_through: Some(click_through),
                    ..Default::default()
                })
            },
        );
        let opacity = self.select(
            "components-desktop-opacity",
            label("components.desktop.opacity.title"),
            MONITOR_OPACITIES
                .iter()
                .map(|value| format!("{value}%"))
                .collect(),
            MONITOR_OPACITIES
                .iter()
                .position(|value| *value == monitor.opacity),
            false,
            move |this, index, window, cx| {
                this.desk_look(
                    DesktopMonitorPatch {
                        opacity: Some(MONITOR_OPACITIES[index]),
                        ..Default::default()
                    },
                    window,
                    cx,
                );
            },
            cx,
        );
        let layout = self.segments(
            "setting-desktopLayout",
            [("panel", DeskLayout::Panel), ("strip", DeskLayout::Strip)]
                .iter()
                .map(|&(name, layout)| {
                    (
                        label(&format!("components.desktop.layout.{name}")),
                        None,
                        FrontendAction::Invoke(crate::app_command::UiCommand::SetDesktopMonitor(
                            DesktopMonitorPatch {
                                layout: Some(layout),
                                ..Default::default()
                            },
                        )),
                        monitor.layout == layout,
                    )
                })
                .collect(),
            cx,
        );
        use crate::settings::ColorMode;
        let desk_color = self.segments(
            "setting-desktopColor",
            [
                (ColorMode::Monochrome, "default"),
                (ColorMode::Custom, "custom"),
            ]
            .iter()
            .map(|&(mode, name)| {
                (
                    label(&format!("components.desktop.color.{name}")),
                    None,
                    FrontendAction::Invoke(crate::app_command::UiCommand::SetDesktopMonitor(
                        DesktopMonitorPatch {
                            value_color_mode: Some(mode),
                            ..Default::default()
                        },
                    )),
                    monitor.value_color_mode == mode,
                )
            })
            .collect(),
            cx,
        );
        let desk_color_pick = (monitor.value_color_mode == ColorMode::Custom).then(|| {
            self.color_swatch_button(
                ColorTarget::DesktopValue,
                label("components.desktop.color.pick"),
                &monitor.value_color,
                cx,
            )
        });
        let panel = monitor.layout == DeskLayout::Panel;
        let style = panel.then(|| self.desk_style_card(monitor.style, window, cx));
        // Gauges are tiles: set apart already.
        let grouping = (panel && monitor.style != DeskStyle::Gauges).then(|| {
            use crate::settings::DeskGrouping;
            let segments = self.segments(
                "setting-desktopGrouping",
                [
                    ("cards", DeskGrouping::Cards),
                    ("stripes", DeskGrouping::Stripes),
                    ("rules", DeskGrouping::Rules),
                ]
                .iter()
                .map(|&(name, grouping)| {
                    (
                        label(&format!("components.desktop.grouping.{name}")),
                        None,
                        FrontendAction::Invoke(crate::app_command::UiCommand::SetDesktopMonitor(
                            DesktopMonitorPatch {
                                grouping: Some(grouping),
                                ..Default::default()
                            },
                        )),
                        monitor.grouping == grouping,
                    )
                })
                .collect(),
                cx,
            );
            self.setting_text(
                "desktopGrouping",
                "AppsIcon",
                "components.desktop.grouping.title",
                "components.desktop.grouping.desc",
                vec![segments],
            )
        });
        let mut cards = vec![
            self.setting_text(
                "desktopMonitor",
                "ComputerIcon",
                "components.desktop.title",
                "components.desktop.desc",
                vec![enabled],
            ),
            self.metric_card(
                "desktopMetrics",
                Monitor::Desktop,
                command,
                &monitor.metrics,
                &monitor.order,
                window,
                cx,
            )
            .folded("desktopMetrics", on),
            self.setting_text(
                "desktopLayout",
                "PanelIcon",
                "components.desktop.layout.title",
                "components.desktop.layout.desc",
                vec![layout],
            )
            .folded("desktopLayout", on),
        ];
        cards.extend(style.map(|card| card.folded("desktopStyle", on)));
        cards.extend(grouping.map(|card| card.folded("desktopGrouping", on)));
        let looks = [
            self.setting_text(
                "desktopColor",
                "ThemeIcon",
                "components.desktop.color.title",
                "components.desktop.color.desc",
                desk_color_pick
                    .into_iter()
                    .chain(std::iter::once(desk_color))
                    .collect(),
            ),
            {
                let title = label("components.desktop.topmost.title");
                SectionCard::new(
                    self.setting(
                        "desktopTopmost",
                        self.glyph("PinIcon"),
                        title.clone(),
                        None,
                        None,
                        vec![topmost],
                    ),
                    [title],
                )
            },
            {
                let title = label("components.desktop.locked.title");
                SectionCard::new(
                    self.setting(
                        "desktopLocked",
                        self.glyph("LockIcon"),
                        title.clone(),
                        None,
                        None,
                        vec![locked],
                    ),
                    [title],
                )
            },
            self.setting_text(
                "desktopClickThrough",
                "PointerIcon",
                "components.desktop.clickThrough.title",
                "components.desktop.clickThrough.desc",
                vec![through],
            ),
            {
                let title = label("components.desktop.opacity.title");
                SectionCard::new(
                    self.setting(
                        "desktopOpacity",
                        self.glyph("EyeIcon"),
                        title.clone(),
                        None,
                        None,
                        vec![opacity],
                    ),
                    [title],
                )
            },
        ];
        let keys = [
            "desktopColor",
            "desktopTopmost",
            "desktopLocked",
            "desktopClickThrough",
            "desktopOpacity",
        ];
        cards.extend(
            looks
                .into_iter()
                .zip(keys)
                .map(|(card, key)| card.folded(key, on)),
        );
        cards
    }

    /// The desktop monitor's panel styles: a card each with the panel's
    /// first two groups in that style, as wide as the card, and its name
    /// beside a radio mark; a click chooses one.
    fn desk_style_card(
        &mut self,
        chosen: DeskStyle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> SectionCard {
        let p = self.nav.palette;
        let (test, anchors) = (self.options.test, self.nav.anchors.clone());
        let cards = [DeskStyle::List, DeskStyle::Curves, DeskStyle::Gauges]
            .into_iter()
            .map(|style| {
                let on = style == chosen;
                let key = String::from(style);
                let name = label(&format!("components.desktop.style.{key}"));
                let anchor = SharedString::from(format!("desktopStyle-{key}"));
                Button::new(anchor.clone())
                    .relative()
                    .flex_1()
                    .min_w(px(180.))
                    .flex_col()
                    .items_stretch()
                    .justify_start()
                    .gap(px(6.))
                    .p(px(4.))
                    .rounded(px(7.))
                    .border_1()
                    .border_color(if on { p.accent } else { p.stroke_strong })
                    .when(on, |card| card.bg(p.accent.opacity(0.08)))
                    .hover(move |card| card.bg(if on { p.accent.opacity(0.12) } else { p.hover }))
                    .active(move |card| card.bg(p.press))
                    .role(Role::RadioButton)
                    .aria_toggled(if on { Toggled::True } else { Toggled::False })
                    .accessibility_label(name.clone())
                    .child(
                        div()
                            .h(px(DESK_PREVIEW))
                            .rounded(px(4.))
                            .bg(p.layer)
                            .overflow_hidden()
                            .p(px(8.))
                            // Cut short below on purpose (`DESK_PREVIEW`).
                            .child(crate::frontend::crop::partly_shown(
                                self.desk_preview(style, window, cx),
                                point(false, true),
                            )),
                    )
                    .child(style_caption(name, on, p))
                    // Where tests take hold of it.
                    .when(test, |card| {
                        let anchors = anchors.clone();
                        card.child(
                            canvas(
                                move |bounds, _, _| {
                                    anchors.borrow_mut().insert(anchor.clone(), bounds);
                                },
                                |_, _, _, _| {},
                            )
                            .absolute()
                            .inset_0(),
                        )
                    })
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.desk_look(
                            crate::settings::DesktopMonitorPatch {
                                style: Some(style),
                                ..Default::default()
                            },
                            window,
                            cx,
                        );
                    }))
                    .into_any_element()
            })
            .collect::<Vec<_>>();
        let body = div()
            .flex()
            .flex_wrap()
            .gap(px(STYLE_GAP))
            .children(cards)
            .into_any_element();
        let title = label("components.desktop.style.title");
        let mut terms = vec![title.clone()];
        terms.extend(
            [DeskStyle::List, DeskStyle::Curves, DeskStyle::Gauges]
                .into_iter()
                .map(|style| label(&format!("components.desktop.style.{}", String::from(style)))),
        );
        let element = self.setting_card(
            "desktopStyle",
            self.glyph("ThemeIcon"),
            title,
            None,
            None,
            Vec::new(),
            Some(body),
        );
        SectionCard::new(element, terms)
    }

    /// A change to the desktop monitor's look: shown at once, on this page
    /// and by the monitor, and saved.
    pub(in crate::frontend) fn desk_look(
        &mut self,
        patch: crate::settings::DesktopMonitorPatch,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.change_monitor(
            crate::frontend::monitors::MonitorPatch::Desktop(patch),
            window,
            cx,
        );
    }

    /// The taskbar monitor: on or off, its metrics and where it sits.
    fn taskbar_cards(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Vec<SectionCard>, Vec<AnyElement>) {
        use crate::settings::{TaskbarMonitorPatch, TaskbarPlace, TaskbarSize};
        let monitor = self.held.settings.taskbar_monitor.clone();
        // Everything after the switch folds away while the monitor is off.
        let on = monitor.enabled;
        let command = "set_taskbar_monitor";
        let enabled = self.setting_toggle(
            "taskbarMonitor",
            "components.taskbar.title",
            monitor.enabled,
            |enabled| {
                crate::app_command::AppCommand::SetTaskbarMonitor(TaskbarMonitorPatch {
                    enabled: Some(enabled),
                    ..Default::default()
                })
            },
            window,
            cx,
        );
        let place = self.segments(
            "setting-taskbarPlace",
            [("tray", TaskbarPlace::Tray), ("start", TaskbarPlace::Start)]
                .iter()
                .map(|&(name, place)| {
                    (
                        label(&format!("components.taskbar.place.{name}")),
                        None,
                        FrontendAction::Invoke(crate::app_command::UiCommand::SetTaskbarMonitor(
                            TaskbarMonitorPatch {
                                place: Some(place),
                                ..Default::default()
                            },
                        )),
                        monitor.place == place,
                    )
                })
                .collect(),
            cx,
        );
        let labels = monitor.style == TaskbarStyle::Labels;
        let previews = self.page_previews(window);
        let style = self.style_card(monitor.style, &previews, cx);
        let format = self.format_card(&monitor.format, &previews, cx);
        let rows = self.segments(
            "setting-taskbarRows",
            [(2u8, "two"), (1u8, "one")]
                .iter()
                .map(|&(value, name)| {
                    (
                        label(&format!("components.taskbar.rows.{name}")),
                        None,
                        FrontendAction::Invoke(crate::app_command::UiCommand::SetTaskbarMonitor(
                            TaskbarMonitorPatch {
                                rows: Some(value),
                                ..Default::default()
                            },
                        )),
                        monitor.rows.clamp(1, 2) == value,
                    )
                })
                .collect(),
            cx,
        );
        use crate::settings::ColorMode;
        let label_color_mode = self.segments(
            "setting-taskbarLabelColor",
            [
                (ColorMode::Monochrome, "system"),
                (ColorMode::Colored, "device"),
                (ColorMode::Custom, "custom"),
            ]
            .iter()
            .map(|&(mode, name)| {
                (
                    label(&format!("components.taskbar.labelColor.{name}")),
                    None,
                    FrontendAction::Invoke(crate::app_command::UiCommand::SetTaskbarMonitor(
                        TaskbarMonitorPatch {
                            label_color_mode: Some(mode),
                            ..Default::default()
                        },
                    )),
                    monitor.label_color_mode == mode,
                )
            })
            .collect(),
            cx,
        );
        let label_color_pick = (monitor.label_color_mode == ColorMode::Custom).then(|| {
            self.color_swatch_button(
                ColorTarget::TaskbarLabel,
                label("components.taskbar.labelColor.pick"),
                &monitor.label_color,
                cx,
            )
        });
        let value_color_mode = self.segments(
            "setting-taskbarColor",
            [
                (ColorMode::Monochrome, "ink"),
                (ColorMode::Colored, "tone"),
                (ColorMode::Custom, "custom"),
            ]
            .iter()
            .map(|&(mode, name)| {
                (
                    label(&format!("components.taskbar.color.{name}")),
                    None,
                    FrontendAction::Invoke(crate::app_command::UiCommand::SetTaskbarMonitor(
                        TaskbarMonitorPatch {
                            value_color_mode: Some(mode),
                            ..Default::default()
                        },
                    )),
                    monitor.value_color_mode == mode,
                )
            })
            .collect(),
            cx,
        );
        let value_color_pick = (monitor.value_color_mode == ColorMode::Custom).then(|| {
            self.color_swatch_button(
                ColorTarget::TaskbarValue,
                label("components.taskbar.color.pick"),
                &monitor.value_color,
                cx,
            )
        });
        let size = self.segments(
            "setting-taskbarSize",
            [
                ("small", TaskbarSize::Small),
                ("medium", TaskbarSize::Medium),
                ("large", TaskbarSize::Large),
            ]
            .iter()
            .map(|&(name, size_val)| {
                (
                    label(&format!("components.taskbar.size.{name}")),
                    None,
                    FrontendAction::Invoke(crate::app_command::UiCommand::SetTaskbarMonitor(
                        TaskbarMonitorPatch {
                            size: Some(size_val),
                            ..Default::default()
                        },
                    )),
                    monitor.size == size_val,
                )
            })
            .collect(),
            cx,
        );
        let weight_chosen = if monitor.font_weight >= 600 { 700 } else { 0 };
        let font_weight = self.segments(
            "setting-taskbarFontWeight",
            [("standard", 0u16), ("bold", 700u16)]
                .iter()
                .map(|&(name, weight)| {
                    (
                        label(&format!("components.taskbar.fontWeight.{name}")),
                        None,
                        FrontendAction::Invoke(crate::app_command::UiCommand::SetTaskbarMonitor(
                            TaskbarMonitorPatch {
                                font_weight: Some(weight),
                                ..Default::default()
                            },
                        )),
                        weight_chosen == weight,
                    )
                })
                .collect(),
            cx,
        );
        let opacity = self.select(
            "components-taskbar-opacity",
            label("components.taskbar.opacity.title"),
            MONITOR_OPACITIES
                .iter()
                .map(|value| format!("{value}%"))
                .collect(),
            MONITOR_OPACITIES
                .iter()
                .position(|value| *value == monitor.opacity),
            false,
            move |this, index, window, cx| {
                this.change_monitor(
                    crate::frontend::monitors::MonitorPatch::Taskbar(TaskbarMonitorPatch {
                        opacity: Some(MONITOR_OPACITIES[index]),
                        ..Default::default()
                    }),
                    window,
                    cx,
                );
            },
            cx,
        );
        let bg_on = monitor.background_enabled;
        let bg_switch = self.setting_toggle(
            "taskbarBackground",
            "components.taskbar.background.title",
            bg_on,
            |checked| {
                crate::app_command::AppCommand::SetTaskbarMonitor(TaskbarMonitorPatch {
                    background: Some(Box::new(crate::settings::TaskbarBackgroundPatch {
                        enabled: Some(checked),
                        ..Default::default()
                    })),
                    ..Default::default()
                })
            },
            window,
            cx,
        );
        use crate::settings::TaskbarBackgroundColorMode;
        let bg_color_mode = self.segments(
            "setting-taskbarBackgroundColor",
            [
                (TaskbarBackgroundColorMode::Theme, "theme"),
                (TaskbarBackgroundColorMode::Dark, "dark"),
                (TaskbarBackgroundColorMode::Light, "light"),
                (TaskbarBackgroundColorMode::Custom, "custom"),
            ]
            .iter()
            .map(|&(mode, name)| {
                (
                    label(&format!("components.taskbar.background.color.{name}")),
                    None,
                    FrontendAction::Invoke(crate::app_command::UiCommand::SetTaskbarMonitor(
                        TaskbarMonitorPatch {
                            background: Some(Box::new(crate::settings::TaskbarBackgroundPatch {
                                color_mode: Some(mode),
                                ..Default::default()
                            })),
                            ..Default::default()
                        },
                    )),
                    monitor.background_color_mode == mode,
                )
            })
            .collect(),
            cx,
        );
        let bg_color_pick = (monitor.background_color_mode == TaskbarBackgroundColorMode::Custom)
            .then(|| {
                self.color_swatch_button(
                    ColorTarget::TaskbarBackground,
                    label("components.taskbar.background.color.pick"),
                    &monitor.background_color,
                    cx,
                )
            });
        let bg_opacity_value = monitor.background_opacity.min(100);
        let bg_opacity_slider = match self.monitors.background_opacity_slider.clone() {
            Some(slider) => slider,
            None => {
                let slider = cx.new(|_| {
                    gpui_kit::component::slider::SliderState::new()
                        .min(0.)
                        .max(100.)
                        .step(1.)
                        .default_value(f32::from(bg_opacity_value))
                });
                self.subscriptions.push(cx.subscribe_in(
                    &slider,
                    window,
                    |this, _, event: &gpui_kit::component::slider::SliderEvent, window, cx| {
                        let (gpui_kit::component::slider::SliderEvent::Change(value)
                        | gpui_kit::component::slider::SliderEvent::Release(value)) = event;
                        let next = value.end().round().clamp(0., 100.) as u8;
                        if this.held.settings.taskbar_monitor.background_opacity == next {
                            return;
                        }
                        this.change_monitor(
                            crate::frontend::monitors::MonitorPatch::Taskbar(TaskbarMonitorPatch {
                                background: Some(Box::new(
                                    crate::settings::TaskbarBackgroundPatch {
                                        opacity: Some(next),
                                        ..Default::default()
                                    },
                                )),
                                ..Default::default()
                            }),
                            window,
                            cx,
                        );
                    },
                ));
                self.monitors.background_opacity_slider = Some(slider.clone());
                slider
            }
        };
        bg_opacity_slider.update(cx, |state, cx| {
            let shown = f32::from(bg_opacity_value);
            if (state.value().end() - shown).abs() >= 0.5 {
                state.set_value(shown, window, cx);
                cx.notify();
            }
        });
        let bg_opacity_title = label("components.taskbar.background.opacity.title");
        let bg_opacity_control = div()
            .flex()
            .items_center()
            .gap(px(10.))
            .child(physical(
                div().w(px(140.)).child(
                    gpui_kit::component::slider::Slider::new(&bg_opacity_slider)
                        .bg(self.nav.palette.accent)
                        .text_color(self.nav.palette.accent)
                        .accessibility_label(bg_opacity_title.clone()),
                ),
            ))
            .child(
                div()
                    .min_w(px(36.))
                    .text_right()
                    .text_size(theme::font(13.))
                    .text_color(self.nav.palette.muted)
                    .child(format!("{bg_opacity_value}%")),
            )
            .into_any_element();
        let bg_title = label("components.taskbar.background.title");
        let bg_desc = label("components.taskbar.background.desc");
        let bg_color_title = label("components.taskbar.background.color.title");
        let bg_color_desc = label("components.taskbar.background.color.desc");
        let bg_opacity_desc = label("components.taskbar.background.opacity.desc");
        let stroke = self.nav.palette.stroke;
        let muted = self.nav.palette.muted;
        let searching = !self
            .section_search_query("components", cx)
            .trim()
            .is_empty();
        let bg_body = (bg_on || searching).then(|| {
            div()
                .flex()
                .flex_col()
                .gap(px(12.))
                .pt(px(12.))
                .border_t_1()
                .border_color(stroke)
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap(px(12.))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .min_w(px(180.))
                                .flex_1()
                                .child(
                                    div()
                                        .text_size(theme::font(14.))
                                        .child(bg_color_title.clone()),
                                )
                                .child(
                                    div()
                                        .text_size(theme::font(12.))
                                        .text_color(muted)
                                        .child(bg_color_desc.clone()),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .children(bg_color_pick)
                                .child(bg_color_mode),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap(px(12.))
                        .pt(px(12.))
                        .border_t_1()
                        .border_color(stroke)
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .min_w(px(180.))
                                .flex_1()
                                .child(
                                    div()
                                        .text_size(theme::font(14.))
                                        .child(bg_opacity_title.clone()),
                                )
                                .child(
                                    div()
                                        .text_size(theme::font(12.))
                                        .text_color(muted)
                                        .child(bg_opacity_desc.clone()),
                                ),
                        )
                        .child(bg_opacity_control),
                )
                .into_any_element()
        });
        let bg_card = SectionCard::new(
            self.setting_card(
                "taskbarBackground",
                self.glyph("ThemeIcon"),
                bg_title.clone(),
                Some(bg_desc.clone().into_any_element()),
                None,
                vec![bg_switch],
                bg_body,
            ),
            [
                bg_title,
                bg_desc,
                bg_color_title,
                bg_color_desc,
                bg_opacity_title,
                bg_opacity_desc,
            ],
        );
        let choices = display_choices(&monitor.display, true);
        let chosen = choices.iter().position(|(key, _)| *key == monitor.display);
        let keys = choices
            .iter()
            .map(|(key, _)| key.clone())
            .collect::<Vec<_>>();
        let display = self.select(
            "components-taskbar-display",
            label("components.taskbar.display.title"),
            choices.into_iter().map(|(_, name)| name).collect(),
            chosen,
            false,
            move |this, index, window, cx| {
                if let Some(key) = keys.get(index) {
                    this.taskbar_choice(TaskbarChoice::Display(key.clone()), window, cx);
                }
            },
            cx,
        );
        let mut cards = vec![
            self.setting_text(
                "taskbarMonitor",
                "GaugeIcon",
                "components.taskbar.title",
                "components.taskbar.desc",
                vec![enabled],
            ),
            self.metric_card(
                "taskbarMetrics",
                Monitor::Taskbar,
                command,
                &monitor.metrics,
                &monitor.order,
                window,
                cx,
            )
            .folded("taskbarMetrics", on),
            style.folded("taskbarStyle", on),
        ];
        // The box asking a reading's name, over the page: it takes no room.
        let overlays: Vec<AnyElement> = self.naming_layer(window, cx).into_iter().collect();
        cards.push(
            self.setting_text(
                "taskbarRows",
                "ColumnsIcon",
                "components.taskbar.rows.title",
                "components.taskbar.rows.desc",
                vec![rows],
            )
            .folded("taskbarRows", on && labels),
        );
        cards.push(
            self.setting_text(
                "taskbarLabelColor",
                "ThemeIcon",
                "components.taskbar.labelColor.title",
                "components.taskbar.labelColor.desc",
                label_color_pick
                    .into_iter()
                    .chain(std::iter::once(label_color_mode))
                    .collect(),
            )
            .folded("taskbarLabelColor", on),
        );
        cards.push(
            self.setting_text(
                "taskbarColor",
                "ThemeIcon",
                "components.taskbar.color.title",
                "components.taskbar.color.desc",
                value_color_pick
                    .into_iter()
                    .chain(std::iter::once(value_color_mode))
                    .collect(),
            )
            .folded("taskbarColor", on),
        );
        cards.push(format.folded("taskbarFormat", on));
        let size_title = label("components.taskbar.size.title");
        let rest = [
            SectionCard::new(
                self.setting(
                    "taskbarSize",
                    self.glyph("FontSizeIcon"),
                    size_title.clone(),
                    None,
                    None,
                    vec![size],
                ),
                [size_title],
            ),
            self.taskbar_font_setting(cx),
            self.setting_text(
                "taskbarFontWeight",
                "FontSizeIcon",
                "components.taskbar.fontWeight.title",
                "components.taskbar.fontWeight.desc",
                vec![font_weight],
            ),
            self.setting_text(
                "taskbarOpacity",
                "EyeIcon",
                "components.taskbar.opacity.title",
                "components.taskbar.opacity.desc",
                vec![opacity],
            ),
            bg_card,
            self.taskbar_place_card(place, window, cx),
            self.setting_text(
                "taskbarDisplay",
                "DisplayIcon",
                "components.taskbar.display.title",
                "components.taskbar.display.desc",
                vec![display],
            ),
        ];
        let keys = [
            "taskbarSize",
            "taskbarFont",
            "taskbarFontWeight",
            "taskbarOpacity",
            "taskbarBackground",
            "taskbarPlace",
            "taskbarDisplay",
        ];
        cards.extend(
            rest.into_iter()
                .zip(keys)
                .map(|(card, key)| card.folded(key, on)),
        );
        (cards, overlays)
    }

    /// The taskbar monitor's styles as its panel offers them: a card each
    /// with the monitor's look in it on the taskbar's colour and its name
    /// beside a radio mark; a click chooses one. Two in the first row and
    /// the remaining three in the second.
    fn style_card(
        &self,
        chosen: TaskbarStyle,
        previews: &PagePreviews,
        cx: &mut Context<Self>,
    ) -> SectionCard {
        let mut cards = TASKBAR_STYLES
            .iter()
            .enumerate()
            .map(|(index, style)| {
                let style: &'static str = style;
                let on = TaskbarStyle::from(style.to_owned()) == chosen;
                self.preview_card(
                    format!("taskbarStyle-{style}"),
                    label(&format!("components.taskbar.style.{style}")),
                    None,
                    on,
                    Preview {
                        image: previews.styles.get(index).cloned().flatten(),
                        ground: previews.ground,
                        span: None,
                    },
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.taskbar_choice(TaskbarChoice::Style(style), window, cx);
                    cx.notify();
                }))
                .into_any_element()
            })
            .collect::<Vec<_>>();
        let second = cards.split_off(2);
        let pair = |cards: Vec<AnyElement>| {
            div()
                .flex()
                .gap(px(STYLE_GAP))
                .w_full()
                .min_w_0()
                .children(cards)
        };
        let body = div()
            .flex()
            .flex_col()
            .gap(px(STYLE_GAP))
            .child(pair(cards))
            .child(pair(second))
            .into_any_element();
        self.setting_with_body(
            "taskbarStyle",
            "PulseIcon",
            "components.taskbar.style.title",
            "components.taskbar.style.desc",
            body,
        )
        .with_terms(
            TASKBAR_STYLES
                .iter()
                .map(|key| label(&format!("components.taskbar.style.{key}"))),
        )
    }

    /// A choice shown as a card (a style of the taskbar monitor, a number
    /// format): its preview on the taskbar's colour, its name beside a radio
    /// mark and, where there is more to say, what it does under the name.
    /// Tests take hold of it by `anchor`; the caller says what a click does.
    fn preview_card(
        &self,
        anchor: String,
        name: String,
        detail: Option<String>,
        on: bool,
        preview: Preview,
    ) -> Button {
        let p = self.nav.palette;
        let anchor = SharedString::from(anchor);
        Button::new(anchor.clone())
            .relative()
            .flex_1()
            .min_w_0()
            .flex_col()
            .items_stretch()
            .justify_start()
            .gap(px(6.))
            .p(px(CARD_PADDING))
            .when(detail.is_some(), |card| card.pb(px(8.)))
            .rounded(px(7.))
            .border_1()
            .border_color(if on { p.accent } else { p.stroke_strong })
            .when(on, |card| card.bg(p.accent.opacity(0.08)))
            .hover(move |card| card.bg(if on { p.accent.opacity(0.12) } else { p.hover }))
            .active(move |card| card.bg(p.press))
            .role(Role::RadioButton)
            .aria_toggled(if on { Toggled::True } else { Toggled::False })
            .accessibility_label(name.clone())
            .child(
                div()
                    .h(px(STYLE_PREVIEW))
                    .rounded(px(4.))
                    .bg(preview.ground)
                    .overflow_hidden()
                    .children(
                        preview
                            .image
                            .map(|image| preview_image(image, preview.span)),
                    ),
            )
            .child(style_caption(name, on, p))
            .when_some(detail, |card, detail| {
                card.child(
                    div()
                        .pl(px(CAPTION_TEXT))
                        .pr(px(CAPTION_PADDING))
                        .text_size(theme::font(12.))
                        .line_height(theme::line_height())
                        .text_color(p.muted)
                        .child(detail),
                )
            })
            // Where tests take hold of it.
            .when(self.options.test, |card| {
                card.child(crate::frontend::layout::anchor_probe(
                    anchor,
                    self.nav.anchors.clone(),
                ))
            })
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
    }

    /// Where Settings points to the tray's settings on this page.
    pub(in crate::frontend) fn components_link(&self, cx: &mut Context<Self>) -> SectionCard {
        let open = self
            .btn(
                "open-components",
                label("components.tray.moved.open"),
                None,
                Tone::Plain,
            )
            .on_click(cx.listener(|this, _, window, cx| {
                this.act(FrontendAction::Page(Page::Components), window, cx)
            }))
            .into_any_element();
        self.setting_text(
            "trayMoved",
            "ComponentsIcon",
            "components.tray.moved.title",
            "components.tray.moved.desc",
            vec![open],
        )
    }
}

/// What a preview card shows above its name: its image once drawn, on the
/// taskbar's colour. Cards side by side whose images should show at one
/// scale give the widest image's width in device pixels as `span`.
struct Preview {
    image: Option<Arc<RenderImage>>,
    ground: Hsla,
    span: Option<u32>,
}

/// A preview in its box: scaled down to fit, never up, and on whole pixels
/// at its own size. With a `span` it scales as an image that wide would.
pub(in crate::frontend) fn preview_image(
    image: Arc<RenderImage>,
    span: Option<u32>,
) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let scale = window.scale_factor();
            let size = image.size(0);
            let width = u32::from(size.width) as f32 / scale;
            let height = u32::from(size.height) as f32 / scale;
            let span = span.map_or(width, |span| span as f32 / scale);
            let fit = (f32::from(bounds.size.width) / span)
                .min(f32::from(bounds.size.height) / height)
                .min(1.);
            let size = gpui_kit::size(px(width * fit), px(height * fit));
            let origin = bounds.center() - point(size.width / 2., size.height / 2.);
            let at = Bounds::new(
                point(window.pixel_snap(origin.x), window.pixel_snap(origin.y)),
                size,
            );
            let _ = window.paint_image(at, at, Corners::default(), image, 0, false);
        },
    )
    .size_full()
}

/// A preview card's border and padding, and its caption's padding: the
/// radio mark of a card's name sits this far in.
const CARD_PADDING: f32 = 4.;
const CAPTION_PADDING: f32 = 2.;
/// A radio mark, and where the name beside it starts in its caption.
const MARK: f32 = 14.;
const MARK_GAP: f32 = 6.;
const CAPTION_TEXT: f32 = CAPTION_PADDING + MARK + MARK_GAP;

/// The round mark of a choice, filled when chosen.
fn radio_mark(on: bool, p: Palette) -> Div {
    div()
        .size(px(MARK))
        .flex_shrink_0()
        .rounded_full()
        .border_1()
        .border_color(if on { p.accent } else { p.stroke_strong })
        .flex()
        .items_center()
        .justify_center()
        .when(on, |mark| {
            mark.child(div().size(px(6.)).rounded_full().bg(p.accent))
        })
}

fn style_caption(name: String, on: bool, p: Palette) -> Div {
    div()
        .min_h(px(20.))
        .px(px(CAPTION_PADDING))
        .flex()
        .items_center()
        .gap(px(MARK_GAP))
        .text_size(theme::font(13.))
        .line_height(theme::line_height())
        .text_color(p.ink)
        .child(radio_mark(on, p))
        .child(div().min_w_0().truncate().child(name))
}

/// The displays the taskbar monitor can sit on, as offered: the primary
/// display (an empty key), whichever that is, then each display by its
/// monitor's name, and its size when `sized`; one chosen and away now
/// follows, so that the choice shows. Alike names are numbered.
pub(in crate::frontend) fn display_choices(chosen: &str, sized: bool) -> Vec<(String, String)> {
    let displays = crate::shell::displays::displays();
    let names = displays
        .iter()
        .enumerate()
        .map(|(index, display)| {
            if display.name.is_empty() {
                tr!("components.taskbar.display.unnamed", index = index + 1)
            } else {
                display.name.clone()
            }
        })
        .collect::<Vec<_>>();
    let mut choices = vec![(String::new(), label("components.taskbar.display.primary"))];
    for (index, display) in displays.iter().enumerate() {
        let alike = names.iter().filter(|name| **name == names[index]).count();
        let name = if alike > 1 {
            let nth = names[..index]
                .iter()
                .filter(|name| **name == names[index])
                .count();
            format!("{} {}", names[index], nth + 1)
        } else {
            names[index].clone()
        };
        let text = if sized {
            tr!(
                "components.taskbar.display.item",
                name = name,
                width = display.width(),
                height = display.height()
            )
        } else {
            name
        };
        choices.push((display.key.clone(), text));
    }
    if !chosen.is_empty() && !displays.iter().any(|display| display.key == chosen) {
        choices.push((
            chosen.to_owned(),
            label("components.taskbar.display.absent"),
        ));
    }
    choices
}

/// The metrics `keys` name (`metric_key`), in turn; names this version
/// does not know are left out.
pub(in crate::frontend) fn metrics_named(keys: &[String]) -> Vec<Metric> {
    keys.iter()
        .filter_map(|key| {
            Metric::ALL
                .into_iter()
                .find(|metric| metric_key(*metric) == key.as_str())
        })
        .collect()
}

/// `saved` (a monitor's order) as a drag on `card` arranged it: its kinds
/// (the drag's list is the card) or one kind's metrics, in `keys`' order.
fn arranged_order(lift: &Lift, card: &str, saved: &[Metric], keys: &[String]) -> Vec<Metric> {
    if lift.list == card {
        let keys = keys.iter().map(String::as_str).collect::<Vec<_>>();
        with_kinds(saved, &keys)
    } else {
        with_metrics(saved, &metrics_named(keys))
    }
}

#[cfg(test)]
mod tests {
    use super::{COMPONENTS, SECTIONS, metrics_named};
    use crate::frontend::monitors::{KINDS, metric_key};
    use crate::settings::Metric;

    #[test]
    fn the_kinds_offer_every_metric_once_in_order() {
        let offered = KINDS
            .iter()
            .flat_map(|(_, metrics)| metrics.iter().copied())
            .collect::<Vec<_>>();
        assert_eq!(offered, Metric::ALL);
        let names = Metric::ALL
            .iter()
            .map(|metric| metric_key(*metric).to_owned())
            .chain(["fps".to_owned()])
            .collect::<Vec<_>>();
        assert_eq!(metrics_named(&names), Metric::ALL);
    }

    #[test]
    fn the_tray_and_the_monitors_are_available_and_the_lookout_is_planned() {
        let keys = COMPONENTS.map(|component| (component.key, component.available));
        assert_eq!(
            keys,
            [
                ("tray", true),
                ("desktop", true),
                ("taskbar", true),
                ("lookout", false)
            ]
        );
    }

    #[test]
    fn each_available_component_has_a_section_before_the_planned_ones() {
        // The thresholds the components share come after them.
        let available = COMPONENTS
            .iter()
            .filter(|component| component.available)
            .map(|component| component.key)
            .chain(["thresholds", "planned"])
            .collect::<Vec<_>>();
        assert_eq!(available, SECTIONS);
    }
}
