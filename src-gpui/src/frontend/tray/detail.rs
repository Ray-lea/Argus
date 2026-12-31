//! The card of a reading of the taskbar monitor, or of a group of the
//! desktop monitor, while the pointer rests on it (`Kind::Detail`): its
//! device's main value with its recent curve and three more figures, and
//! the applications using the device the most, each with a menu of what can
//! be done with it. Readings next to one another that show the same card
//! make one block; resting on another block glides the card over to it and
//! fades its new content in (`Flyout::switch`). The card goes once the pointer has been off both the monitor and
//! the card for a moment (`Desktop::watch_monitor_card`), so that the
//! pointer can go over to it.

use super::*;
use argus_core::monitors::Reading;
use argus_view_logic::monitor_projection::{history_of, pair_history};
use argus_view_logic::reading_card::{self, Device, figure_parts};
use argus_view_logic::sensor_gap::SensorGap;

/// How many applications a card lists.
const LISTED: usize = 5;
/// The curve's size, logical pixels.
const CURVE_WIDTH: f32 = 150.;
const CURVE_HEIGHT: f32 = 44.;
/// A column of figures in the list: a little wider for rates, which take
/// a longer unit ("888.8 MB/s").
fn column(pair: bool, monitor: bool) -> Pixels {
    let width = if pair { 70. } else { 66. };
    if monitor {
        px(width)
    } else {
        theme::font(width)
    }
}
/// The room the list keeps after its figures, for "⋯".
const MORE: f32 = 28.;
/// A row of the list.
const ROW: f32 = 38.;
/// The total for processes outside the listed applications.
const REST_ROW: f32 = 28.;
/// A row of a row's menu, as the window's menus have them (`menus.rs`).
const MENU_ROW: f32 = 30.;
const MENU_WIDTH: f32 = 196.;
/// How long the pointer may be off both the monitor and the card before
/// the card goes: long enough to cross the gap between them.
const GRACE: Duration = Duration::from_millis(350);
/// How often where the pointer is gets looked at while a card shows.
const WATCH: Duration = Duration::from_millis(100);

/// Whether a monitor's card stays with the pointer at `[x, y]`: over the
/// card or the monitor, or off both for less than `GRACE` (`away` holds
/// since when). None once the monitor is hidden, wherever the pointer is.
fn keep_monitor_card(
    monitor: Option<[i32; 4]>,
    card: [i32; 4],
    [x, y]: [i32; 2],
    away: &mut Option<Instant>,
    now: Instant,
) -> bool {
    let Some(monitor) = monitor else { return false };
    let within = |[left, top, right, bottom]: [i32; 4]| {
        (left..right).contains(&x) && (top..bottom).contains(&y)
    };
    if within(card) || within(monitor) {
        *away = None;
        return true;
    }
    now.duration_since(*away.get_or_insert(now)) < GRACE
}

/// An application in a card's list: its processes together.
#[derive(Clone)]
pub(in crate::frontend) struct Listed {
    /// Its processes' key, by which its row and its menu go.
    key: String,
    name: String,
    count: usize,
    engine: Option<String>,
    /// What it takes, as written: a pair's two figures, else one.
    values: [String; 2],
    /// Its part of the first application's figures, 0–1.
    share: f32,
    ready: bool,
    pid: u32,
    create_time: i64,
    path: Option<Arc<str>>,
    image: Option<Arc<Image>>,
    glyph: Option<&'static str>,
}

