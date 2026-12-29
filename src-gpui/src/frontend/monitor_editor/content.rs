//! What a monitor shows, in its editor: the readings each device offers, to
//! show or not, and the names and the looks that the card of a reading or of
//! a group sets.
use super::arrange::Subject;
use super::names::{Name, Named};
use super::*;
use crate::frontend::layout::anchor_probe;
use crate::frontend::monitors::{
    DeviceOrder, Kind, arranged, metric_key, option_name, sensor_backed,
};
use crate::frontend::pages::components::OptionRow;
use crate::settings::{DeskArrange, DeskGraph, DeskStyle, DesktopMonitor, desk_name_of};
use argus_view_logic::desk_blocks::Block;

const CHIP_GAP: f32 = 6.;
const GRAPHS: [DeskGraph; 3] = [DeskGraph::Curve, DeskGraph::Bar, DeskGraph::None];
const ARRANGES: [(&str, DeskArrange); 3] = [
    ("lead", DeskArrange::Lead),
    ("side", DeskArrange::Side),
    ("lines", DeskArrange::Lines),
];

/// A reading of a device, to show or not.
pub(super) struct Choice {
    pub metric: Metric,
    pub reading: Reading,
    /// The same reading under the device's own key, where it can also be
    /// saved so (`OptionRow::alias`).
    alias: Option<Reading>,
    pub text: String,
    pub on: bool,
    /// The monitor's readings with this one added or taken away.
    pub next: Vec<String>,
}

impl Choice {
    fn is(&self, reading: &Reading) -> bool {
        self.saved_as().any(|of| of == reading)
    }

    /// What the monitor can have it saved as.
    pub(super) fn saved_as(&self) -> impl Iterator<Item = &Reading> {
        std::iter::once(&self.reading).chain(&self.alias)
    }
}

/// A device in the list, or one that can be added to it.
pub(super) struct Device {
    /// What its settings are kept under (`Reading::device_key`).
    pub key: String,
    /// The kind that supplies its choices and their order.
    pub kind: &'static str,
    pub title: String,
    /// What tells it apart, for its tip.
    pub detail: String,
    pub metric: Metric,
    pub choices: Vec<Choice>,
}

impl Device {
    fn drag_key(&self) -> &str {
        if self.kind == "disk" {
            &self.key
        } else {
            self.kind
        }
    }

    pub(super) fn shown(&self) -> bool {
        self.choices.iter().any(|choice| choice.on)
    }
}

/// The devices of `rows`, options of one kind: a row's readings go to one
/// device each unless their blocks on the desktop differ (the battery, the
/// time since the start), and rows that share one (the fans) become its
/// readings.
fn gathered(
    kind: &'static str,
    rows: &[OptionRow],
    choice: impl Fn(&OptionRow, Metric) -> Choice,
) -> Vec<Device> {
    let mut devices: Vec<Device> = Vec::new();
    for row in rows {
        for &metric in &row.metrics {
            let choice = choice(row, metric);
            let key = choice.reading.device_key();
            if let Some(device) = devices.iter_mut().find(|device| device.key == key) {
                device.choices.push(choice);
            } else {
                devices.push(Device {
                    key,
                    kind,
                    title: row.title.clone(),
                    detail: row.detail.clone(),
                    metric,
                    choices: vec![choice],
                });
            }
        }
    }
    let sundry = kind == "other";
    for device in &mut devices {
        if sundry {
            // They share a row: named for themselves.
            device.title = label(&format!(
                "components.metric.{}.name",
                metric_key(device.metric)
            ));
        } else if device.metric == Metric::BoardFan {
            device.title = label("components.metric.boardFan.short");
            device.detail = String::new();
        }
    }
    devices
}

/// The name of `usual`, a block without names of its own.
fn title_field(usual: &Block) -> Name {
    Name {
        of: Named::DeskDevice,
        key: usual.key.clone(),
        caption: label("components.editor.card.name"),
        usual: usual.title.clone(),
    }
}

/// What tests know the bar about the kernel sensors by.
pub(super) fn sensors_bar(monitor: Monitor) -> &'static str {
    match monitor {
        Monitor::Taskbar => "taskbar-sensors",
        Monitor::Desktop => "desk-sensors",
    }
}

