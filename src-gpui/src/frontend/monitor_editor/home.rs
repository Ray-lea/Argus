//! The first page of the editor: the styles as they look, the readings of
//! each device the monitor shows with the sets that replace them, how dense it
//! is, and the looks of one's own (`looks`).
use super::shots::{Frame, Pick, View};
use super::*;
use crate::frontend::monitors::{DeviceOrder, metric_color};
use crate::frontend::pages::components::TASKBAR_STYLES;
use crate::settings::Density;
use argus_view_logic::reading_sets::{ReadingSet, same_readings};

/// How high the desktop's monitor shows at each density.
const DENSITY: f32 = 124.;
/// The least a picture of a panel of fixed width takes to show all of that.
const PANEL: f32 = 250.;
/// The names of the devices before their readings, in one column: the least
/// and the most it takes, and what is in it before a name.
const DEVICE: (f32, f32) = (92., 150.);
const MARK: f32 = 3. + 8.;
/// How wide the column of `names` is: a name goes on two lines, and the
/// widest word of any fits on one.
fn names_width(names: &[SharedString], window: &Window, cx: &App) -> f32 {
    let widest = names
        .iter()
        .flat_map(|name| name.split_whitespace())
        .map(|word| f32::from(theme::text_width(word, theme::font(13.), window, cx)))
        .fold(0., f32::max);
    // A little more than the word: a line broken at its very end would not
    // hold it.
    (MARK + widest.ceil() + 1.).clamp(DEVICE.0, DEVICE.1)
}

impl Desktop {
    /// The first page, in columns `room` wide: the look, and what the monitor
    /// shows. In one rather than `two`, that comes right under the styles.
    pub(super) fn home_cards(
        &mut self,
        (two, room): (bool, f32),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Vec<AnyElement>, Vec<AnyElement>) {
        let monitor = self.editor.subject;
        let styles = match monitor {
            Monitor::Desktop => self.desk_styles(room, window, cx),
            Monitor::Taskbar => self.bar_styles(room, window, cx),
        };
        let heading = label("components.spacing.title");
        let density = self.density_card(heading, monitor, room, window, cx);
        // It comes and goes with the choices made: nothing over it moves.
        let looks = self.looks_card(monitor, room, window, cx);
        let (chosen, _) = self.monitor_readings(monitor);
        let sensors = self.chosen_sensor_bar(content::sensors_bar(monitor), chosen, cx);
        let shown = self.shown_card(monitor, window, cx);
        let shown = sensors.into_iter().chain([shown]);
        let own = std::iter::once(density).chain(looks);
        if two {
            let look = std::iter::once(styles).chain(own);
            (look.collect(), shown.collect())
        } else {
            (vec![styles], shown.chain(own).collect())
        }
    }