impl PartialEq for Listed {
    fn eq(&self, other: &Self) -> bool {
        self.key == other.key
            && self.name == other.name
            && self.count == other.count
            && self.engine == other.engine
            && self.values == other.values
            && self.share.to_bits() == other.share.to_bits()
            && self.ready == other.ready
            && self.pid == other.pid
            && self.create_time == other.create_time
            && self.path == other.path
            && self.glyph == other.glyph
            && match (&self.image, &other.image) {
                (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                (None, None) => true,
                _ => false,
            }
    }
}

/// Why the kernel sensors give the card no temperature (#448): what it
/// says, and the card of Settings → Permissions its button opens, where
/// the setting helps.
#[derive(Clone, PartialEq)]
struct SensorNote {
    title: String,
    body: String,
    button: Option<(String, &'static str)>,
    failing: bool,
}

impl SensorNote {
    fn of(gap: SensorGap) -> Self {
        Self {
            title: label(gap.title()),
            body: gap.reason(),
            button: gap.remedy().map(|key| {
                (
                    label(key),
                    crate::frontend::sensor_hint::sensor_card(Some(gap)),
                )
            }),
            failing: gap.failing(),
        }
    }
}

/// What the card of a reading shows.
#[derive(Clone, PartialEq)]
pub(in crate::frontend) struct Detail {
    /// The reading, as saved: what the card follows at each sample.
    pub(super) reading: String,
    apps: ApplicationList,
    subtitle: String,
    /// The main value: its figure (after a pair's first mark), its unit,
    /// what it measures, and a pair's second rate under it.
    figure: String,
    unit: String,
    note: String,
    second: String,
    /// Its recent values, 0–1 and oldest first: a pair's two.
    curves: Vec<Vec<f32>>,
    /// Three more figures: their names and values, and whether a value
    /// says why there is none ("未开启"), shown quieter.
    stats: Vec<(String, String, bool)>,
    /// Why the processor's temperature is missing, under the figures.
    sensors: Option<SensorNote>,
    /// The performance page's device it opens, if still connected.
    page: String,
}

/// Shared by the monitors and Performance. The latter already shows
/// figures and curves, so it only needs the list.
#[derive(Clone, PartialEq)]
pub(in crate::frontend) struct ApplicationList {
    device: Device,
    rates_scope: Option<&'static str>,
    listed: Vec<Listed>,
    /// How many more processes use the device, and how much.
    rest: Option<(usize, [String; 2])>,
    /// The applications are ranked by dedicated GPU memory (the GPU memory
    /// reading's card), not by the engines' share.
    by_memory: bool,
    /// Why no process tells what it takes of the device (a disk's, without
    /// the privileged service), as the processes page says it.
    unknown: Option<String>,
}

impl Detail {
    /// What it tells about: its device's kind and which one of that kind
    /// (`Reading::device`). Readings of one device show the same card.
    pub(super) fn card(&self) -> (Device, Option<String>) {
        let device = Reading::parse(&self.reading).and_then(|reading| reading.device);
        (self.apps.device, device)
    }

    /// Its device's name, as screen readers name the card.
    pub(super) fn title(&self) -> String {
        label(&format!("common.resource.{}", self.apps.device.key()))
    }

    /// What a test reads of it: the device and the applications listed.
    pub(super) fn inspect(&self) -> Value {
        json!({
            "reading": self.reading,
            "device": self.apps.device.key(),
            "figure": self.figure,
            "stats": self.stats.len(),
            "quiet": self.stats.iter().filter(|(_, _, quiet)| *quiet).count(),
            "sensors": self.sensors.as_ref().map(|note| json!({
                "button": note.button.as_ref().map(|(_, card)| card),
                "failing": note.failing,
            })),
            "listed": self.apps.listed_names(),
            "rest": self.apps.rest.as_ref().map(|(count, _)| count),
            "unknown": self.apps.unknown.is_some(),
            "byMemory": self.apps.by_memory,
            "page": self.page,
        })
    }
}

impl Desktop {
    /// What the card of `text` (a reading as saved) shows now; none for a
    /// reading without one (a battery's charge, the time since Windows
    /// started) or before the first sample.
    pub(super) fn reading_detail(&self, text: &str, scale: f32) -> Option<Detail> {
        let reading = Reading::parse(text)?;
        let apps = self.reading_applications(&reading, scale)?;
        let device = apps.device;
        let snapshot = self.snapshot.as_deref()?;
        let bits = self.bits();
        let summary = reading_card::summary(
            snapshot,
            &reading,
            device,
            bits,
            &self.held.settings.thresholds,
            self.missing_sensor_gap(),
        );
        let main = &summary.main;
        let (figure, unit, second) = match main.parts.as_slice() {
            [first, rest @ ..] => {
                let (number, unit) = figure_parts(&first.text);
                let figure = if first.mark.is_empty() {
                    number.to_owned()
                } else {
                    format!("{} {number}", first.mark)
                };
                let second = rest
                    .first()
                    .map(|part| format!("{} {}", part.mark, part.text))
                    .unwrap_or_default();
                (figure, unit.to_owned(), second)
            }
            [] => (label("format.missing"), String::new(), String::new()),
        };
        let timeline = &self.charts.timeline;
        let curves = match (&main.pair, &main.trend) {
            (Some(pair), _) => pair_history(timeline, pair, HISTORY),
            (None, Some(trend)) => vec![history_of(timeline, trend, HISTORY)],
            (None, None) => Vec::new(),
        };
        Some(Detail {
            reading: text.to_owned(),
            apps,
            subtitle: summary.subtitle,
            figure,
            unit,
            // What the main value measures; a network's rates say it with
            // their arrows.
            note: if device == Device::Network {
                String::new()
            } else {
                label(&format!(
                    "components.metric.{}.option",
                    device.main().name()
                ))
            },
            second,
            curves,
            stats: summary
                .stats
                .into_iter()
                .map(|stat| {
                    (
                        label(&format!("components.taskbar.detail.stat.{}", stat.name)),
                        stat.value,
                        stat.quiet,
                    )
                })
                .collect(),
            sensors: summary.sensors.map(SensorNote::of),
            page: summary.page,
        })
    }

