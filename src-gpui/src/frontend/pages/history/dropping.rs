//! A reading dragged onto the lanes: they show at once what letting it go
//! there would leave, and are as they were again where it would do nothing.
use super::state::{Drag, Drop};
use super::*;
use argus_view_logic::history_presets::Lane;

/// The lanes as they were when the drag began: the pointer's place is told by
/// them, not by the lanes that have since made room for what it carries.
#[derive(Clone, Debug)]
pub(super) struct Before {
    area: Bounds<Pixels>,
    /// Each lane as it was laid out: its id, its box, its plot.
    places: Vec<(u64, Bounds<Pixels>, Bounds<Pixels>)>,
    lanes: Vec<(u64, Lane)>,
}

impl Before {
    /// Where `reading` would go with the pointer at `at`: over a plot, laid
    /// over its lane; at a title or between lanes, a lane of its own there.
    fn target(&self, at: Point<Pixels>, reading: &str) -> Option<Drop> {
        let area = self.area;
        if at.x < area.left()
            || at.x > area.right()
            || at.y < area.top() - px(20.)
            || at.y > area.bottom() + px(30.)
        {
            return None;
        }
        let gap = px(lanes::GAP_Y / 2.);
        for (index, (id, lane, plot)) in self.places.iter().enumerate() {
            if at.y < lane.top() - gap || at.y > lane.bottom() + gap {
                continue;
            }
            if plot.contains(&at) {
                // Laid over itself, it would not show.
                let owner = self.lanes.iter().find(|(lane, _)| lane == id);
                return owner
                    .is_some_and(|(_, lane)| lane.reading != reading)
                    .then_some(Drop::Overlay(*id));
            }
            let below = at.y >= lane.top() + lane.size.height / 2.;
            return Some(Drop::Insert(index + usize::from(below)));
        }
        let below = self
            .places
            .last()
            .is_some_and(|(_, lane, _)| at.y > lane.bottom());
        Some(Drop::Insert(if below { self.places.len() } else { 0 }))
    }

    /// The lanes with `reading` dropped on `target`. One with a lane of its
    /// own already is moved there.
    fn with(&self, reading: &str, target: Option<Drop>) -> Vec<Lane> {
        let mut lanes = self
            .lanes
            .iter()
            .map(|(_, lane)| lane.clone())
            .collect::<Vec<_>>();
        match target {
            Some(Drop::Overlay(id)) => {
                if let Some(at) = self.lanes.iter().position(|(lane, _)| *lane == id) {
                    lanes[at].overlay = Some(reading.into());
                }
            }
            Some(Drop::Insert(mut index)) => {
                let lane = match lanes.iter().position(|lane| lane.reading == reading) {
                    Some(at) => {
                        index -= usize::from(at < index);
                        lanes.remove(at)
                    }
                    None => Lane::new(reading, None, 1.),
                };
                lanes.insert(index.min(lanes.len()), lane);
            }
            None => {}
        }
        lanes
    }
}

impl Desktop {
    /// A press on `id`, a reading to click or to drag onto the lanes.
    pub(super) fn history_take_reading(&mut self, id: String, at: Point<Pixels>) {
        self.perf.history.drag = Some(Drag::Reading {
            id,
            start: at,
            at,
            target: None,
            before: None,
        });
    }

    /// Follows the pointer with the reading it carries; the lanes show what
    /// letting go here leaves.
    pub(super) fn history_reading_move(
        &mut self,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(Drag::Reading {
            id,
            start,
            target: was,
            before,
            ..
        }) = self.perf.history.drag.clone()
        else {
            return;
        };
        if before.is_none() && (at - start).magnitude() <= 6. {
            return;
        }
        if before.is_none() && self.perf.history.chooser.is_some() {
            // The list goes, and its search box with the keys: Esc is taken
            // by the page.
            self.nav.focus.focus(window, cx);
        }
        let before = before.unwrap_or_else(|| {
            let geometry = self.perf.history.geometry.borrow();
            let ids = self.perf.history.live_lanes().map(|lane| lane.id);
            Rc::new(Before {
                area: geometry.area,
                places: geometry.lanes.clone(),
                lanes: ids.zip(self.perf.history.layout_lanes()).collect(),
            })
        });
        let target = before.target(at, &id);
        if target != was {
            let motion = self.history_motion(cx);
            let lanes = before.with(&id, target);
            self.perf.history.adjust_lanes(&lanes, motion);
        }
        self.perf.history.drag = Some(Drag::Reading {
            id,
            start,
            at,
            target,
            before: Some(before),
        });
        if target != was {
            self.load_history(window, cx);
        }
    }

    /// Esc while a reading is dragged: the lanes as they were. Whether one was.
    pub(super) fn history_cancel_reading(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(Drag::Reading {
            before: Some(before),
            ..
        }) = self.perf.history.drag.clone()
        else {
            return false;
        };
        self.perf.history.drag = None;
        let motion = self.history_motion(cx);
        self.perf
            .history
            .adjust_lanes(&before.with("", None), motion);
        self.load_history(window, cx);
        self.history_chooser_back(window, cx);
        cx.notify();
        true
    }