/// What leads the chip of a reading that could show, and of one that does.
const READING: [&str; 2] = ["PlusIcon", "CheckIcon"];

impl Desktop {
    /// The devices `monitor` shows or can show, in its order.
    pub(super) fn editor_devices(&self, monitor: Monitor) -> Vec<Device> {
        let (chosen, order) = self.monitor_readings(monitor);
        let positions = DeviceOrder::saved(order, chosen);
        let mut devices = arranged(order)
            .iter()
            .flat_map(|kind: &Kind| {
                let rows = self.option_rows(kind, chosen);
                let rows_differ = rows.len() > 1 && kind.key == "board";
                gathered(kind.key, &rows, |row, metric| {
                    let (reading, on, next) = self.toggled(chosen, order, &positions, row, metric);
                    Choice {
                        metric,
                        reading,
                        alias: row
                            .alias
                            .clone()
                            .map(|device| Reading::of(metric, Some(device))),
                        text: if rows_differ {
                            row.title.clone()
                        } else {
                            option_name(metric)
                        },
                        on,
                        next,
                    }
                })
            })
            .collect::<Vec<_>>();
        devices.sort_by_key(|device| positions.rank(device.drag_key()));
        devices
    }

    /// What `monitor` shows, in its order, each kind of device named once,
    /// and how many devices they are.
    pub(in crate::frontend) fn monitor_shows(&self, monitor: Monitor) -> (Vec<String>, usize) {
        let mut names: Vec<String> = Vec::new();
        let mut count = 0;
        for device in self.editor_devices(monitor) {
            if !device.shown() {
                continue;
            }
            count += 1;
            let name = match device.kind {
                // Named for themselves in the list already.
                "board" | "other" => device.title,
                kind => label(&format!("components.metric.{kind}.name")),
            };
            if !names.contains(&name) {
                names.push(name);
            }
        }
        (names, count)
    }

    /// The device `reading` is of, and which of its choices it is.
    pub(super) fn device_of(&self, monitor: Monitor, reading: &Reading) -> Option<(Device, usize)> {
        self.editor_devices(monitor).into_iter().find_map(|device| {
            let at = device
                .choices
                .iter()
                .position(|choice| choice.is(reading))?;
            Some((device, at))
        })
    }

    pub(super) fn device_test_state(&self, monitor: Monitor) -> Value {
        let devices = self.editor_devices(monitor);
        let (shown, more): (Vec<_>, Vec<_>) = devices.iter().partition(|device| device.shown());
        json!({
            "shown": shown.iter().map(|device| json!({
                "key": device.key,
                "readings": device.choices.iter().filter(|choice| choice.on)
                    .map(|choice| choice.reading.text()).collect::<Vec<_>>(),
            })).collect::<Vec<_>>(),
            "more": more.iter().map(|device| &device.key).collect::<Vec<_>>(),
        })
    }