    pub(in crate::frontend) fn reading_applications(
        &self,
        reading: &Reading,
        scale: f32,
    ) -> Option<ApplicationList> {
        let device = Device::of(reading.metric)?;
        let snapshot = self.snapshot.as_deref()?;
        let bits = self.bits();
        let busiest = reading_card::busiest_of(snapshot, reading, device, LISTED);
        let by_memory = busiest.memory;
        let write = |value: f64| match device {
            Device::Gpu if by_memory => theme::memory(value),
            Device::Cpu | Device::Gpu | Device::Npu => format!("{}%", theme::cpu(value)),
            Device::Memory => theme::memory(value),
            Device::Disk => theme::bytes(value, true),
            Device::Network => theme::network(value, bits),
        };
        let written = |figures: [f64; 2]| {
            [
                write(figures[0]),
                if device.pair() {
                    write(figures[1])
                } else {
                    String::new()
                },
            ]
        };
        Some(ApplicationList {
            device,
            rates_scope: match (device, reading.device.is_some()) {
                (Device::Disk, true) => Some("components.taskbar.detail.allDiskRates"),
                (Device::Network, true) => Some("components.taskbar.detail.allNetworkRates"),
                _ => None,
            },
            listed: busiest
                .apps
                .into_iter()
                .map(|app| {
                    let picture = self.source_picture(&app.icon_source, 16. * scale, app.count > 1);
                    Listed {
                        values: written(app.figures),
                        share: app.share as f32,
                        image: picture.id.and_then(|id| self.process_image(id)),
                        glyph: picture.glyph,
                        key: app.key,
                        name: app.name,
                        count: app.count,
                        engine: app.engine,
                        ready: app.ready,
                        pid: app.pid,
                        create_time: app.create_time.0,
                        path: app.path,
                    }
                })
                .collect(),
            rest: busiest.rest.map(|rest| (rest.count, written(rest.figures))),
            by_memory,
            unknown: busiest.unknown.then(|| match device {
                Device::Network => label("components.taskbar.detail.networkUnavailable"),
                Device::Npu => label("components.taskbar.detail.npuUnavailable"),
                _ => self.missing_disk_hint(false),
            }),
        })
    }

    /// Opens the menu of the application at `row` of the reading's card
    /// that shows, as its "⋯" does, or closes the one open (`None`): for
    /// tests (`taskbarCardMenu`).
    pub(in crate::frontend) fn open_detail_menu(&mut self, row: Option<usize>, cx: &mut App) {
        let Some(open) = self.tray.open.clone() else {
            return;
        };
        let _ = open.window.update(cx, |_, _, cx| {
            open.flyout.update(cx, |flyout, cx| {
                flyout.detail_menu = row.and_then(|row| {
                    let detail = flyout.readings.detail.as_ref()?;
                    Some(detail.apps.listed.get(row)?.key.clone())
                });
                cx.notify();
            })
        });
    }

    /// Asks whether to end the processes of the application `key`
    /// (`model::AppKeys`), named `name`, as its row's menu on the
    /// processes page does.
    pub(super) fn end_application(
        &mut self,
        key: &str,
        name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(snapshot) = self.snapshot.as_deref() else {
            return;
        };
        let members = model::AppKeys::of(&snapshot.processes)
            .members(&snapshot.processes, key)
            .filter(|p| p.pid > 0)
            .collect::<Vec<_>>();
        if members.is_empty() {
            return;
        }
        let args = json!({"members": members, "name": name});
        self.act(FrontendAction::Dialog("end".into(), args), window, cx);
    }

