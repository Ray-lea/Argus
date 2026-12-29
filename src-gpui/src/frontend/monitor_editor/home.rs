//! The first page of the editor: the styles as they look, the readings of
//! each device the monitor shows with the sets that replace them, how dense it
//! is, the looks of one's own (`looks`), and the way to the other pages, each
//! with what is set there.
use super::shots::{Frame, Pick, View};
use super::*;
use crate::frontend::layout::anchor_probe;
use crate::frontend::monitors::{DeviceOrder, metric_color};
use crate::frontend::pages::FontTarget;
use crate::frontend::pages::components::TASKBAR_STYLES;
use crate::frontend::theme::Chosen;
use crate::settings::{
    Align, BarGraph, BarPlate, Density, DeskStyle, Gap, Separator, TaskbarPlace,
};
use argus_view_logic::reading_sets::{ReadingSet, same_readings};

/// How high the desktop's monitor shows at each density.
const DENSITY: f32 = 124.;
/// The names of the devices before their readings, in one column: the least
/// and the most it takes, and what is in it before a name.
const DEVICE: (f32, f32) = (92., 150.);
const MARK: f32 = 3. + 8.;
/// The least the way to another page is wide.
const MORE: f32 = 160.;

/// In how many columns the ways to the other pages stand in `room`: never in
/// four, which would leave the last alone in its line.
fn ways_across(room: f32) -> u16 {
    match ((room + 8.) / (MORE + 8.)) as u16 {
        0 | 1 => 1,
        2 => 2,
        3 | 4 => 3,
        _ => 5,
    }
}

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
        // Drawn as large as each other, for the gaps to compare.
        let frame = Frame {
            whole: false,
            ..Frame::new(room, high)
        };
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

    /// The way to the other pages, each with what is set on it, `room` wide.
    pub(super) fn more_sheets(&self, room: f32, cx: &mut Context<Self>) -> AnyElement {
        let p = self.nav.palette;
        let monitor = self.editor.subject;
        let ways = Sheet::MORE.map(|sheet| {
            let id = SharedString::from(format!("editor-more-{}", sheet.key()));
            let (name, says) = (sheet.name(monitor), self.sheet_says(sheet, monitor));
            let glyph = match sheet {
                Sheet::Home | Sheet::Shape => "ShapeIcon",
                Sheet::Spacing => "SpacingIcon",
                Sheet::Text => "FontFamilyIcon",
                Sheet::Order => "OrderIcon",
                Sheet::Place if monitor == Monitor::Desktop => "AppIcon",
                Sheet::Place => "TrayIcon",
            };
            Button::new(id.clone())
                .relative()
                .min_w_0()
                .h_auto()
                .min_h(px(52.))
                .px(px(12.))
                .py(px(6.))
                .gap(px(12.))
                .justify_start()
                .rounded(px(7.))
                .border_1()
                .border_color(p.stroke)
                .bg(p.layer)
                .hover(move |way| way.bg(p.control_hover))
                .active(move |way| way.bg(p.press))
                .text_size(theme::font(13.))
                .line_height(theme::line_height())
                .text_color(p.ink)
                .accessibility_label(format!("{name}: {says}"))
                .child(icon(glyph, p.muted).size(px(16.)).flex_none())
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .items_start()
                        .child(div().w_full().whitespace_normal().line_clamp(2).child(name))
                        .child(
                            div()
                                .w_full()
                                .whitespace_normal()
                                .line_clamp(2)
                                .text_size(theme::font(12.))
                                .text_color(p.muted)
                                .child(says),
                        ),
                )
                .children(self.editor_anchor(id))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.follow_hint(tour::Hint::More);
                    this.show_sheet(sheet, cx);
                }))
        });
        let ways = div()
            .relative()
            .grid()
            .grid_cols(ways_across(room))
            .gap(px(8.))
            .children(ways)
            .child(anchor_probe("editor-more", self.nav.anchors.clone()))
            .into_any_element();
        self.headed(label("components.editor.more.title"), Vec::new(), ways)
    }

    /// What is set on `sheet`, in a few words.
    fn sheet_says(&self, sheet: Sheet, monitor: Monitor) -> String {
        let settings = &self.held.settings;
        let (desktop, bar) = (&settings.desktop_monitor, &settings.taskbar_monitor);
        let of = |key: &str| label(&format!("components.{key}"));
        let mut words = Vec::new();
        match (sheet, monitor) {
            (Sheet::Home, _) => {}
            (Sheet::Shape, Monitor::Desktop) => {
                if desktop.style == DeskStyle::Tiles {
                    let graph = String::from(desktop.graph);
                    let graph = of(&format!("desktop.graph.{graph}"));
                    words.push(format!("{} {graph}", of("desktop.graph.title")));
                }
                words.push(format!("{} {}%", of("desktop.zoom.title"), desktop.zoom));
            }
            (Sheet::Shape, Monitor::Taskbar) => {
                if bar.style == TaskbarStyle::Labels {
                    words.push(of(if bar.rows == 1 {
                        "taskbar.rows.one"
                    } else {
                        "taskbar.rows.two"
                    }));
                }
                let graph = match bar.graph() {
                    BarGraph::None => None,
                    BarGraph::Curve => Some("curve"),
                    BarGraph::Bar => Some("bar"),
                };
                words.extend(graph.map(|graph| of(&format!("desktop.graph.{graph}"))));
                let plate = match bar.plate() {
                    BarPlate::None => None,
                    BarPlate::Card => Some("card"),
                    BarPlate::Capsule => Some("capsule"),
                };
                words.extend(plate.map(|plate| of(&format!("taskbar.plate.{plate}"))));
                let align = match bar.align {
                    Align::Auto => None,
                    Align::Left => Some("left"),
                    Align::Center => Some("center"),
                    Align::Right => Some("right"),
                };
                words.extend(align.map(|align| of(&format!("spacing.align.{align}"))));
                let separator = match bar.separator {
                    Separator::None => None,
                    Separator::Line => Some("line"),
                    Separator::Dot => Some("dot"),
                };
                words.extend(separator.map(|name| of(&format!("spacing.separator.{name}"))));
            }
            (Sheet::Spacing, _) => {
                let (density, gaps) = match monitor {
                    Monitor::Desktop => (desktop.density, desktop.gaps),
                    Monitor::Taskbar => (bar.density(), bar.gaps),
                };
                words.push(of(&format!("spacing.{}", density.name())));
                let set = Gap::ALL
                    .iter()
                    .filter(|gap| gaps.get(**gap).is_some())
                    .count();
                if set > 0 {
                    words.push(tr!("components.spacing.adjusted", count = set));
                }
            }
            (Sheet::Text, _) => {
                let target = FontTarget::Monitor(monitor);
                words.push(match self.chosen_font(target) {
                    Chosen::Applied(name) => self.shown_family(&name),
                    _ => target.default_family().to_string(),
                });
                words.extend(self.format_says(monitor));
            }
            (Sheet::Order, _) => {
                let shelves = self.shelves(monitor);
                let count = shelves.iter().map(|shelf| shelf.readings().len());
                let count = count.sum::<usize>();
                if count > 0 {
                    words.push(tr!(
                        "components.editor.group.summary",
                        groups = shelves.len(),
                        count = count
                    ));
                }
            }
            (Sheet::Place, Monitor::Desktop) => {
                for (on, name) in [
                    (desktop.topmost, "topmost"),
                    (desktop.locked, "locked"),
                    (desktop.click_through, "clickThrough"),
                ] {
                    if on {
                        words.push(of(&format!("desktop.{name}.title")));
                    }
                }
            }
            (Sheet::Place, Monitor::Taskbar) => {
                words.push(of(match crate::shell::taskbar_place(bar) {
                    TaskbarPlace::Tray => "taskbar.place.tray",
                    TaskbarPlace::Start => "taskbar.place.start",
                }));
            }
        }
        if words.is_empty() {
            return label("components.editor.more.usual");
        }
        words.join(&label("common.listSeparator"))
    }
}

#[cfg(test)]
mod tests {
    use super::ways_across;

    #[test]
    fn no_way_to_another_page_stands_alone_in_its_line() {
        for room in 100..1400 {
            let across = usize::from(ways_across(room as f32));
            let last = super::Sheet::MORE.len() % across;
            assert!(across == 1 || last != 1 || across == 2, "{room}: {across}");
        }
        assert_eq!(ways_across(530.), 3);
        assert_eq!(ways_across(1000.), 5);
    }
}