    /// The readings of `device`: a click shows one or no longer does, and one
    /// not shown can be dragged to where it is to go.
    pub(super) fn reading_chips(
        &self,
        monitor: Monitor,
        device: &Device,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let chips = device.choices.iter().map(|choice| {
            let id = SharedString::from(format!("reading-{}", choice.reading.text()));
            let sensors = sensor_backed(choice.metric)
                && self
                    .preview_gauges(std::slice::from_ref(&choice.reading))
                    .first()
                    .is_some_and(|gauge| self.needs_sensors(gauge));
            let name = choice.text.clone();
            let next = choice.next.clone();
            let of = device.key.clone();
            let offered = (!choice.on).then(|| choice.reading.clone());
            self.toggle_chip(id.clone(), READING, name.clone(), choice.on)
                .accessibility_label(if sensors {
                    format!("{} {name} {}", device.title, label("common.sensorGap.tag"))
                } else {
                    format!("{} {name}", device.title)
                })
                .when(sensors, |chip| {
                    chip.child(self.sensor_mark(format!("{id}-sensors").into()))
                })
                .children(self.editor_anchor(id))
                .when_some(offered, |chip, reading| self.droppable(chip, reading, cx))
                .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                    if this.click_dropped(event) {
                        return;
                    }
                    // Its row stays with the last of its readings taken off.
                    if !this.editor.listed.contains(&of) {
                        this.editor.listed.push(of.clone());
                    }
                    this.choose_metrics(monitor, next.clone(), window, cx);
                }))
        });
        let chips = chips.collect::<Vec<_>>();
        div()
            .flex()
            .flex_wrap()
            .gap(px(CHIP_GAP))
            .children(chips)
            .into_any_element()
    }

    /// Has `chip`, which stands for `reading`, dragged to the monitor or to
    /// one of its groups.
    pub(super) fn droppable(&self, chip: Button, reading: Reading, cx: &Context<Self>) -> Button {
        chip.on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                let name = this.full_name(&reading);
                this.take_hold(Subject::Reading(reading.clone()), name, event.position, cx);
            }),
        )
    }

    /// The devices the monitor does not show: a click adds one with its
    /// first reading.
    pub(super) fn more_devices(
        &self,
        monitor: Monitor,
        more: &[Device],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let add = label("components.editor.add");
        let chips = more.iter().map(|device| {
            let id = SharedString::from(format!("add-{}", device.key));
            let first = &device.choices[0];
            let next = first.next.clone();
            let detail = device.detail.clone();
            let chip = self
                .btn_small(
                    id.clone(),
                    device.title.clone(),
                    Some("PlusIcon"),
                    Tone::Plain,
                )
                .relative()
                .h(px(super::parts::CHIP))
                .flex_none()
                .max_w_full()
                .accessibility_label(format!("{add}: {}", device.title))
                .when(!detail.is_empty(), |chip| {
                    chip.tooltip(move |window, cx| widgets::tooltip(detail.clone(), window, cx))
                })
                .children(self.editor_anchor(id));
            self.droppable(chip, first.reading.clone(), cx)
                .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                    if !this.click_dropped(event) {
                        this.choose_metrics(monitor, next.clone(), window, cx);
                    }
                }))
        });
        let chips = chips.collect::<Vec<_>>();
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(CHIP_GAP))
            .mt(px(-4.))
            .child(
                div()
                    .flex_none()
                    .mr(px(4.))
                    .text_color(self.nav.palette.muted)
                    .child(add.clone()),
            )
            .children(chips)
            .into_any_element()
    }

    // ---- Of a card ---------------------------------------------------------

    /// The block of the desktop monitor's group at `group`, as it is and as
    /// it would be without names of its own; none in a style without blocks.
    fn group_block(&self, group: usize) -> Option<(Block, Block)> {
        let look = &self.held.settings.desktop_monitor;
        if !look.style.blocks() {
            return None;
        }
        let usual = DesktopMonitor {
            titles: Default::default(),
            names: Default::default(),
            ..look.clone()
        };
        let of = |look: &DesktopMonitor| self.desk_blocks(look).into_iter().nth(group);
        of(look).zip(of(&usual))
    }

    /// The names that can be given to `reading`, of the group at `group`: on
    /// the desktop where its style shows them, on the taskbar a pair's and
    /// those of its rates.
    pub(super) fn reading_fields(
        &self,
        monitor: Monitor,
        group: usize,
        reading: &Reading,
    ) -> Names {
        let paired = reading.rate.is_none() && reading.metric.paired();
        let halves = if paired {
            reading.halves()
        } else {
            vec![reading.clone()]
        };
        let caption = |half: &Reading| {
            arrange::rate_name(half).unwrap_or_else(|| label("components.editor.card.name"))
        };
        let settings = &self.held.settings;
        let key = reading.text();
        let (fields, swapped) =
            match monitor {
                Monitor::Taskbar => {
                    let look = &settings.taskbar_monitor;
                    let usual = self.usual_name(&key);
                    let name = look.names.get(&key).unwrap_or(&usual).clone();
                    let mut fields = vec![Name {
                        of: Named::Taskbar,
                        key: key.clone(),
                        caption: label("components.editor.card.name"),
                        usual,
                    }];
                    let gauges = self.preview_gauges(std::slice::from_ref(reading));
                    let marks = gauges.iter().flat_map(|gauge| &gauge.parts);
                    // Each of a pair goes by the pair's name and its mark.
                    fields.extend(halves.iter().zip(marks).filter(|_| paired).map(
                        |(half, part)| Name {
                            of: Named::Taskbar,
                            key: half.text(),
                            caption: caption(half),
                            usual: format!("{name}{}", part.mark),
                        },
                    ));
                    (fields, &look.swapped)
                }
                Monitor::Desktop => {
                    let look = &settings.desktop_monitor;
                    let fields = self.group_block(group).map(|(block, usual)| {
                        // One that stands under the group's name alone goes by
                        // that.
                        let lead = &usual.main[0];
                        let bare = usual.main.len() == 1
                            && lead.key == desk_name_of(reading, 0)
                            && lead.mark.is_empty()
                            && (block.arrange == DeskArrange::Lead
                                || look.style == DeskStyle::Matrix);
                        if bare {
                            return vec![title_field(&usual)];
                        }
                        let fields = halves.iter().filter_map(|half| {
                            let key = desk_name_of(half, 0);
                            let usual = usual.cells().find(|value| value.key == key)?;
                            Some(Name {
                                of: Named::DeskValue,
                                key,
                                caption: caption(half),
                                usual: usual.name.clone(),
                            })
                        });
                        fields.collect()
                    });
                    (fields.unwrap_or_default(), &look.swapped)
                }
            };
        let pair = paired.then(|| (key.clone(), swapped.contains(&key)));
        Names { fields, pair }
    }

    /// The name of the group at `group`, where the monitor shows one.
    pub(super) fn group_field(&self, monitor: Monitor, group: usize) -> Names {
        let block = match monitor {
            Monitor::Desktop => self.group_block(group),
            Monitor::Taskbar => None,
        };
        Names {
            fields: block.iter().map(|(_, usual)| title_field(usual)).collect(),
            pair: None,
        }
    }

    /// How the tile of the group at `group` sets out its values, what it
    /// draws beside them, and in a panel whether it takes the room of two.
    pub(super) fn block_parts(&self, group: usize, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let look = &self.held.settings.desktop_monitor;
        if look.style != DeskStyle::Tiles {
            return Vec::new();
        }
        let Some((block, _)) = self.group_block(group) else {
            return Vec::new();
        };
        let panel = look.layout == DeskLayout::Panel;
        let mut parts = Vec::new();
        if panel && block.cells().count() > 1 {
            let ways = ARRANGES.map(|(name, way)| {
                (
                    label(&format!("components.desktop.arrange.{name}")),
                    MonitorPatch::Desktop(DesktopMonitorPatch {
                        arranges: Some([(block.key.clone(), Some(way))].into()),
                        ..Default::default()
                    }),
                    block.arrange == way,
                )
            });
            let ways = self.monitor_segments(
                format!("setting-desktopArrange-{}", block.key),
                ways.into(),
                cx,
            );
            parts.push(self.card_part("components.desktop.arrange.title", ways));
        }
        let graphs = self.desk_graphs(
            format!("setting-desktopGraph-{}", block.key),
            block.graph,
            Some(&block.key),
            cx,
        );
        parts.push(self.card_part("components.editor.device.graph", graphs));
        if panel {
            let widths = [("single", false), ("double", true)].map(|(name, wide)| {
                (
                    label(&format!("components.editor.device.{name}")),
                    MonitorPatch::Desktop(DesktopMonitorPatch {
                        widen: Some([(block.key.clone(), wide)].into()),
                        ..Default::default()
                    }),
                    block.wide == wide,
                )
            });
            let widths = self.monitor_segments(
                format!("setting-desktopWide-{}", block.key),
                widths.into(),
                cx,
            );
            parts.push(self.card_part("components.desktop.width.title", widths));
        }
        parts
    }

    /// ⇅ for a pair of rates: which of the two comes first.
    pub(super) fn swap_button(
        &self,
        monitor: Monitor,
        key: String,
        on: bool,
        cx: &Context<Self>,
    ) -> Button {
        let p = self.nav.palette;
        let tip = label("components.desktop.devices.swap");
        let id = SharedString::from(format!("swap-{key}"));
        self.btn_small(id.clone(), "", Some("SwapIcon"), Tone::Ghost)
            .relative()
            .flex_none()
            .accessibility_label(tip.clone())
            .aria_toggled(if on { Toggled::True } else { Toggled::False })
            .tooltip(move |window, cx| widgets::tooltip(tip.clone(), window, cx))
            .when(on, |swap| {
                swap.text_color(p.accent).bg(p.accent.opacity(0.12))
            })
            .child(anchor_probe(id, self.nav.anchors.clone()))
            .on_click(cx.listener(move |this, _, window, cx| {
                // This pair alone: another turned just before and not saved
                // (its save failed) is not saved with it.
                let swap = Some([(key.clone(), !on)].into());
                let patch = match monitor {
                    Monitor::Desktop => MonitorPatch::Desktop(DesktopMonitorPatch {
                        swap,
                        ..Default::default()
                    }),
                    Monitor::Taskbar => MonitorPatch::Taskbar(TaskbarMonitorPatch {
                        swap,
                        ..Default::default()
                    }),
                };
                this.change_monitor(patch, window, cx);
            }))
    }

    /// What tiles draw beside their values: of every device, or of the one
    /// whose settings are kept under `device`.
    pub(super) fn desk_graphs(
        &self,
        id: impl Into<SharedString>,
        chosen: DeskGraph,
        device: Option<&str>,
        cx: &Context<Self>,
    ) -> AnyElement {
        self.monitor_segments(
            id,
            GRAPHS
                .iter()
                .map(|&graph| {
                    let patch = match device {
                        None => DesktopMonitorPatch {
                            graph: Some(graph),
                            ..Default::default()
                        },
                        Some(device) => DesktopMonitorPatch {
                            graphs: Some([(device.to_owned(), Some(graph))].into()),
                            ..Default::default()
                        },
                    };
                    (
                        label(&format!("components.desktop.graph.{}", String::from(graph))),
                        MonitorPatch::Desktop(patch),
                        graph == chosen,
                    )
                })
                .collect(),
            cx,
        )
    }
}