    /// The card that resting on a monitor opened stays while the pointer is
    /// on that monitor or on the card, and goes once it has been off both
    /// for `GRACE`: the monitor's window lets it know only that the pointer
    /// left, not where to. A card beside a window on the desktop is the
    /// desktop monitor's. Tests' instances do not receive the system's
    /// pointer, and their cards stay until closed.
    pub(super) fn watch_monitor_card(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.options.test || std::mem::replace(&mut self.tray.watching, true) {
            return;
        }
        cx.spawn_in(window, async move |this, cx| {
            let mut away: Option<Instant> = None;
            loop {
                cx.background_executor().timer(WATCH).await;
                let watching = this.update(cx, |this, cx| {
                    let Some(open) = this.tray.open.as_ref() else {
                        return false;
                    };
                    let flyout = open.flyout.read(cx);
                    if !flyout.showing(None) || !flyout.kind.follows_pointer() {
                        return false;
                    }
                    let monitor = match flyout.anchor.aside {
                        Some(_) => crate::shell::desk_monitor_rect(),
                        None => crate::shell::taskbar_monitor_rect(),
                    };
                    if keep_monitor_card(
                        monitor,
                        crate::shell::flyout::rect(flyout.hwnd),
                        crate::shell::cursor(),
                        &mut away,
                        Instant::now(),
                    ) {
                        return true;
                    }
                    this.close_tray(None, cx);
                    false
                });
                if !watching.unwrap_or(false) {
                    break;
                }
            }
            let _ = this.update(cx, |this, _| this.tray.watching = false);
        })
        .detach();
    }
}

impl Flyout {
    /// The card of a reading (`Detail`): its device's main value and curve,
    /// three more figures, the applications using it the most, and where
    /// to see more.
    pub(super) fn detail_card(&self, p: Palette, cx: &mut Context<Self>) -> Div {
        let Some(detail) = self.readings.detail.clone() else {
            return div();
        };
        let device = detail.apps.device;
        let (glyph, color) = match device {
            Device::Cpu => ("CpuIcon", p.cpu),
            Device::Memory => ("MemoryIcon", p.memory),
            Device::Gpu => ("GpuIcon", p.gpu),
            Device::Npu => ("CpuIcon", p.npu),
            Device::Disk => ("DiskIcon", p.io),
            Device::Network => ("NetworkIcon", p.network),
        };
        let header = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(icon(glyph, color).size(px(16.)).flex_shrink_0())
            .child(
                div()
                    .flex_shrink_0()
                    .text_size(theme::font(14.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(label(&format!("common.resource.{}", device.key()))),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_right()
                    .truncate()
                    .text_size(theme::font(12.))
                    .text_color(p.faint)
                    .child(detail.subtitle.clone()),
            );
        let figure = div()
            .flex()
            .flex_col()
            .min_w_0()
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .gap(px(3.))
                    .whitespace_nowrap()
                    .child(
                        div()
                            .text_size(theme::font(30.))
                            .line_height(px(38.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .font_features(theme::tabular())
                            .child(detail.figure.clone()),
                    )
                    .child(
                        div()
                            .text_size(theme::font(14.))
                            .text_color(p.muted)
                            .child(detail.unit.clone()),
                    )
                    .when(!detail.note.is_empty(), |line| {
                        line.child(
                            div()
                                .ml(px(4.))
                                .text_size(theme::font(12.))
                                .text_color(p.faint)
                                .child(detail.note.clone()),
                        )
                    }),
            )
            .child(
                div()
                    .h(px(18.))
                    .whitespace_nowrap()
                    .text_size(theme::font(12.5))
                    .text_color(p.muted)
                    .font_features(theme::tabular())
                    .child(detail.second.clone()),
            );
        let stats = detail.stats.iter().map(|(name, value, quiet)| {
            // Why there is no value: whole, and as quiet as a unit.
            let (number, unit) = if *quiet {
                (value.as_str(), "")
            } else {
                figure_parts(value)
            };
            div()
                .flex()
                .flex_col()
                .min_w_0()
                .child(
                    div()
                        .truncate()
                        .text_size(theme::font(12.))
                        .text_color(p.faint)
                        .child(name.clone()),
                )
                .child(
                    div()
                        .flex()
                        .items_baseline()
                        .gap(px(3.))
                        .min_w_0()
                        .whitespace_nowrap()
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_size(theme::font(13.5))
                                .font_weight(if *quiet {
                                    FontWeight::NORMAL
                                } else {
                                    FontWeight::MEDIUM
                                })
                                .when(*quiet, |d| d.text_color(p.muted))
                                .font_features(theme::tabular())
                                .child(number.to_owned()),
                        )
                        .when(!unit.is_empty(), |line| {
                            line.child(
                                div()
                                    .flex_shrink_0()
                                    .text_size(theme::font(11.5))
                                    .text_color(p.muted)
                                    .child(unit.to_owned()),
                            )
                        }),
                )
        });
        let summary = div()
            .px(px(16.))
            .pt(px(14.))
            .child(header)
            .child(
                div()
                    .mt(px(6.))
                    .flex()
                    .items_end()
                    .justify_between()
                    .gap(px(12.))
                    .child(figure)
                    .child(curve(detail.curves.clone(), color).mb(px(4.))),
            )
            .child(
                div()
                    .mt(px(8.))
                    .grid()
                    .grid_cols(3)
                    .gap(px(8.))
                    .children(stats),
            )
            .children(
                detail
                    .sensors
                    .clone()
                    .map(|note| self.sensor_note(note, p, cx)),
            );
        let applications = detail.apps.view(p, color, None, |index, app, body| {
            self.detail_row(index, app, body, p, cx)
        });
        let footer = div()
            .flex()
            .gap(px(4.))
            .mt(px(6.))
            .px(px(8.))
            .py(px(6.))
            .border_t_1()
            .border_color(p.stroke)
            .when(!detail.page.is_empty(), |footer| {
                footer.child(self.ghost(
                    "detail-performance",
                    "PulseIcon",
                    label("components.taskbar.detail.performance"),
                    Ask::Device(detail.page.clone()),
                    p,
                    cx,
                ))
            })
            .child(self.ghost(
                "detail-history",
                "HistoryIcon",
                label("components.taskbar.detail.history"),
                Ask::History,
                p,
                cx,
            ));
        div()
            .flex()
            .flex_col()
            .text_size(theme::font(13.))
            // A press elsewhere in the card closes a row's menu.
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _: &MouseDownEvent, _, cx| this.close_detail_menu(cx)),
            )
            .child(summary)
            .child(div().mt(px(12.)).h(px(1.)).bg(p.stroke))
            .child(applications)
            .child(footer)
            .children(self.detail_menu(&detail, p, cx))
    }
}

impl ApplicationList {
    fn listed_names(&self) -> Vec<&str> {
        self.listed.iter().map(|app| app.name.as_str()).collect()
    }

