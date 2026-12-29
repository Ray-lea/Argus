//! How far apart what a monitor shows stands, in its editor: one choice for
//! all of it, which is on the first page as well (`home`), and each gap with
//! a drawing of where it is. For the page of the taskbar's shape, which side
//! its readings keep to and what stands between two devices.
use super::look::Slide;
use super::*;
use crate::settings::{Align, Density, Gap, Separator, TaskbarMonitor};
use argus_view_logic::taskbar_layout::{Look, aligns};

/// The size a gap is drawn at beside its slider.
const DRAWN: (f32, f32) = (44., 26.);

/// What a gap is drawn with: a device's or the monitor's outline, a line of
/// text, a quieter one (a name, a unit), and the gap.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    Frame,
    Text,
    Quiet,
    Gap,
}

/// `gap` between what it sets apart: rectangles from the left and the top.
fn drawing(gap: Gap) -> &'static [(Part, [f32; 4])] {
    use Part::{Frame, Quiet, Text};
    match gap {
        Gap::Edge => &[
            (Part::Gap, [1., 4., 9., 18.]),
            (Part::Gap, [34., 4., 9., 18.]),
            (Frame, [0., 3., 44., 20.]),
            (Text, [12., 10., 20., 6.]),
        ],
        Gap::Groups => &[
            (Frame, [0., 3., 17., 20.]),
            (Text, [4., 10., 9., 6.]),
            (Part::Gap, [18., 3., 8., 20.]),
            (Frame, [27., 3., 17., 20.]),
            (Text, [31., 10., 9., 6.]),
        ],
        Gap::Inside => &[
            (Part::Gap, [1., 2., 8., 22.]),
            (Part::Gap, [35., 2., 8., 22.]),
            (Part::Gap, [9., 2., 26., 6.]),
            (Part::Gap, [9., 18., 26., 6.]),
            (Frame, [0., 1., 44., 24.]),
            (Text, [11., 10., 22., 6.]),
        ],
        Gap::Within => &[
            (Text, [0., 9., 16., 8.]),
            (Part::Gap, [18., 4., 8., 18.]),
            (Text, [28., 9., 16., 8.]),
        ],
        Gap::Name => &[
            (Quiet, [0., 10., 12., 6.]),
            (Part::Gap, [14., 4., 7., 18.]),
            (Text, [23., 8., 21., 10.]),
        ],
        Gap::Unit => &[
            (Text, [0., 8., 21., 10.]),
            (Part::Gap, [23., 4., 7., 18.]),
            (Quiet, [32., 12., 12., 6.]),
        ],
        Gap::Rows => &[
            (Text, [6., 1., 32., 7.]),
            (Part::Gap, [6., 9.5, 32., 7.]),
            (Text, [6., 18., 32., 7.]),
        ],
    }
}

/// What a gap of `monitor` is called.
pub(super) fn gap_name(monitor: Monitor, gap: Gap) -> String {
    label(match (gap, monitor) {
        (Gap::Edge, Monitor::Desktop) => "components.spacing.edge",
        (Gap::Edge, Monitor::Taskbar) => "components.spacing.ends",
        (Gap::Groups, _) => "components.spacing.groups",
        (Gap::Inside, _) => "components.spacing.inside",
        (Gap::Within, _) => "components.spacing.within",
        (Gap::Name, _) => "components.spacing.name",
        (Gap::Unit, _) => "components.spacing.unit",
        (Gap::Rows, _) => "components.spacing.rows",
    })
}

impl Desktop {
    /// Whether the taskbar's readings can keep to a side in their style.
    pub(in crate::frontend) fn bar_aligns(&self) -> bool {
        aligns(self.held.settings.taskbar_monitor.style, vertical_bar())
    }

    /// Which side the taskbar's readings keep to, where the style has any
    /// choice, and what stands between two devices.
    pub(super) fn arrangement_rows(
        &self,
        bar: &TaskbarMonitor,
        cx: &Context<Self>,
    ) -> Vec<AnyElement> {
        let mut rows = Vec::new();
        if self.bar_aligns() {
            rows.push(self.align_row(bar.align, cx));
        }
        rows.push(self.separator_row(bar.separator, cx));
        rows
    }

    /// The page of the gaps, in one column or `two`: how dense the monitor
    /// is, and each gap its style has.
    pub(super) fn spacing_cards(
        &mut self,
        two: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Vec<AnyElement>, Vec<AnyElement>) {
        let monitor = self.editor.subject;
        let settings = self.held.settings.settings.clone();
        let desc = label("components.spacing.desc");
        let whole = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(self.density_card(label("components.spacing.overall"), monitor, cx))
            .child(
                div()
                    .text_size(theme::font(12.))
                    .text_color(self.nav.palette.muted)
                    .child(desc),
            )
            .into_any_element();
        let gaps = Gap::ALL
            .into_iter()
            .filter(|gap| Slide::Gap(monitor, *gap).usual(&settings).is_some())
            .map(|gap| {
                let row = self.slide_row(Slide::Gap(monitor, gap), window, cx);
                div()
                    .flex()
                    .items_center()
                    .pl(px(parts::SIDE))
                    .child(self.gap_drawing(gap))
                    .child(div().flex_1().min_w_0().child(row))
                    .into_any_element()
            })
            .collect();
        let gaps = self.editor_card(Some(label("components.spacing.each")), gaps);
        // Beside each other the sliders have the wider column.
        if two {
            (vec![gaps], vec![whole])
        } else {
            (vec![whole], vec![gaps])
        }
    }

