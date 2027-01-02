//! The tabs over the settings: every page a click away from any other. They
//! stay where they are while the page under them scrolls.
use super::*;
use crate::frontend::layout::anchor_probe;
use crate::frontend::pages::FontTarget;
use crate::frontend::theme::Chosen;
use crate::settings::{Align, BarGraph, BarPlate, DeskStyle, Gap, Separator, TaskbarPlace};
use gpui_kit::base::Button;

/// How much room each tab has where its name goes beside its picture; under
/// it with less.
const BESIDE: f32 = 150.;

impl Desktop {
    /// The tabs in `room`, the page that shows marked.
    pub(super) fn sheet_tabs(&self, room: f32, cx: &mut Context<Self>) -> AnyElement {
        let p = self.nav.palette;
        let monitor = self.editor.subject;
        let beside = room >= BESIDE * Sheet::ALL.len() as f32;
        let tabs = Sheet::ALL.map(|sheet| {
            let on = sheet == self.editor.sheet;
            let id = SharedString::from(format!("editor-tab-{}", sheet.key()));
            let name = sheet.name(monitor);
            let glyph = match sheet {
                Sheet::Home => "StarIcon",
                Sheet::Shape => "ShapeIcon",
                Sheet::Spacing => "SpacingIcon",
                Sheet::Text => "FontFamilyIcon",
                Sheet::Order => "OrderIcon",
                Sheet::Place if monitor == Monitor::Desktop => "AppIcon",
                Sheet::Place => "TrayIcon",
            };
            // What is set there shows before one goes there.
            let says = self.sheet_says(sheet, monitor).filter(|_| !on);
            let color = if on { p.accent } else { p.muted };
            Button::new(id.clone())
                .relative()
                .flex_1()
                .min_w_0()
                .h_auto()
                .px(px(4.))
                .py(px(8.))
                .flex()
                .items_center()
                .map(|tab| {
                    if beside {
                        tab.justify_center().gap(px(8.))
                    } else {
                        // The pictures stand in one line, whatever goes on
                        // two under them.
                        tab.flex_col().justify_start().gap(px(4.))
                    }
                })
                .rounded(px(6.))
                .text_size(theme::font(if beside { 13. } else { 12. }))
                .line_height(relative(1.25))
                .text_color(if on { p.ink } else { p.muted })
                // The one that shows has it too, for the pointer leaving it to
                // be told: it would come back hovered once another shows.
                .hover(move |tab| {
                    if on {
                        tab
                    } else {
                        tab.bg(p.hover).text_color(p.ink)
                    }
                })
                .when(!on, |tab| tab.active(move |tab| tab.bg(p.press)))
                .role(Role::Tab)
                .aria_selected(on)
                .accessibility_label(name.clone())
                .when_some(says, |tab, says| {
                    tab.tooltip(move |window, cx| widgets::tooltip(says.clone(), window, cx))
                })
                .child(icon(glyph, color).size(px(16.)).flex_none())
                .child(
                    div()
                        .min_w_0()
                        .when(!beside, |text| text.w_full().text_center())
                        .whitespace_normal()
                        .line_clamp(2)
                        .child(name),
                )
                .when(on, |tab| {
                    tab.child(
                        div()
                            .absolute()
                            .bottom_0()
                            .left_0()
                            .right_0()
                            .flex()
                            .justify_center()
                            .child(div().w(px(24.)).h(px(3.)).rounded(px(1.5)).bg(p.accent)),
                    )
                })
                .children(self.editor_anchor(id))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.follow_hint(tour::Hint::More);
                    this.turn_sheet(sheet, cx);
                }))
        });
        div()
            .flex_none()
            .px(px(AROUND - 4.))
            .pt(px(6.))
            .border_b_1()
            .border_color(p.stroke)
            .child(
                div()
                    .relative()
                    .flex()
                    .gap(px(2.))
                    .children(tabs)
                    .child(anchor_probe("editor-tabs", self.nav.anchors.clone())),
            )
            .into_any_element()
    }

    /// What is set on `sheet`, in a few words; none where all is as usual.
    fn sheet_says(&self, sheet: Sheet, monitor: Monitor) -> Option<String> {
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
                if desktop.layout == DeskLayout::Strip && !desktop.stacks() {
                    words.push(of("desktop.pairs.beside"));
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
        (!words.is_empty()).then(|| words.join(&label("common.listSeparator")))
    }
}