    pub(in crate::frontend) fn inspect_device_card(&self, device: &str) -> Value {
        json!({
            "device": device,
            "listed": self.listed_names(),
            "unavailable": self.unknown,
        })
    }

    /// The monitors and the Performance page share the same list. Only
    /// the flyout reserves room for a menu at the end of each row.
    pub(in crate::frontend) fn view(
        &self,
        p: Palette,
        color: Hsla,
        performance_width: Option<Pixels>,
        mut row: impl FnMut(usize, &Listed, Div) -> AnyElement,
    ) -> Div {
        let device = self.device;
        let pair = device.pair();
        // A narrow window at high zoom can leave only half a window
        // beside the pointer. Keep names and bars instead of squeezing
        // the name out between the icon and the rate columns.
        let monitor = performance_width.is_none();
        let trailing = if monitor { MORE } else { 8. };
        let columns = if pair { 2 } else { 1 };
        let figure_width = column(pair, monitor);
        let figures = figure_width * columns as f32;
        let columns = match performance_width {
            Some(width) if width - px(64. + trailing) - figures < theme::font(64.) => 0,
            _ => columns,
        };
        let heads: Vec<String> = match device {
            Device::Gpu if self.by_memory => {
                vec![label("components.taskbar.detail.stat.memory")]
            }
            Device::Cpu | Device::Memory | Device::Gpu | Device::Npu => {
                vec![label(&format!("common.resource.{}", device.key()))]
            }
            Device::Disk => vec![
                label("components.taskbar.detail.stat.read"),
                label("components.taskbar.detail.stat.write"),
            ],
            Device::Network => vec![
                label("components.taskbar.detail.received"),
                label("components.taskbar.detail.sent"),
            ],
        };
        let column = |text: String| {
            div()
                .flex_shrink_0()
                .w(figure_width)
                .text_right()
                .truncate()
                .text_color(p.faint)
                .font_weight(FontWeight::NORMAL)
                .font_features(theme::tabular())
                .child(text)
        };
        let head = div()
            .flex()
            .items_center()
            .pl(px(16.))
            .pr(px(16.))
            .when(!monitor, |head| head.gap(px(8.)))
            .pt(px(10.))
            .pb(px(4.))
            .text_size(theme::font(12.))
            .text_color(p.muted)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_weight(theme::LABEL_WEIGHT)
                    .child(label("components.panel.busiest")),
            )
            // Columns only over rows: an empty list says why instead.
            .when(!self.listed.is_empty(), |head| {
                head.children(heads.into_iter().take(columns).map(column))
                    .when(monitor, |head| {
                        head.child(div().flex_shrink_0().w(px(MORE)))
                    })
            });
        let rows = self
            .listed
            .iter()
            .enumerate()
            .map(|(index, app)| row(index, app, app.content(columns, figure_width, color, p)));
        let empty = self.listed.is_empty().then(|| {
            div()
                .mx(px(16.))
                .py(px(8.))
                .text_center()
                .text_size(theme::font(12.5))
                .text_color(p.faint)
                .child(
                    self.unknown
                        .clone()
                        .unwrap_or_else(|| label("components.taskbar.detail.idle")),
                )
        });
        let rest = self.rest.clone().map(|(count, values)| {
            div()
                .flex()
                .items_center()
                .h(px(REST_ROW))
                .mx(px(8.))
                .pl(px(32.))
                .when(!monitor, |row| row.pr(px(trailing)).gap(px(8.)))
                .text_size(theme::font(12.5))
                .text_color(p.faint)
                .child(div().flex_1().min_w_0().truncate().child(theme::counted(
                    "components.taskbar.detail.rest",
                    count as u64,
                    &[],
                )))
                .children(values.into_iter().take(columns).map(column))
                .when(monitor, |row| row.child(div().flex_shrink_0().w(px(MORE))))
        });
        div()
            .flex()
            .flex_col()
            .child(head)
            .children(self.rates_scope.map(|key| {
                div()
                    .px(px(16.))
                    .pb(px(4.))
                    .text_size(theme::font(12.))
                    .text_color(p.muted)
                    .child(label(key))
            }))
            // The flyout follows its content's height. Reserve the full list
            // and its optional total so a new sample cannot move the card.
            .child(
                div()
                    .flex()
                    .flex_col()
                    .when(monitor, |list| {
                        list.min_h(px(LISTED as f32 * ROW + REST_ROW))
                    })
                    .when(empty.is_some(), |list| list.justify_center())
                    .children(rows)
                    .children(empty)
                    .children(rest),
            )
    }
}

impl Flyout {
    /// Why the card has no temperature, under its figures: a thermometer
    /// (a warning while the sensors fail), a title over a line, and under
    /// them the button to the setting where it helps: the card is too
    /// narrow to keep it beside them.
    fn sensor_note(&self, note: SensorNote, p: Palette, cx: &mut Context<Self>) -> Div {
        let (glyph, tint) = if note.failing {
            ("WarningIcon", p.heat)
        } else {
            ("ThermometerIcon", p.accent)
        };
        let button = note.button.map(|(name, card)| {
            div().mt(px(6.)).flex().child(
                self.pressable(
                    "detail-sensors",
                    name.clone(),
                    Ask::Sensors(card),
                    p.hover,
                    cx,
                )
                .h(px(26.))
                .px(px(10.))
                .flex()
                .items_center()
                .border_1()
                .border_color(p.stroke)
                .text_size(theme::font(12.5))
                .child(name),
            )
        });
        div()
            .mt(px(10.))
            .flex()
            .items_start()
            .gap(px(10.))
            .px(px(10.))
            .py(px(8.))
            .rounded(px(6.))
            .bg(tint.opacity(0.08))
            .border_1()
            .border_color(tint.opacity(0.25))
            .child(icon(glyph, tint).size(px(16.)).mt(px(1.)).flex_shrink_0())
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .text_size(theme::font(12.5))
                            .font_weight(FontWeight::MEDIUM)
                            .child(note.title),
                    )
                    .child(
                        div()
                            .text_size(theme::font(12.))
                            .text_color(p.muted)
                            .child(note.body),
                    )
                    .children(button),
            )
    }

    /// A button of the card's footer: an icon and a quiet label.
    fn ghost(
        &self,
        id: &'static str,
        glyph: &str,
        name: String,
        ask: Ask,
        p: Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.pressable(id, name.clone(), ask, p.hover, cx)
            .min_w_0()
            .h(px(32.))
            .px(px(10.))
            .flex()
            .items_center()
            .gap(px(6.))
            .text_size(theme::font(12.5))
            .text_color(p.muted)
            .child(icon(glyph, p.muted).size(px(14.)).flex_shrink_0())
            // A long name in some languages gives way rather than spill.
            .child(div().min_w_0().truncate().child(name))
            .into_any_element()
    }
}