    fn align_row(&self, now: Align, cx: &Context<Self>) -> AnyElement {
        let choices = [
            ("auto", Align::Auto),
            ("left", Align::Left),
            ("center", Align::Center),
            ("right", Align::Right),
        ]
        .into_iter()
        .map(|(name, align)| {
            let patch = MonitorPatch::Taskbar(TaskbarMonitorPatch {
                align: Some(align),
                ..Default::default()
            });
            let name = label(&format!("components.spacing.align.{name}"));
            (name, patch, now == align)
        })
        .collect();
        let choices = self.monitor_segments("setting-taskbarAlign", choices, cx);
        self.editor_row(label("components.spacing.align.title"), None, vec![choices])
    }

    fn separator_row(&self, now: Separator, cx: &Context<Self>) -> AnyElement {
        let choices = [
            ("none", Separator::None),
            ("line", Separator::Line),
            ("dot", Separator::Dot),
        ]
        .into_iter()
        .map(|(name, separator)| {
            let patch = MonitorPatch::Taskbar(TaskbarMonitorPatch {
                separator: Some(separator),
                ..Default::default()
            });
            let name = label(&format!("components.spacing.separator.{name}"));
            (name, patch, now == separator)
        })
        .collect();
        let choices = self.monitor_segments("setting-taskbarSeparator", choices, cx);
        self.editor_row(
            label("components.spacing.separator.title"),
            None,
            vec![choices],
        )
    }

    /// Where `gap` is: two readings, a name and its value, a tile's content.
    fn gap_drawing(&self, gap: Gap) -> Div {
        let p = self.nav.palette;
        div()
            .relative()
            .flex_none()
            .w(px(DRAWN.0))
            .h(px(DRAWN.1))
            .children(drawing(gap).iter().map(|(part, [x, y, width, height])| {
                let shape = div()
                    .absolute()
                    .left(px(*x))
                    .top(px(*y))
                    .w(px(*width))
                    .h(px(*height));
                match part {
                    Part::Frame => shape
                        .rounded(px(3.))
                        .border_1()
                        .border_color(p.stroke_strong),
                    Part::Text => shape.rounded(px(1.5)).bg(p.ink.opacity(0.55)),
                    Part::Quiet => shape.rounded(px(1.5)).bg(p.ink.opacity(0.28)),
                    Part::Gap => shape.rounded(px(1.)).bg(p.accent.opacity(0.42)),
                }
            }))
    }
}

/// `monitor` at `density`, no gap of it set by hand.
pub(super) fn density_patch(monitor: Monitor, density: Density) -> MonitorPatch {
    match monitor {
        Monitor::Desktop => MonitorPatch::Desktop(DesktopMonitorPatch {
            density: Some(density),
            ..Default::default()
        }),
        Monitor::Taskbar => MonitorPatch::Taskbar(TaskbarMonitorPatch {
            density: Some(density),
            ..Default::default()
        }),
    }
}

/// `gap` of `monitor` set to `width`, or back to its density's.
pub(super) fn gap_patch(monitor: Monitor, gap: Gap, width: Option<u8>) -> MonitorPatch {
    let gaps = Some(Box::new([(gap.name().to_owned(), width)].into()));
    match monitor {
        Monitor::Desktop => MonitorPatch::Desktop(DesktopMonitorPatch {
            gaps,
            ..Default::default()
        }),
        Monitor::Taskbar => MonitorPatch::Taskbar(TaskbarMonitorPatch {
            gaps,
            ..Default::default()
        }),
    }
}

/// Whether the taskbar the monitor is on stands upright.
fn vertical_bar() -> bool {
    crate::shell::taskbar_reach().is_some_and(|reach| reach.vertical)
}

/// How wide `gap` of `monitor` is as `settings` have it, and while it is not
/// set by hand; none where the monitor shows no such gap.
pub(super) fn gap_widths(
    settings: &crate::settings::Settings,
    monitor: Monitor,
    gap: Gap,
) -> Option<(u8, u8)> {
    use argus_view_logic::desk_spacing::{desk_gap, desk_usual_gap};
    use argus_view_logic::taskbar_layout::gap_width;
    match monitor {
        Monitor::Desktop => {
            let look = &settings.desktop_monitor;
            Some((desk_gap(look, gap)?, desk_usual_gap(look, gap)?))
        }
        Monitor::Taskbar => {
            let vertical = vertical_bar();
            let look = Look::from(&settings.taskbar_monitor);
            let mut unset = look;
            unset.gaps.set(gap, None);
            Some((
                gap_width(look, gap, vertical)?,
                gap_width(unset, gap, vertical)?,
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{DRAWN, Part, drawing};
    use crate::settings::Gap;

    #[test]
    fn every_gap_is_drawn_in_its_box() {
        for gap in Gap::ALL {
            let parts = drawing(gap);
            assert!(parts.iter().any(|(part, _)| *part == Part::Gap), "{gap:?}");
            for (_, [x, y, width, height]) in parts {
                assert!(*x >= 0. && x + width <= DRAWN.0, "{gap:?}");
                assert!(*y >= 0. && y + height <= DRAWN.1, "{gap:?}");
            }
        }
    }
}
