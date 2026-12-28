//! Components: the parts of Argus that stay on the desktop outside its
//! window: the desktop monitor, the taskbar monitor, the tray and, as it
//! arrives, the lookout. The monitors have a card each (`monitors`) and
//! their settings in a window of their own (`monitor_editor`), which takes
//! the readings they offer from here; the tray has a section of its
//! settings, and the limits that colour the readings one of their own
//! (`thresholds`); a planned component is listed with what it will be. A
//! list of the sections on the left follows the scroll (`section_rail`).
mod monitors;
mod thresholds;

use super::section_rail::{RailEntry, RailSection, SectionCard};
use super::*;
use crate::frontend::monitors::{
    DeviceOrder, Kind, Monitor, absent_name, arranged, device_kind, devices, main_gpu_key,
    metric_color, metric_key, offered,
};
use crate::frontend::widgets::Tone;
use crate::settings::{Metric, Reading, TrayIcon, TrayMenu, TrayMetric, TrayPatch};

const TRAY_LOOKS: [(&str, TrayIcon); 5] = [
    ("logo", TrayIcon::Logo),
    ("load", TrayIcon::Load),
    ("share", TrayIcon::Share),
    ("number", TrayIcon::Number),
    ("runner", TrayIcon::Runner),
];

fn tray_metric_name(metric: TrayMetric) -> String {
    label(&format!(
        "components.metric.{}.name",
        metric_key(metric.metric())
    ))
}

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
        key: "tray",
        glyph: "TrayIcon",
        available: true,
    },
    Component {
        key: "lookout",
        glyph: "NavTopIcon",
        available: false,
    },
];

/// A row of options: a device, the default one of its kind, or the CPU, the
/// memory and the rest.
pub(in crate::frontend) struct OptionRow {
    /// Its place among the rows of its kind.
    pub id: String,
    pub title: String,
    pub detail: String,
    /// The device its readings name; none for the default.
    pub device: Option<String>,
    /// The device's own key, when the row holds the readings without one
    /// (the main GPU, or the only device of its kind): readings that name it
    /// are checked here too.
    pub alias: Option<String>,
    pub metrics: Vec<Metric>,
}

/// The page's sections, in order: one per available component, the limits
/// their readings share, then the planned ones.
pub(in crate::frontend) const SECTIONS: [&str; 5] =
    ["desktop", "taskbar", "tray", "thresholds", "planned"];