impl Listed {
    pub(in crate::frontend) fn target(&self) -> (u32, i64) {
        (self.pid, self.create_time)
    }

    pub(in crate::frontend) fn button(&self) -> Stateful<Div> {
        div()
            .id(SharedString::from(format!("detail-row-{}", self.key)))
            .role(Role::Button)
            .aria_label(self.name.clone())
            .relative()
            .h(px(ROW))
            .mx(px(8.))
            .flex()
            .items_center()
            .rounded(px(4.))
    }

    fn content(&self, columns: usize, figure_width: Pixels, color: Hsla, p: Palette) -> Div {
        let name = div()
            .flex_1()
            .min_w_0()
            .flex()
            .items_baseline()
            .gap(px(6.))
            .overflow_hidden()
            .child(div().min_w_0().truncate().child(self.name.clone()))
            .when(self.count > 1, |line| {
                line.child(
                    div()
                        .flex_shrink_0()
                        .text_size(theme::font(12.))
                        .text_color(p.faint)
                        .font_features(theme::tabular())
                        .child(format!("×{}", self.count)),
                )
            })
            // The engine takes only what the name leaves ("Video Decode"
            // beside a long name gives way first).
            .when_some(self.engine.clone(), |line, engine| {
                line.child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(theme::font(11.5))
                        .text_color(p.faint)
                        .child(engine),
                )
            });
        let figure = |text: String| {
            div()
                .flex_shrink_0()
                .w(figure_width)
                .text_right()
                .whitespace_nowrap()
                .font_weight(FontWeight::SEMIBOLD)
                .font_features(theme::tabular())
                .child(text)
        };
        let line = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(match self.image.clone() {
                Some(image) => img(image).size(px(16.)).flex_shrink_0().into_any_element(),
                None => icon(self.glyph.unwrap_or("AppIcon"), p.muted)
                    .size(px(16.))
                    .flex_shrink_0()
                    .into_any_element(),
            })
            .child(name)
            .children(self.values.iter().take(columns).cloned().map(figure));
        let bar = div()
            .ml(px(24.))
            .h(px(3.))
            .rounded(px(2.))
            .bg(p.stroke)
            .overflow_hidden()
            .child(
                div()
                    .h_full()
                    .w(relative(self.share.clamp(0., 1.)))
                    .rounded(px(2.))
                    .bg(color.opacity(0.8)),
            );
        div()
            .flex_1()
            .min_w_0()
            .h_full()
            .pl(px(8.))
            .flex()
            .flex_col()
            .justify_center()
            .gap(px(4.))
            .child(line)
            .child(bar)
    }
}

