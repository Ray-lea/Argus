//! The memory composition bar shares the chart tick, including balanced and pixel pacing.
use super::*;
use gpui_kit::gpui::{Background, fill, is_right_to_left_interface};

// Cumulative ends keep neighbouring segments together, including a zero-width one.
type Ends = [f32; 4];

#[derive(Clone, Copy)]
struct Transition {
    from: Ends,
    to: Ends,
    start: Instant,
}

impl Transition {
    fn at(&self, now: Instant, width: f32) -> Ends {
        let elapsed = now.saturating_duration_since(self.start);
        let to = pixels(self.to, width);
        if elapsed >= RESCALE || self.from == self.to {
            return to;
        }
        let from = pixels(self.from, width);
        let t = theme::ease_move(elapsed.as_secs_f32() / RESCALE.as_secs_f32());
        std::array::from_fn(|i| (from[i] + (to[i] - from[i]) * t).round())
    }

    fn set(&mut self, to: Ends, animate: bool, now: Instant, drawn: (f32, Ends)) {
        let (width, shown) = drawn;
        if !animate || width == 0. {
            self.from = to;
            self.to = to;
        } else if to != self.to {
            self.from = if now.saturating_duration_since(self.start) < RESCALE {
                shown.map(|end| end / width)
            } else {
                self.to
            };
            self.to = to;
            self.start = now;
        }
    }
}

// Snap the two narrow bands by width around the in-use boundary. Rounding
// their two ends independently makes them pulse as a constant amount moves.
fn pixels([plain, used, modified, standby]: Ends, width: f32) -> Ends {
    let in_use = (used * width).round();
    let filled = (standby * width).round();
    [
        in_use - ((used - plain) * width).round(),
        in_use,
        if modified == standby {
            filled
        } else {
            (in_use + ((modified - used) * width).round()).min(filled)
        },
        filled,
    ]
}

pub(super) struct Bar {
    coverage: (bool, bool, bool),
    transition: Transition,
    fills: [Background; 4],
    // Physical width and boundaries of the last paint.
    drawn: Rc<Cell<(f32, Ends)>>,
}

impl Bar {
    /// Leave the curves on their fast path until at least one pixel changes.
    pub(super) fn advance(&self, id: EntityId, window: &Window) -> bool {
        let (width, last) = self.drawn.get();
        let next = self.transition.at(Instant::now(), width);
        if next != last {
            window.request_isolated_view_redraw(id);
        }
        next != pixels(self.transition.to, width)
    }
}

impl Render for Bar {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let transition = self.transition;
        let fills = self.fills;
        let drawn = self.drawn.clone();
        canvas(
            |_, _, _| (),
            move |bounds, _, window, _| {
                if bounds.intersect(&window.content_mask().bounds).is_empty() {
                    drawn.set(Default::default());
                    return;
                }
                let scale = window.scale_factor();
                let width = (f32::from(bounds.size.width) * scale).round();
                let ends = transition.at(Instant::now(), width);
                drawn.set((width, ends));
                let mut start = 0.;
                for (end, color) in ends.into_iter().zip(fills) {
                    if end > start {
                        let left = if is_right_to_left_interface() {
                            width - end
                        } else {
                            start
                        };
                        let rect = Bounds::new(
                            bounds.origin + point(px(left / scale), px(0.)),
                            size(px((end - start) / scale), bounds.size.height),
                        );
                        window.paint_quad(fill(rect, color));
                    }
                    start = end;
                }
            },
        )
        .size_full()
    }
}

impl Desktop {
    pub(in crate::frontend) fn composition_bar(
        &self,
        coverage: (bool, bool, bool),
        ends: Ends,
        fills: [Background; 4],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let now = Instant::now();
        let bar = window.use_keyed_state("memory-composition", cx, |_, _| Bar {
            coverage,
            transition: Transition {
                from: ends,
                to: ends,
                start: now,
            },
            fills,
            drawn: Default::default(),
        });
        let moving = self.charts.clock.borrow().moving();
        let active = bar.update(cx, |bar, _| {
            let drawn = bar.drawn.get();
            bar.transition
                .set(ends, moving && coverage == bar.coverage, now, drawn);
            bar.coverage = coverage;
            bar.fills = fills;
            bar.transition.at(now, drawn.0) != pixels(ends, drawn.0)
        });
        if let Some(layer) = &self.charts.layer {
            layer.update(cx, |layer, _| {
                layer.composition = active.then(|| bar.downgrade());
            });
        }
        bar.cached(StyleRefinement::default().size_full())
            .following()
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{RESCALE, Transition, pixels};
    use std::time::{Duration, Instant};

    #[test]
    fn boundaries_move_together_and_finish_at_any_frame_rate() {
        let start = Instant::now();
        let from = [0.25, 0.25, 0.5, 1.];
        let to = [0.5, 0.75, 0.75, 0.75];
        let motion = Transition { from, to, start };
        for hz in [15, 60, 165] {
            let mut last = pixels(from, 979.);
            for frame in 1..=hz {
                let now = start + Duration::from_secs_f64(frame as f64 / hz as f64);
                let ends = motion.at(now, 979.);
                assert!(ends.is_sorted());
                assert!(ends[0] >= last[0] && ends[3] <= last[3]);
                if now >= start + RESCALE {
                    assert_eq!(ends, pixels(to, 979.));
                }
                last = ends;
            }
        }
    }

    #[test]
    fn narrow_bands_keep_their_width_as_usage_moves() {
        let start = Instant::now();
        let motion = Transition {
            from: [0.201, 0.203, 0.207, 0.91],
            to: [0.751, 0.753, 0.757, 0.97],
            start,
        };
        for ms in 0..=RESCALE.as_millis() as u64 {
            let [plain, used, modified, _] = motion.at(start + Duration::from_millis(ms), 979.);
            assert_eq!((used - plain, modified - used), (2., 4.));
        }
        assert_eq!(pixels([0., 0.24, 0.48, 0.48], 10.), [0., 2., 5., 5.]);
    }

    #[test]
    fn repeat_keeps_the_deadline_and_reversal_starts_on_screen() {
        let start = Instant::now();
        let from = [0.2; 4];
        let to = [0.8; 4];
        let mut motion = Transition { from, to, start };
        let mid = start + RESCALE / 2;
        let shown = motion.at(mid, 100.);
        assert!([20.; 4] < shown && shown < [80.; 4]);
        let drawn = (100., shown);
        motion.set(to, true, mid, drawn);
        assert_eq!(motion.at(start + RESCALE, 100.), [80.; 4]);
        motion.set(from, true, mid, drawn);
        assert_eq!(motion.at(mid, 100.), shown);
        assert_eq!(motion.at(mid + RESCALE, 100.), [20.; 4]);
        motion.set(from, false, mid, drawn);
        assert_eq!(motion.at(mid, 100.), [20.; 4]);
        motion.set(to, false, mid, drawn);
        assert_eq!(motion.at(mid, 100.), [80.; 4]);
    }
}