    /// Whether a reading is on its way over the chart.
    pub(super) fn history_reading_dragged(&self) -> bool {
        matches!(
            self.perf.history.drag,
            Some(Drag::Reading {
                before: Some(_),
                ..
            })
        )
    }

    /// Whether `lane` is where the reading dragged would be: the lane it is
    /// laid over, or its own.
    pub(super) fn history_dropping(&self, lane: &state::Lane) -> bool {
        match &self.perf.history.drag {
            Some(Drag::Reading {
                id,
                target: Some(target),
                ..
            }) => match target {
                Drop::Overlay(on) => *on == lane.id,
                Drop::Insert(_) => lane.reading == *id,
            },
            _ => false,
        }
    }

    /// The reading under the pointer, and what letting it go here does.
    pub(super) fn history_ghost(&self) -> Option<AnyElement> {
        let p = self.nav.palette;
        let Some(Drag::Reading {
            id,
            at,
            target,
            before: Some(before),
            ..
        }) = &self.perf.history.drag
        else {
            return None;
        };
        let reading = self.history_reading(id)?;
        let does = match target {
            Some(Drop::Overlay(on)) => {
                let (_, lane) = before.lanes.iter().find(|(lane, _)| lane == on)?;
                let name = self.history_long_name(&lane.reading);
                tr!("history.drop.overlayOn", name = name)
            }
            Some(Drop::Insert(_)) => {
                if before.lanes.iter().any(|(_, lane)| lane.reading == *id) {
                    label("history.drop.move")
                } else {
                    label("history.drop.lane")
                }
            }
            None => label("history.drop.hint"),
        };
        Some(
            deferred(
                anchored()
                    .position(point(at.x + px(14.), at.y + px(12.)))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .px(px(8.))
                            .h(px(26.))
                            .rounded(px(5.))
                            .border_1()
                            .border_color(p.stroke_strong)
                            .bg(widgets::solid(p.flyout))
                            .text_size(theme::font(12.))
                            .whitespace_nowrap()
                            .child(div().size(px(8.)).rounded(px(2.)).bg(reading.color))
                            .child(reading.long.clone())
                            .child(
                                div()
                                    .text_color(if target.is_some() { p.accent } else { p.muted })
                                    .child(does),
                            ),
                    ),
            )
            .with_priority(2)
            .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{Before, Drop, Lane};
    use gpui_kit::{Bounds, point, px, size};

    /// Two lanes 100 px tall, each with a title of 26 px.
    fn before() -> Before {
        let place = |id: u64, top: f32| {
            let lane = Bounds::new(point(px(0.), px(top)), size(px(600.), px(100.)));
            let plot = Bounds::new(point(px(48.), px(top + 26.)), size(px(504.), px(74.)));
            (id, lane, plot)
        };
        Before {
            area: Bounds::new(point(px(0.), px(0.)), size(px(600.), px(208.))),
            places: vec![place(3, 0.), place(5, 108.)],
            lanes: vec![
                (3, Lane::new("cpu", Some("cpuTemp"), 1.4)),
                (5, Lane::new("cpuClock", None, 1.)),
            ],
        }
    }

    #[test]
    fn a_reading_goes_over_a_plot_or_between_lanes() {
        let before = before();
        let target = |x: f32, y: f32, id: &str| before.target(point(px(x), px(y)), id);
        assert_eq!(target(300., 60., "gpu"), Some(Drop::Overlay(3)));
        assert_eq!(target(300., 150., "gpu"), Some(Drop::Overlay(5)));
        // At a title, over the lane; at the end, under the last.
        assert_eq!(target(300., 10., "gpu"), Some(Drop::Insert(0)));
        assert_eq!(target(300., 112., "gpu"), Some(Drop::Insert(1)));
        assert_eq!(target(300., 225., "gpu"), Some(Drop::Insert(2)));
        // Over its own plot, and off the chart.
        assert_eq!(target(300., 60., "cpu"), None);
        assert_eq!(target(300., 400., "gpu"), None);
    }

    #[test]
    fn the_lanes_show_what_letting_go_leaves() {
        let before = before();
        let shown = |id: &str, target| {
            let lanes = before.with(id, target).into_iter();
            lanes
                .map(|lane| (lane.reading, lane.overlay))
                .collect::<Vec<_>>()
        };
        let lane =
            |reading: &str, overlay: Option<&str>| (reading.to_owned(), overlay.map(str::to_owned));
        let (cpu, clock) = (lane("cpu", Some("cpuTemp")), lane("cpuClock", None));
        assert_eq!(shown("gpu", None), [cpu.clone(), clock.clone()]);
        assert_eq!(
            shown("gpu", Some(Drop::Overlay(5))),
            [cpu.clone(), lane("cpuClock", Some("gpu"))]
        );
        assert_eq!(
            shown("gpu", Some(Drop::Insert(1))),
            [cpu.clone(), lane("gpu", None), clock.clone()]
        );
        // One with a lane already moves, with what is laid over it.
        assert_eq!(
            shown("cpu", Some(Drop::Insert(2))),
            [clock.clone(), cpu.clone()]
        );
        assert_eq!(shown("cpuClock", Some(Drop::Insert(0))), [clock, cpu]);
    }
}