impl Flyout {
    /// A click shows the application on the processes page. A right
    /// click or "⋯" opens its menu.
    fn detail_row(
        &self,
        index: usize,
        app: &Listed,
        body: Div,
        p: Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let group: SharedString = format!("detail-row-{index}").into();
        let open = self.detail_menu.as_deref() == Some(app.key.as_str());
        let bounds = self.detail_rows.clone();
        let key = app.key.clone();
        let menu_key = key.clone();
        let more = div()
            .id(("detail-more", index))
            .role(Role::Button)
            .aria_label(label("components.taskbar.detail.more"))
            .flex_shrink_0()
            .size(px(24.))
            .mx(px(2.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(4.))
            .hover(|s| s.bg(p.hover))
            .child(icon("MoreIcon", p.muted).size(px(14.)))
            // Clear rather than hidden: a hidden button takes no presses and
            // leaves assistive technology nothing to find.
            .when(open, |more| more.bg(p.press))
            .when(!open, |more| {
                more.opacity(0.)
                    .group_hover(group.clone(), |style| style.opacity(1.))
            })
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                this.toggle_detail_menu(&menu_key, cx);
            }));
        let reveal = Ask::Reveal(json!(app.pid), json!(app.create_time));
        let context_key = key.clone();
        app.button()
            .group(group)
            .when(open, |row| row.bg(p.hover))
            .when(!open, |row| row.hover(|s| s.bg(p.hover)))
            .child(body)
            .child(more)
            // Where its menu opens.
            .child(
                canvas(
                    move |row, _, _| {
                        bounds.borrow_mut().insert(key.clone(), row);
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0(),
            )
            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                this.ask(reveal.clone(), window, cx)
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, _: &MouseDownEvent, _, cx| {
                    this.detail_menu = Some(context_key.clone());
                    cx.notify();
                }),
            )
            .into_any_element()
    }

    /// The menu of the application whose "⋯" or right click opened it:
    /// under its row, or over it where the card has no room below.
    fn detail_menu(
        &self,
        detail: &Detail,
        p: Palette,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let key = self.detail_menu.as_deref()?;
        let app = detail
            .apps
            .listed
            .iter()
            .find(|app| app.key == key)?
            .clone();
        let row = *self.detail_rows.borrow().get(key)?;
        let item = |id: &'static str,
                    glyph: &'static str,
                    text: String,
                    ask: Option<Ask>,
                    danger: bool,
                    cx: &mut Context<Self>| {
            let ink = if danger { p.danger } else { p.ink };
            let enabled = ask.is_some();
            div()
                .id(id)
                .role(Role::MenuItem)
                .aria_label(text.clone())
                .h(px(MENU_ROW))
                .px(px(10.))
                .flex()
                .items_center()
                .gap(px(10.))
                .rounded(px(4.))
                .when(enabled, |item| item.hover(|s| s.bg(p.hover)))
                .when(!enabled, |item| item.opacity(0.45))
                .child(icon(glyph, ink).size(px(16.)))
                .child(div().text_color(ink).child(text))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .when_some(ask, |item, ask| {
                    item.on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        this.detail_menu = None;
                        this.ask(ask.clone(), window, cx);
                    }))
                })
        };
        let path = app
            .path
            .as_deref()
            .filter(|path| !path.is_empty())
            .map(str::to_owned);
        let end = if app.count > 1 {
            theme::counted("processes.menu.endAll", app.count as u64, &[])
        } else {
            label("common.endProcess")
        };
        let menu = div()
            .id("detail-menu")
            .role(Role::Menu)
            .w(px(MENU_WIDTH))
            .p(px(4.))
            .flex()
            .flex_col()
            .rounded(px(8.))
            .border_1()
            .border_color(p.stroke_strong)
            .bg(widgets::solid(p.flyout))
            .text_size(theme::font(13.))
            .child(item(
                "detail-menu-reveal",
                "GoToIcon",
                label("common.goToProcess"),
                Some(Ask::Reveal(json!(app.pid), json!(app.create_time))),
                false,
                cx,
            ))
            .child(item(
                "detail-menu-locate",
                "FolderIcon",
                label("common.openFileLocation"),
                path.map(Ask::Locate),
                false,
                cx,
            ))
            .child(div().h(px(1.)).mx(px(6.)).my(px(4.)).bg(p.stroke))
            .child(item(
                "detail-menu-end",
                "EndIcon",
                end,
                app.ready
                    .then(|| Ask::End(app.key.clone(), app.name.clone())),
                true,
                cx,
            ));
        // Under the row's "⋯", its right edge a little in from the row's.
        let target = Bounds::from_corners(
            point(row.left(), row.top()),
            point(row.right() - px(4.), row.bottom() - px(4.)),
        );
        Some(
            deferred(
                anchored()
                    .attach(target, gpui_kit::gpui::Anchor::BottomRight)
                    .anchor(gpui_kit::gpui::Anchor::TopRight)
                    .child(menu),
            )
            .with_priority(1)
            .into_any_element(),
        )
    }

    /// Opens the menu of the application `key`, or closes it when open.
    fn toggle_detail_menu(&mut self, key: &str, cx: &mut Context<Self>) {
        self.detail_menu = match self.detail_menu.take() {
            Some(open) if open == key => None,
            _ => Some(key.to_owned()),
        };
        cx.notify();
    }

    fn close_detail_menu(&mut self, cx: &mut Context<Self>) {
        if self.detail_menu.take().is_some() {
            cx.notify();
        }
    }
}

