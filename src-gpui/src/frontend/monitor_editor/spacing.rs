//! How far apart what a monitor shows stands, in its editor: one choice for
//! all of it, which is on the first page as well (`home`), and each gap by
//! itself. While the pointer is on one, the monitor on the stage has it
//! marked wherever it is.
use super::look::Slide;
use super::*;
use crate::settings::{Density, Gap};
use argus_view_logic::taskbar_layout::{Look, aligns};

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
    /// Marks `gap` on the stage while the pointer is `over` its row; one
    /// being dragged stays marked.
    fn point_out(&mut self, gap: Gap, over: bool, cx: &mut Context<Self>) {
        let pointed = if over {
            Some(gap)
        } else if self.editor.pointed == Some(gap) {
            None
        } else {
            return;
        };
        if self.editor.pointed != pointed {
            self.editor.pointed = pointed;
            self.notify_editor(cx);
        }
    }

    /// Whether the taskbar's readings can keep to a side in their style.
    pub(in crate::frontend) fn bar_aligns(&self) -> bool {
        aligns(self.held.settings.taskbar_monitor.style, vertical_bar())
    }

    /// The page of the gaps, in one column or two with the second so wide:
    /// how dense the monitor is, in `room` or there, and each gap its style
    /// has.
    pub(super) fn spacing_cards(
        &mut self,
        second: Option<f32>,
        room: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Vec<AnyElement>, Vec<AnyElement>) {
        let monitor = self.editor.subject;
        let settings = self.held.settings.settings.clone();
        let desc = label("components.spacing.desc");
        let heading = label("components.spacing.overall");
        let room = second.unwrap_or(room);
        let density = self.density_card(heading, monitor, room, window, cx);
        let whole = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(density)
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
                let pointed = self.editor.pointed == Some(gap);
                div()
                    .id(SharedString::from(format!("gap-row-{}", gap.name())))
                    .when(pointed, |row| row.bg(self.nav.palette.accent.opacity(0.08)))
                    .on_hover(cx.listener(move |this, over: &bool, _, cx| {
                        this.point_out(gap, *over, cx);
                    }))
                    .child(row)
                    .into_any_element()
            })
            .collect();
        let gaps = self.editor_card(Some(label("components.spacing.each")), gaps);
        // Beside each other the sliders have the wider column.
        if second.is_some() {
            (vec![gaps], vec![whole])
        } else {
            (vec![whole], vec![gaps])
        }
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
