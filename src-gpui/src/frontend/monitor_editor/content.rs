//! What a monitor shows, in its editor: a list of its devices, each with the
//! readings shown of it, and under the list the devices that can be added.
//! A click on a device opens its settings in the list, one device's at a
//! time: its readings, what it and they are called, and for a tile what it
//! draws. Each disk moves independently, the other devices by kind. A
//! device's readings can also be dragged among themselves.
use super::names::{Name, Named};
use super::*;
use crate::frontend::layout::anchor_probe;
use crate::frontend::monitors::{
    DeviceOrder, Kind, arranged, metric_color, metric_key, sensor_backed, with_metrics,
};
use crate::frontend::pages::components::{OptionRow, metrics_named};
use crate::frontend::reorder::{Flow, Lift, Lifted, Unseen};
use crate::frontend::shift;
use crate::settings::{DeskGraph, DeskStyle, DesktopMonitor};
use argus_view_logic::desk_blocks::{Block, Cell as BlockValue, block_key};

/// The list the devices are dragged in; a device's readings
/// are in `LIST/<kind>`.
const LIST: &str = "editor-devices";
/// A device's line in the list.
const LINE: f32 = 43.;
/// Where its settings start under it: at its name.
const INDENT: f32 = 47.;
const CHIP_GAP: f32 = 6.;
const GRAPHS: [DeskGraph; 3] = [DeskGraph::Curve, DeskGraph::Bar, DeskGraph::None];

/// A reading of a device, to show or not.
pub(super) struct Choice {
    pub metric: Metric,
    pub reading: Reading,
    /// The same reading under the device's own key, where it can also be
    /// saved so (`OptionRow::alias`).
    alias: Option<Reading>,
    /// The row of options it is of: readings are dragged within one.
    row: String,
    pub text: String,
    pub on: bool,
    /// The monitor's readings with this one added or taken away.
    pub next: Vec<String>,
}

impl Choice {
    pub(super) fn is(&self, reading: &Reading) -> bool {
        *reading == self.reading || Some(reading) == self.alias.as_ref()
    }
}

/// A device in the list, or one that can be added to it.
pub(super) struct Device {
    /// What its settings are kept under (`desk_blocks::block_key`).
    pub key: String,
    /// The kind that supplies its choices and their order.
    kind: &'static str,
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

    /// The names of the readings shown.
    fn summary(&self) -> String {
        let shown = self
            .choices
            .iter()
            .filter(|choice| choice.on)
            .map(|choice| choice.text.as_str())
            .collect::<Vec<_>>();
        if shown.is_empty() {
            label("components.editor.nothing")
        } else {
            shown.join(&label("common.listSeparator"))
        }
    }