/// The names a card sets, and the pair of rates it is of (the key it is
/// swapped under, and whether it is).
#[derive(Default)]
pub(super) struct Names {
    pub fields: Vec<Name>,
    pub pair: Option<(String, bool)>,
}

#[cfg(test)]
mod tests {
    use super::{Choice, gathered};
    use crate::frontend::pages::components::OptionRow;
    use crate::settings::{Metric, Reading};

    fn row(title: &str, device: Option<&str>, metrics: &[Metric]) -> OptionRow {
        OptionRow {
            title: title.into(),
            detail: String::new(),
            device: device.map(str::to_owned),
            alias: None,
            metrics: metrics.to_vec(),
        }
    }

    fn devices(kind: &'static str, rows: &[OptionRow]) -> Vec<(String, usize)> {
        gathered(kind, rows, |row, metric| Choice {
            metric,
            reading: Reading::of(metric, row.device.clone()),
            alias: None,
            text: String::new(),
            on: false,
            next: Vec::new(),
        })
        .into_iter()
        .map(|device| (device.key, device.choices.len()))
        .collect()
    }

    /// A device a row, but the battery and the time since the start, which
    /// share one, and the fans, each with one of its own.
    #[test]
    fn options_gather_into_the_devices_the_monitor_draws() {
        let disk = [Metric::Disk, Metric::DiskActive, Metric::DiskTemperature];
        assert_eq!(
            devices(
                "disk",
                &[row("disk", None, &disk), row("disk-0", Some("C:"), &disk)]
            ),
            [("disk".to_owned(), 3), ("disk@C:".to_owned(), 3)]
        );
        assert_eq!(
            devices(
                "other",
                &[row(
                    "other",
                    None,
                    &[Metric::Battery, Metric::BatteryPower, Metric::Uptime]
                )]
            ),
            [("battery".to_owned(), 2), ("uptime".to_owned(), 1)]
        );
        assert_eq!(
            devices(
                "board",
                &[
                    row("board", None, &[Metric::BoardFan]),
                    row("board-0", Some("fan:0"), &[Metric::BoardFan]),
                    row("board-1", Some("fan:1"), &[Metric::BoardFan]),
                ]
            ),
            [("fan".to_owned(), 3)]
        );
    }
}