    /// `body` under a quiet heading with `controls` at its end.
    pub(super) fn headed(
        &self,
        heading: String,
        controls: Vec<AnyElement>,
        body: AnyElement,
    ) -> AnyElement {
        let p = self.nav.palette;
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_x(px(12.))
                    .gap_y(px(6.))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(60.))
                            .text_size(theme::font(12.))
                            .text_color(p.muted)
                            .child(heading),
                    )
                    .children(controls),
            )
            .child(body)
            .into_any_element()
    }

    /// The taskbar monitor's styles, each as its first readings look in it,
    /// in a column `room` wide.
    fn bar_styles(&mut self, room: f32, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let chosen = self.held.settings.taskbar_monitor.style;
        let choices = TASKBAR_STYLES
            .iter()
            .map(|&key| {
                let style = TaskbarStyle::from(key.to_owned());
                Pick {
                    key,
                    name: label(&format!("components.taskbar.style.{key}")),
                    patch: MonitorPatch::Taskbar(TaskbarMonitorPatch {
                        style: Some(style),
                        ..Default::default()
                    }),
                    on: style == chosen,
                }
            })
            .collect();
        let (view, frame) = (View::First(2, 1), Frame::new(room, Frame::BAR));
        let choices = self.editor_picks("taskbarStyle", choices, &view, frame, window, cx);
        self.headed(label("components.taskbar.style.title"), Vec::new(), choices)
    }

    /// Compact, standard or loose, each as the monitor's first groups look so
    /// dense, in a column `room` wide: another puts back the gaps set by hand.
    pub(super) fn density_card(
        &mut self,
        heading: String,
        monitor: Monitor,
        room: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let settings = &self.held.settings;
        let (now, high) = match monitor {
            Monitor::Desktop => (settings.desktop_monitor.density, DENSITY),
            Monitor::Taskbar => (settings.taskbar_monitor.density(), Frame::BAR),
        };
        let choices = Density::ALL
            .into_iter()
            .map(|density| Pick {
                key: density.name(),
                name: label(&format!("components.spacing.{}", density.name())),
                patch: spacing::density_patch(monitor, density),
                on: density == now,
            })
            .collect();
        let desktop = &settings.desktop_monitor;
        let strip = desktop.layout == DeskLayout::Strip;
        // The panel of these is as wide with few readings as with many.
        let wide = !strip && !desktop.shown_style().blocks();
        let of_desktop = monitor == Monitor::Desktop;
        // Drawn as large as each other, for the gaps to compare; strips under
        // one another, for their lengths to.
        let frame = Frame {
            whole: false,
            least: match of_desktop {
                true if strip => room,
                true if wide => PANEL,
                _ => 150.,
            },
            ..Frame::new(room, high)
        };
        // Two groups, for what is between them and between their readings.
        let view = View::First(2, 2);
        let choices = self.editor_picks("density", choices, &view, frame, window, cx);
        self.headed(heading, Vec::new(), choices)
    }

    /// The devices the monitor shows, a row of readings each, and those it
    /// can; over them the sets that replace them all.
    fn shown_card(&self, monitor: Monitor, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.nav.palette;
        let devices = self.editor_devices(monitor);
        let offered = devices
            .iter()
            .flat_map(|device| device.choices.iter().map(|choice| choice.reading.clone()))
            .collect::<Vec<_>>();
        let sets = self.set_chips(monitor, &offered, cx);
        let (listed, more): (Vec<_>, Vec<_>) = devices
            .into_iter()
            .partition(|device| device.shown() || self.editor.listed.contains(&device.key));
        let names = listed
            .iter()
            .map(|device| SharedString::from(device.title.clone()))
            .collect::<Vec<_>>();
        let width = names_width(&names, window, cx);
        let mut rows = listed
            .iter()
            .map(|device| {
                let name = device.title.clone();
                let detail = device.detail.clone();
                let mut tip = name.clone();
                if !detail.is_empty() {
                    tip = format!("{tip}\n{detail}");
                }
                div()
                    .px(px(14.))
                    .py(px(7.))
                    .flex()
                    .items_start()
                    .gap(px(10.))
                    .child(
                        div()
                            .id(SharedString::from(format!("home-{}", device.key)))
                            .flex_none()
                            .w(px(width))
                            .min_h(px(parts::CHIP))
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(
                                div()
                                    .flex_none()
                                    .w(px(3.))
                                    .h(px(14.))
                                    .rounded(px(1.5))
                                    .bg(metric_color(device.metric, p)),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .whitespace_normal()
                                    .line_clamp(3)
                                    .text_ellipsis()
                                    .child(name),
                            )
                            .tooltip(move |window, cx| widgets::tooltip(tip.clone(), window, cx)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(self.reading_chips(monitor, device, cx)),
                    )
                    .into_any_element()
            })
            .collect::<Vec<_>>();
        if rows.is_empty() {
            rows.push(self.editor_note(label("components.editor.empty")));
        }
        if !more.is_empty() {
            let add = self.more_devices(monitor, &more, cx);
            rows.push(
                div()
                    .px(px(14.))
                    .pt(px(12.))
                    .pb(px(8.))
                    .child(add)
                    .into_any_element(),
            );
        }
        let card = self.editor_card(None, rows);
        self.headed(label("components.metrics.title"), vec![sets], card)
    }

    /// The sets of readings to put in place of those shown.
    fn set_chips(
        &self,
        monitor: Monitor,
        offered: &[Reading],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.nav.palette;
        let (chosen, _) = self.monitor_readings(monitor);
        let sets = match monitor {
            Monitor::Desktop => ReadingSet::DESKTOP,
            Monitor::Taskbar => ReadingSet::TASKBAR,
        };
        let chips = sets.into_iter().filter_map(|set| {
            let readings = set.readings(offered);
            if readings.is_empty() {
                return None;
            }
            let on = same_readings(chosen, &readings);
            let id = SharedString::from(format!("set-{}", set.key()));
            let name = label(&format!("components.editor.set.{}", set.key()));
            Some(
                self.btn_small(id.clone(), name.clone(), None, Tone::Plain)
                    .accessibility_label(format!(
                        "{}: {name}",
                        label("components.editor.set.title")
                    ))
                    .aria_toggled(if on { Toggled::True } else { Toggled::False })
                    .when(on, |chip| {
                        chip.border_color(p.accent).bg(p.accent.opacity(0.12))
                    })
                    .children(self.editor_anchor(id))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if !on {
                            this.put_set(monitor, set, readings.clone(), window, cx);
                        }
                    })),
            )
        });
        let chips = chips.collect::<Vec<_>>();
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(6.))
            .child(
                div()
                    .mr(px(2.))
                    .text_size(theme::font(12.))
                    .text_color(p.muted)
                    .child(label("components.editor.set.title")),
            )
            .children(chips)
            .into_any_element()
    }

    /// Has `monitor` show the `readings` of `set` alone, in the order its
    /// devices were arranged in.
    fn put_set(
        &mut self,
        monitor: Monitor,
        set: ReadingSet,
        readings: Vec<Reading>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (_, order) = self.monitor_readings(monitor);
        let positions = DeviceOrder::saved(order, &readings);
        let readings = positions.readings(self.snapshot.as_deref(), order, readings);
        let readings = readings.iter().map(Reading::text).collect();
        self.editor.listed.clear();
        self.choose_metrics(monitor, readings, window, cx);
        let name = label(&format!("components.editor.set.{}", set.key()));
        self.say(tr!("components.editor.said.set", name = name), cx);
    }
}