    /// Several of the readings are of one metric (the motherboard's fans):
    /// their order is the sensors'.
    fn sortable(&self) -> bool {
        self.choices.len() > 1 && self.choices.iter().all(|c| c.row == self.choices[0].row)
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
            let key = block_key(&choice.reading);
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

/// The values of `block` a name can be given to, each with `usual`'s: all
/// but one that the device's own name stands for.
fn named_values<'a>(block: &'a Block, usual: &'a Block) -> Vec<(&'a BlockValue, &'a BlockValue)> {
    let skipped = usize::from(block.main.len() == 1);
    block
        .main
        .iter()
        .zip(&usual.main)
        .skip(skipped)
        .chain(block.rest.iter().zip(&usual.rest))
        .collect()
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
    /// The devices `monitor` shows or can show, in its order and as a drag
    /// has arranged them so far.
    pub(super) fn editor_devices(&self, monitor: Monitor) -> Vec<Device> {
        let (chosen, order) = self.monitor_readings(monitor);
        let lift = self.perf.readings_order.lifted(LIST);
        let positions = match &lift {
            Some(lift) if lift.list == LIST => DeviceOrder::from_keys(order, &lift.order),
            _ => DeviceOrder::saved(order, chosen),
        };
        let kinds = match &lift {
            Some(lift) if lift.list != LIST => {
                arranged(&with_metrics(order, &metrics_named(&lift.order)))
            }
            _ => arranged(order),
        };
        let mut devices = kinds
            .iter()
            .flat_map(|kind: &Kind| {
                let rows = self.option_rows(kind, chosen);
                let rows_differ = rows.len() > 1 && kind.key == "board";
                gathered(kind.key, &rows, |row, metric| {
                    let (reading, on, next) = self.toggled(chosen, order, &positions, row, metric);
                    Choice {
                        metric,
                        reading,
                        alias: row.alias.clone().map(|device| Reading {
                            metric,
                            device: Some(device),
                        }),
                        row: row.id.clone(),
                        text: if rows_differ {
                            row.title.clone()
                        } else {
                            label(&format!("components.metric.{}.option", metric_key(metric)))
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

    /// Every reading of `device`, as saved: what marks it on the stage.
    pub(super) fn device_readings(&self, monitor: Monitor, device: &str) -> Vec<String> {
        self.editor_devices(monitor)
            .into_iter()
            .find(|of| of.key == device)
            .map(|device| {
                device
                    .choices
                    .into_iter()
                    .flat_map(|choice| std::iter::once(choice.reading).chain(choice.alias))
                    .map(|reading| reading.text())
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Every reading `monitor` shows or can show, as saved, with its device's
    /// name and its own.
    pub(super) fn reading_names(&self, monitor: Monitor) -> Vec<(String, String, String)> {
        self.editor_devices(monitor)
            .into_iter()
            .flat_map(|device| {
                let title = device.title;
                device.choices.into_iter().flat_map(move |choice| {
                    let (title, text) = (title.clone(), choice.text);
                    std::iter::once(choice.reading)
                        .chain(choice.alias)
                        .map(move |reading| (reading.text(), title.clone(), text.clone()))
                })
            })
            .collect()
    }

    /// Every reading of the device `reading` (as saved) is of.
    pub(super) fn readings_beside(&self, monitor: Monitor, reading: &str) -> Vec<String> {
        let names = Reading::parse(reading)
            .and_then(|reading| self.device_of(monitor, &reading))
            .map(|(device, _)| self.device_readings(monitor, &device.key));
        names.unwrap_or_default()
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

    /// What `monitor` shows without `device`.
    fn readings_without(&self, monitor: Monitor, device: &Device) -> Vec<String> {
        let (chosen, _) = self.monitor_readings(monitor);
        chosen
            .iter()
            .filter(|reading| !device.choices.iter().any(|choice| choice.is(reading)))
            .map(Reading::text)
            .collect()
    }

    /// Takes off what is clicked on the stage: `reading` from the taskbar,
    /// from the desktop the device it is of. The stage says so, with the way
    /// back.
    pub(super) fn take_off(&mut self, reading: &str, window: &mut Window, cx: &mut Context<Self>) {
        let monitor = self.editor.subject;
        let Some((device, at)) =
            Reading::parse(reading).and_then(|reading| self.device_of(monitor, &reading))
        else {
            return;
        };
        let choice = &device.choices[at];
        let (left, name) = match monitor {
            Monitor::Desktop => (
                self.readings_without(monitor, &device),
                device.title.clone(),
            ),
            Monitor::Taskbar if choice.on => (
                choice.next.clone(),
                format!("{} {}", device.title, choice.text),
            ),
            Monitor::Taskbar => return,
        };
        self.editor.card = None;
        self.choose_metrics(monitor, left, window, cx);
        self.say(tr!("components.editor.said.removed", name = name), cx);
    }

    /// The devices `monitor` shows as they are arranged, those that move
    /// together once.
    fn arranged_devices(&self, monitor: Monitor) -> Vec<String> {
        let mut keys = self
            .editor_devices(monitor)
            .iter()
            .filter(|device| device.shown())
            .map(|device| device.drag_key().to_owned())
            .collect::<Vec<_>>();
        keys.dedup();
        keys
    }

    /// Whether the device `reading` is of has another before it, and after.
    pub(super) fn ways_to_move(&self, monitor: Monitor, reading: &Reading) -> [bool; 2] {
        let keys = self.arranged_devices(monitor);
        let at = self
            .device_of(monitor, reading)
            .and_then(|(device, _)| keys.iter().position(|key| key == device.drag_key()));
        at.map_or([false; 2], |at| [at > 0, at + 1 < keys.len()])
    }

    /// Moves the device `reading` (as saved) is of past the one before it,
    /// or the one after.
    pub(super) fn move_device(
        &mut self,
        reading: &str,
        before: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let monitor = self.editor.subject;
        let mut keys = self.arranged_devices(monitor);
        let at = Reading::parse(reading)
            .and_then(|reading| self.device_of(monitor, &reading))
            .and_then(|(device, _)| keys.iter().position(|key| key == device.drag_key()));
        let Some(at) = at else {
            return;
        };
        let to = if before {
            at.checked_sub(1)
        } else {
            Some(at + 1).filter(|to| *to < keys.len())
        };
        if let Some(to) = to {
            keys.swap(at, to);
            self.arrange_devices(monitor, &keys, window, cx);
            self.notify_editor(cx);
        }
    }

    /// Has `monitor` show its devices in the order of `keys`.
    fn arrange_devices(
        &mut self,
        monitor: Monitor,
        keys: &[String],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (_, saved) = self.monitor_readings(monitor);
        let order = DeviceOrder::kinds(saved, keys);
        let positions = DeviceOrder::from_keys(&order, keys);
        self.arrange_readings(monitor, order, positions, window, cx);
    }

    /// Opens the settings of the device `reading` (as saved) is of.
    pub(super) fn open_device_of(
        &mut self,
        monitor: Monitor,
        reading: &str,
        cx: &mut Context<Self>,
    ) {
        let Some(reading) = Reading::parse(reading) else {
            return;
        };
        let device = self
            .editor_devices(monitor)
            .into_iter()
            .find(|device| device.choices.iter().any(|choice| choice.is(&reading)))
            .map(|device| device.key);
        if device.is_some() {
            self.show_sheet(Sheet::Order, cx);
            self.editor.device = device;
            self.editor.reveal.set(true);
            self.notify_editor(cx);
        }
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

    /// The devices `monitor` shows, and those it can: under them or, with
    /// `apart`, for a column of their own.
    pub(super) fn device_list(
        &mut self,
        monitor: Monitor,
        apart: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Vec<AnyElement>, Vec<AnyElement>) {
        let now = Instant::now();
        let lift = self.perf.readings_order.lifted(LIST);
        // Let go where nothing takes the drop: it ends all the same.
        if lift.is_some() && !cx.has_active_drag() {
            cx.defer_in(window, move |this, window, cx| {
                this.finish_list_drag(monitor, window, cx)
            });
        }
        if self.perf.readings_order.moving(now) {
            window.request_animation_frame();
        }
        let open = self.editor.device.clone();
        // The one open stays in the list with none of its readings chosen,
        // so that the last can be taken away for another.
        let (listed, more): (Vec<_>, Vec<_>) = self
            .editor_devices(monitor)
            .into_iter()
            .partition(|device| device.shown() || open.as_ref() == Some(&device.key));
        let opened = listed
            .iter()
            .find(|device| open.as_ref() == Some(&device.key));
        let names = opened.map_or_else(Names::default, |device| self.device_names(monitor, device));
        self.sync_names(&names.fields, window, cx);
        let details = opened.map(|device| self.device_details(monitor, device, &names, window, cx));
        let card = self.device_card(monitor, &listed, details, lift, window, cx);
        let (chosen, _) = self.monitor_readings(monitor);
        let sensors = self.chosen_sensor_bar(sensors_bar(monitor), chosen, cx);
        let mut parts = Vec::new();
        parts.extend(sensors);
        parts.push(card);
        if more.is_empty() {
            return (parts, Vec::new());
        }
        let more = self.more_devices(monitor, &more, apart, cx);
        if apart {
            return (parts, vec![more]);
        }
        parts.push(more);
        (parts, Vec::new())
    }

    /// The list: a line for each device. Lines with the same drag key move
    /// together. The settings under a line are not part of what is
    /// dragged: a press in a name's box selects its text.
    fn device_card(
        &self,
        monitor: Monitor,
        listed: &[Device],
        details: Option<AnyElement>,
        lift: Option<Lift>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.nav.palette;
        let reorder = &self.perf.readings_order;
        let now = Instant::now();
        let animate = !cx.reduce_motion();
        let record = |key: &str| {
            canvas(reorder.recorder(LIST, "", key), |_, _, _, _| {})
                .absolute()
                .inset_0()
        };
        let groups = || listed.chunk_by(|a, b| a.drag_key() == b.drag_key());
        let keys = groups()
            .map(|devices| devices[0].drag_key().to_owned())
            .collect::<Vec<_>>();
        let line_between = || {
            div()
                .absolute()
                .top_0()
                .left_0()
                .right_0()
                .h(px(1.))
                .bg(p.stroke)
        };
        let remove = label("components.editor.remove");
        let remove_width =
            f32::from(theme::text_width(&remove, theme::font(13.), window, cx).ceil()) + 18.;
        let mut details = details;
        let mut raised = None;
        let mut blocks = Vec::new();
        for (at, devices) in groups().enumerate() {
            let key = devices[0].drag_key();
            let block = div()
                .id(SharedString::from(format!("device-group-{key}")))
                .relative()
                .child(record(key));
            if let Some(lift) = lift
                .as_ref()
                .filter(|lift| lift.list == LIST && lift.key == key)
            {
                // Its place, tinted, to drop it into; its lines rise under
                // the pointer.
                if let Some(body) = reorder.bounds(LIST, "", "") {
                    let origin = lift.origin() - body.origin;
                    raised = Some(
                        div()
                            .absolute()
                            .left_at(origin.x)
                            .top(origin.y)
                            .w(lift.start.size.width)
                            .rounded(px(6.))
                            .border_1()
                            .border_color(p.accent.opacity(0.6))
                            .bg(widgets::solid(p.flyout))
                            .cursor_grabbing()
                            .children(
                                devices
                                    .iter()
                                    .map(|device| self.device_line(device, false, remove_width)),
                            )
                            .into_any_element(),
                    );
                }
                blocks.push(
                    block
                        .h(lift.start.size.height)
                        .bg(p.accent.opacity(0.08))
                        .into_any_element(),
                );
                continue;
            }
            let rows = devices.iter().enumerate().map(|(index, device)| {
                let opened = self.editor.device.as_ref() == Some(&device.key);
                let details = opened.then(|| details.take()).flatten();
                let desktop = cx.entity().downgrade();
                let keys = keys.clone();
                let key = key.to_owned();
                let line = div()
                    .id(SharedString::from(format!("device-line-{}", device.key)))
                    .child(self.device_row(monitor, device, opened, (&remove, remove_width), cx))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, event: &MouseDownEvent, _, _| {
                            this.perf.readings_order.press(event.position);
                        }),
                    )
                    .on_drag(Lifted, move |_, _, window, cx| {
                        let pointer = window.mouse_position();
                        let _ = desktop.update(cx, |this, cx| {
                            let flow = Flow::Stack { gap: 0. };
                            let order = &this.perf.readings_order;
                            order.take(LIST, "", &key, flow, keys.clone(), pointer);
                            this.notify_editor(cx);
                        });
                        cx.new(|_| Unseen)
                    });
                div()
                    .relative()
                    .when(at + index > 0, |row| row.child(line_between()))
                    .child(line)
                    .children(details)
                    .when(opened, |row| row.child(self.reveal_opened()))
            });
            let rows = rows.collect::<Vec<_>>();
            let block = block.children(rows);
            let offset = reorder.offset(LIST, "", key, now);
            blocks.push(shift::shifted(block, offset, 1.).into_any_element());
        }
        let raised = raised.or_else(|| self.raised_chip(listed, lift.as_ref()?));
        let empty = listed
            .is_empty()
            .then(|| self.editor_note(label("components.editor.empty")));
        div()
            .border_1()
            .border_color(p.stroke)
            .rounded(px(7.))
            .bg(p.layer)
            .child(
                div()
                    .relative()
                    .flex()
                    .flex_col()
                    .child(record(""))
                    .children(empty)
                    .children(blocks)
                    .children(raised)
                    // A drag of the list's devices or readings follows the
                    // pointer.
                    .on_drag_move(
                        cx.listener(move |this, event: &DragMoveEvent<Lifted>, _, cx| {
                            let reorder = &this.perf.readings_order;
                            if reorder.lifted(LIST).is_some() {
                                reorder.follow(event.event.position, animate, Instant::now());
                                this.notify_editor(cx);
                            }
                        }),
                    )
                    .on_drop(cx.listener(move |this, _: &Lifted, window, cx| {
                        this.finish_list_drag(monitor, window, cx);
                    })),
            )
            .into_any_element()
    }

    /// Scrolls the device opened from the stage into view once it is laid
    /// out.
    fn reveal_opened(&self) -> impl IntoElement {
        let reveal = self.editor.reveal.clone();
        let scroll = self.editor.scroll.clone();
        canvas(
            move |bounds, window, _| {
                if !reveal.take() {
                    return;
                }
                let view = scroll.bounds();
                let mut offset = scroll.offset();
                let below = bounds.bottom() + px(12.) - view.bottom();
                let above = view.top() + px(12.) - bounds.top();
                if below > px(0.) {
                    offset.y -= below;
                }
                // Its line rather than the end of its settings.
                let above = above + below.max(px(0.));
                if above > px(0.) {
                    offset.y = (offset.y + above).min(px(0.));
                }
                if offset != scroll.offset() {
                    scroll.set_offset(offset);
                    window.refresh();
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0()
    }

    /// A device's line as it looks: its grip, its colour, its name and the
    /// readings shown.
    fn device_line(&self, device: &Device, opened: bool, end: f32) -> Div {
        let p = self.nav.palette;
        div()
            .relative()
            .h(px(LINE))
            .w_full()
            .min_w_0()
            .flex()
            .items_center()
            .gap(px(8.))
            .pl(px(13.))
            .pr(px(14.))
            .child(
                div()
                    .flex_none()
                    .mr(px(1.))
                    .child(icon("GripIcon", p.faint).size(px(14.))),
            )
            .child(
                div()
                    .flex_none()
                    .w(px(3.))
                    .h(px(16.))
                    .rounded(px(1.5))
                    .bg(metric_color(device.metric, p)),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .max_w(relative(0.55))
                    .truncate()
                    .font_weight(theme::LABEL_WEIGHT)
                    .child(device.title.clone()),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(theme::font(12.))
                    .text_color(p.muted)
                    .child(device.summary()),
            )
            // Where "remove" stands over the line.
            .child(div().flex_none().w(px(end)))
            .child(
                icon(
                    if opened { "ChevronUp" } else { "ChevronDown" },
                    if opened { p.ink } else { p.muted },
                )
                .size(px(12.))
                .flex_none(),
            )
    }

    /// A device's line in the list: a click opens its settings under it, or
    /// folds them away. "Remove" shows with them, and under the pointer.
    fn device_row(
        &self,
        monitor: Monitor,
        device: &Device,
        opened: bool,
        (remove, remove_width): (&str, f32),
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.nav.palette;
        let id = SharedString::from(format!("device-{}", device.key));
        let group = SharedString::from(format!("{id}-line"));
        let summary = device.summary();
        let mut tip = device.title.clone();
        for more in [&device.detail, &summary] {
            if !more.is_empty() {
                tip = format!("{tip}\n{more}");
            }
        }
        let key = device.key.clone();
        let toggle = Button::new(id.clone())
            .relative()
            .w_full()
            .min_w_0()
            .justify_start()
            .text_size(theme::font(13.))
            .line_height(theme::line_height())
            .text_color(p.ink)
            .hover(move |line| line.bg(p.hover))
            .aria_expanded(opened)
            .accessibility_label(format!("{} {summary}", device.title))
            // Opened, its settings lie where the tooltip would.
            .when(!opened, |line| {
                line.tooltip(move |window, cx| widgets::tooltip(tip.clone(), window, cx))
            })
            .child(self.device_line(device, opened, remove_width))
            .children(self.editor_anchor(id.clone()))
            .on_click(cx.listener(move |this, _, _, cx| {
                let open = this.editor.device.as_ref() == Some(&key);
                this.editor.device = (!open).then(|| key.clone());
                this.notify_editor(cx);
            }));
        let left = self.readings_without(monitor, device);
        let removing = SharedString::from(format!("{id}-remove"));
        let removed = device.key.clone();
        let remove_button = self
            .btn_small(removing.clone(), remove.to_owned(), None, Tone::Ghost)
            .absolute()
            .right(px(34.))
            .top(px((LINE - 24.) / 2.))
            .text_color(p.muted)
            .accessibility_label(format!("{remove}: {}", device.title))
            // Clear rather than hidden: a hidden box takes no presses and
            // leaves assistive technology nothing to find.
            .when(!opened, |button| {
                button
                    .opacity(0.)
                    .group_hover(group.clone(), |button| button.opacity(1.))
            })
            .children(self.editor_anchor(removing))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |this, _, window, cx| {
                this.editor.device.take_if(|device| *device == removed);
                this.choose_metrics(monitor, left.clone(), window, cx);
            }));
        div()
            .group(group)
            .relative()
            .child(toggle)
            .child(remove_button)
            .into_any_element()
    }

    /// The settings of `device`, under its line.
    fn device_details(
        &self,
        monitor: Monitor,
        device: &Device,
        names: &Names,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.nav.palette;
        let titles = ["readings", "names", "graph"]
            .map(|name| label(&format!("components.editor.device.{name}")));
        // One column for the three, as wide as the widest.
        let column = titles
            .iter()
            .map(|title| f32::from(theme::text_width(title, theme::font(13.), window, cx).ceil()))
            .fold(0., f32::max)
            .clamp(40., 130.)
            + 16.;
        let [readings, naming, graph] = titles;
        let line = |title: String, content: AnyElement| {
            div()
                .flex()
                .items_start()
                .child(
                    div()
                        .flex_none()
                        .w(px(column))
                        .min_h(px(super::parts::CHIP))
                        .flex()
                        .items_center()
                        .text_color(p.muted)
                        .child(title),
                )
                .child(div().flex_1().min_w_0().child(content))
        };
        let fields = self.name_fields(&names.fields, window, cx);
        let named = (!fields.is_empty()).then(|| {
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_x(px(12.))
                .gap_y(px(6.))
                .children(fields)
                .children(
                    names
                        .pair
                        .clone()
                        .map(|(key, on)| self.swap_button(monitor, key, on, cx)),
                )
                .into_any_element()
        });
        let drawn = (monitor == Monitor::Desktop)
            .then(|| self.device_graph(device, cx))
            .flatten();
        div()
            .pl(px(INDENT))
            .pr(px(14.))
            .pt(px(4.))
            .pb(px(14.))
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(line(readings, self.reading_chips(monitor, device, cx)))
            .children(named.map(|fields| line(naming, fields)))
            .children(drawn.map(|controls| line(graph, controls)))
            .into_any_element()
    }

    /// The readings of `device`: a click shows one or no longer does. In the
    /// list one dragged takes another place.
    pub(super) fn reading_chips(
        &self,
        monitor: Monitor,
        device: &Device,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.nav.palette;
        let reorder = &self.perf.readings_order;
        let now = Instant::now();
        let list = format!("{LIST}/{}", device.kind);
        let listed = self.editor.sheet == Sheet::Order;
        let sortable = listed && device.sortable();
        let of = device.key.clone();
        let part = device.choices[0].row.clone();
        let keys = device
            .choices
            .iter()
            .map(|choice| metric_key(choice.metric).to_owned())
            .collect::<Vec<_>>();
        let lifted = reorder.lifted(&list);
        let record = |key: &str| {
            canvas(reorder.recorder(&list, &part, key), |_, _, _, _| {})
                .absolute()
                .inset_0()
        };
        let chips = device.choices.iter().map(|choice| {
            let key = metric_key(choice.metric);
            if let Some(lift) = lifted
                .as_ref()
                .filter(|lift| sortable && lift.part == part && lift.key == key)
            {
                // Its place, tinted, to drop it into.
                return div()
                    .relative()
                    .flex_none()
                    .w(lift.start.size.width)
                    .h(lift.start.size.height)
                    .rounded(px(5.))
                    .bg(p.accent.opacity(0.08))
                    .child(record(key))
                    .into_any_element();
            }
            let id = SharedString::from(format!("reading-{}", choice.reading.text()));
            let sensors = sensor_backed(choice.metric)
                && self
                    .preview_gauges(std::slice::from_ref(&choice.reading))
                    .first()
                    .is_some_and(|gauge| self.needs_sensors(gauge));
            let name = choice.text.clone();
            let next = choice.next.clone();
            let desktop = cx.entity().downgrade();
            let of = of.clone();
            let (list, part, keys) = (list.clone(), part.clone(), keys.clone());
            let chip = self
                .toggle_chip(id.clone(), READING, name.clone(), choice.on)
                .accessibility_label(if sensors {
                    format!("{} {name} {}", device.title, label("common.sensorGap.tag"))
                } else {
                    format!("{} {name}", device.title)
                })
                .when(sensors, |chip| {
                    chip.child(self.sensor_mark(format!("{id}-sensors").into()))
                })
                .when(sortable, |chip| chip.child(record(key)))
                .children(self.editor_anchor(id))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, event: &MouseDownEvent, _, cx| {
                        this.perf.readings_order.press(event.position);
                        cx.stop_propagation();
                    }),
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    // Its row stays with the last of its readings taken off.
                    if !listed && !this.editor.listed.contains(&of) {
                        this.editor.listed.push(of.clone());
                    }
                    this.choose_metrics(monitor, next.clone(), window, cx);
                }))
                .when(sortable, |chip| {
                    chip.on_drag(Lifted, move |_, _, window, cx| {
                        let pointer = window.mouse_position();
                        let _ = desktop.update(cx, |this, cx| {
                            let flow = Flow::Lines {
                                gap: CHIP_GAP,
                                line_gap: CHIP_GAP,
                            };
                            let order = &this.perf.readings_order;
                            order.take(&list, &part, key, flow, keys.clone(), pointer);
                            this.notify_editor(cx);
                        });
                        cx.new(|_| Unseen)
                    })
                });
            if !sortable {
                return chip.into_any_element();
            }
            let offset = reorder.offset(
                &format!("{LIST}/{}", device.kind),
                &device.choices[0].row,
                key,
                now,
            );
            shift::shifted(chip, offset, 1.).into_any_element()
        });
        let chips = chips.collect::<Vec<_>>();
        div()
            .relative()
            .flex()
            .flex_wrap()
            .gap(px(CHIP_GAP))
            .child(record(""))
            .children(chips)
            .into_any_element()
    }

    /// The reading dragged, under the pointer and over the others.
    fn raised_chip(&self, listed: &[Device], lift: &Lift) -> Option<AnyElement> {
        let p = self.nav.palette;
        let body = self.perf.readings_order.bounds(LIST, "", "")?;
        let choice = listed
            .iter()
            .flat_map(|device| &device.choices)
            .find(|choice| choice.row == lift.part && metric_key(choice.metric) == lift.key)?;
        let origin = lift.origin() - body.origin;
        Some(
            self.toggle_chip(
                "editor-reading-raised",
                READING,
                choice.text.clone(),
                choice.on,
            )
            .absolute()
            .left_at(origin.x)
            .top(origin.y)
            .w(lift.start.size.width)
            .border_color(p.accent.opacity(0.6))
            .bg(widgets::solid(p.flyout))
            .cursor_grabbing()
            .into_any_element(),
        )
    }

    /// The names that can be given in `device`'s settings, and the pair of
    /// rates in it whose places can be changed: on the desktop those of its
    /// block, where the style draws blocks; on the taskbar each reading's.
    pub(super) fn device_names(&self, monitor: Monitor, device: &Device) -> Names {
        match monitor {
            Monitor::Desktop => {
                let look = &self.held.settings.desktop_monitor;
                let Some((block, usual)) = self.device_block(device) else {
                    return Names::default();
                };
                let mut fields = vec![Name {
                    of: Named::DeskDevice,
                    key: block.key.clone(),
                    caption: label("components.editor.device.device"),
                    usual: usual.title.clone(),
                }];
                fields.extend(
                    named_values(&block, &usual)
                        .into_iter()
                        .map(|(value, usual)| Name {
                            of: Named::DeskValue,
                            key: value.key.clone(),
                            caption: usual.name.clone(),
                            usual: usual.name.clone(),
                        }),
                );
                let pair = (block.main.len() > 1 && block.main[0].metric.paired())
                    .then(|| (block.first.clone(), look.swapped.contains(&block.first)));
                Names { fields, pair }
            }
            Monitor::Taskbar => {
                let monitor = &self.held.settings.taskbar_monitor;
                let shown = device
                    .choices
                    .iter()
                    .filter(|choice| choice.on)
                    .map(|choice| {
                        // As saved: with the device's key or without.
                        let saved = choice
                            .alias
                            .as_ref()
                            .filter(|alias| {
                                !monitor.metrics.contains(&choice.reading)
                                    && monitor.metrics.contains(alias)
                            })
                            .unwrap_or(&choice.reading);
                        (choice, saved.text())
                    })
                    .collect::<Vec<_>>();
                let fields = shown
                    .iter()
                    .map(|(choice, key)| Name {
                        of: Named::Taskbar,
                        key: key.clone(),
                        caption: choice.text.clone(),
                        usual: self.usual_name(key),
                    })
                    .collect();
                let pair = shown
                    .iter()
                    .find(|(choice, _)| choice.metric.paired())
                    .map(|(_, key)| (key.clone(), monitor.swapped.contains(key)));
                Names { fields, pair }
            }
        }
    }

    /// The block `device` has on the desktop's monitor, as it is and as it
    /// would be without names of its own; none in a style without blocks,
    /// or while none of its readings shows.
    fn device_block(&self, device: &Device) -> Option<(Block, Block)> {
        let look = &self.held.settings.desktop_monitor;
        if !look.style.blocks() {
            return None;
        }
        let of = |blocks: Vec<Block>| {
            blocks.into_iter().find(|block| {
                Reading::parse(&block.first)
                    .is_some_and(|first| device.choices.iter().any(|choice| choice.is(&first)))
            })
        };
        let usual = DesktopMonitor {
            titles: Default::default(),
            names: Default::default(),
            ..look.clone()
        };
        of(self.desk_blocks(look)).zip(of(self.desk_blocks(&usual)))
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

    /// What the tile of `device` draws beside its values, and in a panel
    /// whether it takes the room of two.
    pub(super) fn device_graph(&self, device: &Device, cx: &Context<Self>) -> Option<AnyElement> {
        let look = &self.held.settings.desktop_monitor;
        if look.style != DeskStyle::Tiles {
            return None;
        }
        let (block, _) = self.device_block(device)?;
        let graphs = self.desk_graphs(
            format!("setting-desktopGraph-{}", block.key),
            block.graph,
            Some(&block.key),
            cx,
        );
        let wide = (look.layout == DeskLayout::Panel).then(|| {
            self.monitor_segments(
                format!("setting-desktopWide-{}", block.key),
                [("single", false), ("double", true)]
                    .into_iter()
                    .map(|(name, wide)| {
                        (
                            label(&format!("components.editor.device.{name}")),
                            MonitorPatch::Desktop(DesktopMonitorPatch {
                                widen: Some([(block.key.clone(), wide)].into()),
                                ..Default::default()
                            }),
                            block.wide == wide,
                        )
                    })
                    .collect(),
                cx,
            )
        });
        Some(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_x(px(12.))
                .gap_y(px(6.))
                .child(graphs)
                .children(wide.map(|wide| {
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .gap(px(8.))
                        .child(
                            div()
                                .text_color(self.nav.palette.muted)
                                .child(label("components.desktop.width.title")),
                        )
                        .child(wide)
                }))
                .into_any_element(),
        )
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

    /// The devices the monitor does not show: a click adds one with its
    /// first reading and, in the list, opens its settings.
    pub(super) fn more_devices(
        &self,
        monitor: Monitor,
        more: &[Device],
        apart: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.nav.palette;
        let add = label("components.editor.add");
        let chips = more.iter().map(|device| {
            let id = SharedString::from(format!("add-{}", device.key));
            let next = device.choices[0].next.clone();
            let key = device.key.clone();
            let detail = device.detail.clone();
            self.btn_small(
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
            .children(self.editor_anchor(id))
            .on_click(cx.listener(move |this, _, window, cx| {
                if this.editor.sheet == Sheet::Order {
                    this.editor.device = Some(key.clone());
                    this.editor.reveal.set(true);
                }
                this.choose_metrics(monitor, next.clone(), window, cx);
            }))
        });
        let chips = chips.collect::<Vec<_>>();
        let place = div().flex().flex_wrap().items_center().gap(px(CHIP_GAP));
        if apart {
            let chips = place.p(px(14.)).children(chips).into_any_element();
            return self.editor_card(Some(add), vec![chips]);
        }
        place
            .mt(px(-4.))
            .child(
                div()
                    .flex_none()
                    .mr(px(4.))
                    .text_color(p.muted)
                    .child(add.clone()),
            )
            .children(chips)
            .into_any_element()
    }

    /// Lets go of a device or a reading dragged: it glides into its place,
    /// and the monitor shows its readings in the order arranged.
    fn finish_list_drag(&mut self, monitor: Monitor, window: &mut Window, cx: &mut Context<Self>) {
        let reorder = &self.perf.readings_order;
        if reorder.lifted(LIST).is_none() {
            return;
        }
        let released = reorder.release(!cx.reduce_motion(), Instant::now());
        if let Some(lift) = released
            && let Some(keys) = lift.moved()
        {
            if lift.list == LIST {
                self.arrange_devices(monitor, keys, window, cx);
            } else {
                let (chosen, saved) = self.monitor_readings(monitor);
                let order = with_metrics(saved, &metrics_named(keys));
                let positions = DeviceOrder::saved(saved, chosen);
                self.arrange_readings(monitor, order, positions, window, cx);
            }
        }
        self.notify_editor(cx);
    }
}

/// The names of a device, and its pair of rates (the key it is swapped
/// under, and whether it is).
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

    fn row(id: &str, device: Option<&str>, metrics: &[Metric]) -> OptionRow {
        OptionRow {
            id: id.into(),
            title: id.to_uppercase(),
            detail: String::new(),
            device: device.map(str::to_owned),
            alias: None,
            metrics: metrics.to_vec(),
        }
    }

    fn devices(kind: &'static str, rows: &[OptionRow]) -> Vec<(String, usize, bool)> {
        gathered(kind, rows, |row, metric| Choice {
            metric,
            reading: Reading {
                metric,
                device: row.device.clone(),
            },
            alias: None,
            row: row.id.clone(),
            text: String::new(),
            on: false,
            next: Vec::new(),
        })
        .into_iter()
        .map(|device| {
            let sortable = device.sortable();
            (device.key, device.choices.len(), sortable)
        })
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
            [
                ("disk".to_owned(), 3, true),
                ("disk@C:".to_owned(), 3, true)
            ]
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
            [
                ("battery".to_owned(), 2, true),
                ("uptime".to_owned(), 1, false)
            ]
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
            [("fan".to_owned(), 3, false)]
        );
    }
}