/// The icon of the thresholds' section, which is no component.
const THRESHOLDS_GLYPH: &str = "WarningIcon";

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
    Kinds(Vec<String>, Option<String>),
    /// A kind's metrics in another order, by name (`metric_key`).
    Metrics(Vec<String>),
    /// The display whose taskbar it sits on, by its key; empty for the
    /// primary display.
    Display(String),
    /// The monitor's editor (`monitor_editor`).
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
    /// The device the tab follows when the disks change order.
    pub device: Option<String>,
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
        let desktop = self.monitor_cards(Monitor::Desktop, window, cx);
        let taskbar = self.monitor_cards(Monitor::Taskbar, window, cx);
        let tray = self.tray_cards(window, cx);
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
        let section = |key: &'static str, cards: Vec<SectionCard>| RailSection {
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
            // A monitor's card says itself what it is.
            headed: !matches!(key, "desktop" | "taskbar"),
            cards,
            overlays: Vec::new(),
        };
        let sections = vec![
            section("desktop", desktop),
            section("taskbar", taskbar),
            section("tray", tray),
            section("thresholds", thresholds),
            section("planned", planned),
        ];
        self.section_page(
            "components",
            |this| &mut this.nav.components_rail,
            sections,
            window,
            cx,
        )
    }

    /// Opens the page at a section (`SECTIONS`), as the tray's settings entry
    /// does.
    pub(in crate::frontend) fn open_components(
        &mut self,
        section: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.clear_section_search("components", window, cx);
        self.nav.located = None;
        if let Some(index) = SECTIONS.iter().position(|key| *key == section) {
            self.nav.components_rail.open_at(index);
        }
        if self.nav.page != Page::Components {
            self.act(FrontendAction::Page(Page::Components), window, cx);
        }
        cx.notify();
    }

    /// The same choices are offered in onboarding and on the components page.
    pub(in crate::frontend) fn tray_selects(
        &self,
        prefix: &str,
        cx: &mut Context<Self>,
    ) -> (AnyElement, AnyElement) {
        let settings = &self.held.settings;
        let icon = self.select(
            format!("{prefix}-trayIcon"),
            label("components.tray.icon.title"),
            TRAY_LOOKS
                .iter()
                .map(|(name, _)| label(&format!("components.tray.icon.{name}")))
                .collect(),
            TRAY_LOOKS
                .iter()
                .position(|(_, value)| *value == settings.tray_icon),
            false,
            |this, index, window, cx| {
                this.request(
                    crate::app_command::AppCommand::SetTray(TrayPatch {
                        icon: Some(TRAY_LOOKS[index].1),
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
        let metrics = TrayMetric::ALL
            .into_iter()
            .filter(|m| {
                *m != TrayMetric::Npu
                    || *m == settings.tray_metric
                    || self
                        .snapshot
                        .as_ref()
                        .is_some_and(|s| !s.hardware.npus.is_empty())
            })
            .collect::<Vec<_>>();
        let metric = self.select_superseded(
            format!("{prefix}-trayMetric"),
            label("components.tray.metric.title"),
            metrics.iter().copied().map(tray_metric_name).collect(),
            metrics
                .iter()
                .position(|value| *value == settings.tray_metric),
            settings.tray_icon == TrayIcon::Logo,
            move |this, index, window, cx| {
                this.request(
                    crate::app_command::AppCommand::SetTray(TrayPatch {
                        metric: Some(metrics[index]),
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
        (icon, metric)
    }

    /// Whether the tray icon shows, its look, reading, hover card and hints,
    /// what a right click opens, and whether closing the window keeps Argus
    /// running in the background. Hiding the icon asks first (`hideTray`)
    /// only when nothing but starting Argus again would open the window;
    /// while it is hidden the settings that go with it fold away. The hover
    /// card's hints fold away while it is off. The descriptions of the icon
    /// and of closing the window say what closing does as set.
    fn tray_cards(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Vec<SectionCard> {
        let settings = &self.held.settings;
        let (visible, look, menu, card_on, hints, resident) = (
            settings.tray_visible,
            settings.tray_icon,
            settings.tray_menu,
            settings.tray_card,
            settings.tray_card_hints,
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
        let (icon, metric) = self.tray_selects("setting", cx);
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
            card_on,
            |card| {
                crate::app_command::AppCommand::SetTray(TrayPatch {
                    card: Some(card),
                    ..TrayPatch::default()
                })
            },
            window,
            cx,
        );
        let hints = self.setting_toggle(
            "trayCardHints",
            "components.tray.card.hints.title",
            hints,
            |hints| {
                crate::app_command::AppCommand::SetTray(TrayPatch {
                    card_hints: Some(hints),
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
        // Keep both controls in reach when searching for a style or a metric.
        let icon_terms: Vec<_> = TRAY_LOOKS
            .iter()
            .map(|(name, _)| label(&format!("components.tray.icon.{name}")))
            .chain(TrayMetric::ALL.into_iter().map(tray_metric_name))
            .chain([
                label("components.tray.icon.title"),
                label("components.tray.metric.title"),
            ])
            .collect();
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
        // The settings that need a visible icon fold away with it.
        vec![
            shown,
            self.setting_text(
                "trayIcon",
                "TrayIcon",
                "components.tray.icon.title",
                "components.tray.icon.desc",
                vec![icon],
            )
            .with_terms(icon_terms.iter().cloned())
            .folded("trayIcon", visible),
            self.setting_text(
                "trayMetric",
                "PulseIcon",
                "components.tray.metric.title",
                if look == TrayIcon::Runner {
                    "components.tray.metric.runner"
                } else {
                    "components.tray.metric.desc"
                },
                vec![metric],
            )
            .with_terms(icon_terms)
            .folded("trayMetric", visible),
            self.setting_text(
                "trayCard",
                "PointerIcon",
                "components.tray.card.title",
                "components.tray.card.desc",
                vec![card],
            )
            .folded("trayCard", visible),
            self.setting_text(
                "trayCardHints",
                "PointerIcon",
                "components.tray.card.hints.title",
                "components.tray.card.hints.desc",
                vec![hints],
            )
            .folded("trayCardHints", visible && card_on),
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
    pub(in crate::frontend) fn option_rows(
        &self,
        kind: &Kind,
        chosen: &[Reading],
    ) -> Vec<OptionRow> {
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
            many if kind == "npu" => {
                let mut rows = Vec::new();
                if chosen
                    .iter()
                    .any(|r| r.metric == Metric::Npu && r.device.is_none())
                {
                    rows.push(row(group.into(), group_title, String::new(), None));
                }
                rows.extend(many.iter().enumerate().map(|(index, d)| {
                    row(
                        format!("npu-{index}"),
                        d.detail.clone(),
                        d.title.clone(),
                        Some(d.key.clone()),
                    )
                }));
                rows
            }
            // A disk selected by key stays distinct from the smart entry
            // when the remaining drives are unplugged.
            [only]
                if kind != "disk"
                    || !chosen.iter().any(|reading| {
                        device_kind(reading.metric) == Some("disk")
                            && reading.device.as_deref() == Some(only.key.as_str())
                    }) =>
            {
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
    pub(in crate::frontend) fn toggled(
        &self,
        chosen: &[Reading],
        order: &[Metric],
        positions: &DeviceOrder,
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
        let next = positions
            .readings(self.snapshot.as_deref(), order, next)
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
        let positions = DeviceOrder::saved(order, chosen);
        let cut = crate::shell::taskbar_cut();
        let option = |row: &OptionRow, metric: Metric, text: String, tip: String| {
            let (reading, on, readings) = self.toggled(chosen, order, &positions, row, metric);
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
            let mut rows = self.option_rows(&kind, chosen);
            if group == "disk" {
                rows.sort_by_cached_key(|row| positions.disk_rank(row.device.as_deref()));
            }
            let sortable = !(rows.len() > 1 && rows.iter().all(|row| row.metrics.len() == 1));
            let devices = match rows.as_slice() {
                [] => continue,
                [row] => vec![PanelDevice {
                    device: row.device.clone(),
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
                    device: None,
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
                            device: row.device.clone(),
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
            return Some(TaskbarChoice::Kinds(list(keys), None));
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
                ("desktop", true),
                ("taskbar", true),
                ("tray", true),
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