/// The main value's recent curve: an area under a line in the device's
/// colour, and a pair's second rate as a fainter line.
fn curve(curves: Vec<Vec<f32>>, color: Hsla) -> Div {
    div()
        .flex_shrink_0()
        .w(px(CURVE_WIDTH))
        .h(px(CURVE_HEIGHT))
        .child(
            canvas(
                |_, _, _| {},
                move |bounds, _, window, _| {
                    let height = f32::from(bounds.size.height);
                    let width = f32::from(bounds.size.width);
                    let at = |index: usize, count: usize, value: f32| {
                        point(
                            bounds.origin.x + px(width * index as f32 / (count.max(2) - 1) as f32),
                            bounds.origin.y + px(height - 1. - (height - 2.) * value.clamp(0., 1.)),
                        )
                    };
                    let line = |values: &[f32]| {
                        let mut stroke = PathBuilder::stroke(px(1.5));
                        for (index, value) in values.iter().enumerate() {
                            if index == 0 {
                                stroke.move_to(at(index, values.len(), *value));
                            } else {
                                stroke.line_to(at(index, values.len(), *value));
                            }
                        }
                        stroke.build().ok()
                    };
                    // The second of a pair under the first, fainter.
                    if let Some(second) = curves.get(1).filter(|values| values.len() > 1)
                        && let Some(path) = line(second)
                    {
                        window.paint_path(path, color.opacity(0.45));
                    }
                    let Some(first) = curves.first().filter(|values| values.len() > 1) else {
                        return;
                    };
                    let mut fill = PathBuilder::fill();
                    fill.move_to(point(bounds.origin.x, bounds.bottom()));
                    for (index, value) in first.iter().enumerate() {
                        fill.line_to(at(index, first.len(), *value));
                    }
                    fill.line_to(point(bounds.right(), bounds.bottom()));
                    fill.close();
                    if let Ok(path) = fill.build() {
                        window.paint_path(path, color.opacity(0.16));
                    }
                    if let Some(path) = line(first) {
                        window.paint_path(path, color);
                    }
                },
            )
            .size_full(),
        )
}

#[cfg(test)]
mod tests {
    use super::{GRACE, keep_monitor_card};
    use std::time::Instant;

    #[test]
    fn hiding_the_source_closes_even_a_pointed_at_card() {
        let monitor = Some([0, 20, 20, 30]);
        let card = [0, 0, 20, 15];
        let now = Instant::now();
        let mut away = None;
        assert!(keep_monitor_card(monitor, card, [10, 10], &mut away, now));
        assert!(!keep_monitor_card(None, card, [10, 10], &mut away, now));
        assert!(keep_monitor_card(monitor, card, [10, 18], &mut away, now));
        assert!(!keep_monitor_card(
            monitor,
            card,
            [10, 18],
            &mut away,
            now + GRACE
        ));
    }
}
