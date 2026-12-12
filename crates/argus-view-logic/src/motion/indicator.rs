//! The paired selection indicators used by WinUI's NavigationView.
//!
//! Geometry and timing follow `NavigationView::PlayIndicatorAnimations` in WinUI 2.7.2.
use super::bezier;
use std::time::{Duration, Instant};

const DURATION: Duration = Duration::from_millis(600);
const PIVOT_AT: Duration = Duration::from_millis(200);
const STRETCH_AT: f32 = 0.333;

/// The axis along which the capsule travels and stretches.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    Horizontal,
    Vertical,
}

/// Whether a changed selection plays the transition or immediately settles.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Motion {
    Animate,
    Snap,
}

/// A capsule's local rectangle within its rail.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl Rect {
    fn axes(self, axis: Axis) -> (f32, f32, f32) {
        match axis {
            Axis::Horizontal => (self.x, self.y, self.width),
            Axis::Vertical => (self.y, self.x, self.height),
        }
    }

    fn place(self, axis: Axis, origin: f32, length: f32) -> Self {
        match axis {
            Axis::Horizontal => Self {
                x: origin,
                width: length,
                ..self
            },
            Axis::Vertical => Self {
                y: origin,
                height: length,
                ..self
            },
        }
    }
}

/// A capsule's unscaled shape, adjusted bounds and opacity.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Capsule {
    pub rest: Rect,
    pub bounds: Rect,
    pub opacity: f32,
}

/// The outgoing capsule is painted before the incoming capsule.
pub struct Frame {
    pub outgoing: Option<Capsule>,
    pub incoming: Capsule,
}

/// A navigation rail's selected item and its animation, in rail coordinates.
pub struct Selection<K> {
    target: Option<(K, Rect, Axis)>,
    transition: Option<Transition>,
}

impl<K> Default for Selection<K> {
    fn default() -> Self {
        Self {
            target: None,
            transition: None,
        }
    }
}

impl<K: Copy + Eq> Selection<K> {
    /// Discards the selection and transition when the rail's layout changes.
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// Updates the selection and samples the animation at the supplied time.
    pub fn sample(
        &mut self,
        target: Option<(K, Rect)>,
        axis: Axis,
        now: Instant,
        motion: Motion,
    ) -> Option<Frame> {
        let Some((key, rect)) = target else {
            self.reset();
            return None;
        };
        let next = (key, rect, axis);
        if motion == Motion::Snap {
            self.transition = None;
        } else if self.target != Some(next) {
            // WinUI finishes an interrupted batch, so its destination is
            // the next outgoing capsule even while the old animation is visible.
            self.transition = self
                .target
                .filter(|(old_key, old_rect, old_axis)| {
                    *old_key != key && *old_axis == axis && *old_rect != rect
                })
                .map(|(_, from, _)| Transition { from, start: now });
        }
        self.target = Some(next);
        if let Some(transition) = self.transition {
            let elapsed = now.saturating_duration_since(transition.start);
            if elapsed < DURATION {
                return Some(transition.frame(rect, axis, elapsed));
            }
            self.transition = None;
        }
        Some(Frame {
            outgoing: None,
            incoming: Capsule {
                rest: rect,
                bounds: rect,
                opacity: 1.,
            },
        })
    }
}

#[derive(Clone, Copy)]
struct Transition {
    from: Rect,
    start: Instant,
}

impl Transition {
    fn frame(self, to: Rect, axis: Axis, elapsed: Duration) -> Frame {
        let (start, start_depth, start_length) = self.from.axes(axis);
        let (end, end_depth, end_length) = to.axes(axis);
        let progress = elapsed.as_secs_f32() / DURATION.as_secs_f32();
        let (outgoing, incoming, opacity) = if start_depth == end_depth {
            let expanded = progress >= STRETCH_AT;
            let pivot_moved = elapsed >= PIVOT_AT;
            let forward = start < end;
            let easing = if expanded {
                bezier(
                    0.1,
                    0.9,
                    0.2,
                    1.,
                    (progress - STRETCH_AT) / (1. - STRETCH_AT),
                )
            } else {
                bezier(0.9, 0.1, 1., 0.2, progress / STRETCH_AT)
            };
            let place = move |rest: Rect| {
                let (_, _, dimension) = rest.axes(axis);
                let (begin, finish) = match axis {
                    Axis::Horizontal => (start_length, end_length),
                    Axis::Vertical => (dimension, dimension),
                };
                let peak = (end - start).abs() + if forward { finish } else { begin };
                let length = if expanded {
                    peak + (finish - peak) * easing
                } else {
                    begin + (peak - begin) * easing
                };
                let offset = match (expanded, forward) {
                    (false, true) => start,
                    (false, false) => start + begin - dimension,
                    (true, true) => end + finish - dimension,
                    (true, false) => end,
                };
                // Offset steps at 33.3%, and CenterPoint switches at 200 ms.
                let pivot = if pivot_moved == forward {
                    dimension - length
                } else {
                    0.
                };
                rest.place(axis, offset + pivot, length)
            };
            (
                place(self.from),
                place(to),
                if expanded { 1. - easing } else { 1. },
            )
        } else {
            // WinUI uses the OS compositor's implicit easing for this branch.
            // Paused Scale.X captures of a 1536 px visual match this cubic.
            let easing = bezier(0.41, 0.52, 0., 0.94, progress);
            let from_top = self.from.y < to.y;
            let outgoing_length = start_length * (1. - easing);
            let incoming_length = end_length * easing;
            // The horizontal fallback sets CenterPoint.Y while animating
            // Scale.X, so its fresh visual scales from the local X origin.
            let outgoing_origin = if axis == Axis::Vertical && from_top {
                start + start_length - outgoing_length
            } else {
                start
            };
            let incoming_origin = if axis == Axis::Vertical && !from_top {
                end + end_length - incoming_length
            } else {
                end
            };
            (
                self.from.place(axis, outgoing_origin, outgoing_length),
                to.place(axis, incoming_origin, incoming_length),
                1.,
            )
        };
        Frame {
            outgoing: Some(Capsule {
                rest: self.from,
                bounds: outgoing,
                opacity,
            }),
            incoming: Capsule {
                rest: to,
                bounds: incoming,
                opacity: 1.,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Axis, Motion, Rect, Selection};
    use std::time::{Duration, Instant};

    const LEFT: Rect = Rect {
        x: 10.,
        y: 4.,
        width: 20.,
        height: 3.,
    };
    const RIGHT: Rect = Rect {
        x: 70.,
        y: 4.,
        width: 35.,
        height: 3.,
    };

    fn near(actual: f32, expected: f32) {
        assert!((actual - expected).abs() < 0.02, "{actual} != {expected}");
    }

    #[test]
    fn unequal_top_capsules_match_on_both_sides_of_the_pivot() {
        let now = Instant::now();
        let mut selection = Selection::default();
        selection.sample(Some((1, LEFT)), Axis::Horizontal, now, Motion::Animate);
        selection.sample(Some((2, RIGHT)), Axis::Horizontal, now, Motion::Animate);

        // The WinUI expansion curve at 100 ms and contraction curve at 300 ms.
        for (ms, x, width, opacity) in [(100, 10., 25.78, 1.), (300, 60.99, 44.01, 0.15)] {
            let frame = selection
                .sample(
                    Some((2, RIGHT)),
                    Axis::Horizontal,
                    now + Duration::from_millis(ms),
                    Motion::Animate,
                )
                .unwrap();
            let outgoing = frame.outgoing.unwrap();
            for layer in [outgoing, frame.incoming] {
                near(layer.bounds.x, x);
                near(layer.bounds.width, width);
                assert_eq!((layer.bounds.y, layer.bounds.height), (4., 3.));
            }
            near(outgoing.opacity, opacity);
            assert_eq!(frame.incoming.opacity, 1.);
        }
    }

    #[test]
    fn the_offset_and_pivot_have_separate_step_times() {
        let now = Instant::now();
        let mut selection = Selection::default();
        selection.sample(Some((1, LEFT)), Axis::Horizontal, now, Motion::Animate);
        selection.sample(Some((2, RIGHT)), Axis::Horizontal, now, Motion::Animate);
        for (us, outgoing_x, incoming_x, width) in [
            (199_790, 10., 10., 92.73),
            (199_900, 85., 70., 94.87),
            (200_000, 10.27, 10.27, 94.73),
        ] {
            let frame = selection
                .sample(
                    Some((2, RIGHT)),
                    Axis::Horizontal,
                    now + Duration::from_micros(us),
                    Motion::Animate,
                )
                .unwrap();
            let outgoing = frame.outgoing.unwrap();
            near(outgoing.bounds.x, outgoing_x);
            near(outgoing.bounds.width, width);
            near(frame.incoming.bounds.x, incoming_x);
            near(frame.incoming.bounds.width, width);
        }
    }

    #[test]
    fn the_vertical_capsule_keeps_the_bottom_edge_while_stretching_up() {
        const TOP: Rect = Rect {
            x: 2.,
            y: 14.,
            width: 3.,
            height: 18.,
        };
        const BOTTOM: Rect = Rect { y: 90., ..TOP };
        let now = Instant::now();
        let mut selection = Selection::default();
        selection.sample(Some((2, BOTTOM)), Axis::Vertical, now, Motion::Animate);
        selection.sample(Some((1, TOP)), Axis::Vertical, now, Motion::Animate);
        let frame = selection
            .sample(
                Some((1, TOP)),
                Axis::Vertical,
                now + Duration::from_millis(100),
                Motion::Animate,
            )
            .unwrap();
        for layer in [frame.outgoing.unwrap(), frame.incoming] {
            near(layer.bounds.y, 84.15);
            near(layer.bounds.height, 23.85);
            assert_eq!((layer.bounds.x, layer.bounds.width), (2., 3.));
        }
    }

    #[test]
    fn a_new_target_finishes_the_old_transition_before_rebasing() {
        let now = Instant::now();
        let mut selection = Selection::default();
        selection.sample(Some((1, LEFT)), Axis::Horizontal, now, Motion::Animate);
        selection.sample(Some((2, RIGHT)), Axis::Horizontal, now, Motion::Animate);
        let third = Rect {
            x: 120.,
            width: 26.,
            ..RIGHT
        };
        let frame = selection
            .sample(
                Some((3, third)),
                Axis::Horizontal,
                now + Duration::from_millis(250),
                Motion::Animate,
            )
            .unwrap();
        assert_eq!(frame.outgoing.unwrap().bounds, RIGHT);
        assert_eq!(frame.incoming.bounds, RIGHT);
        assert_eq!(frame.incoming.rest, third);
    }

    #[test]
    fn the_same_target_keeps_its_original_end_time() {
        let now = Instant::now();
        let mut selection = Selection::default();
        selection.sample(Some((1, LEFT)), Axis::Horizontal, now, Motion::Animate);
        selection.sample(Some((2, RIGHT)), Axis::Horizontal, now, Motion::Animate);
        for ms in [200, 400, 599, 600] {
            let frame = selection
                .sample(
                    Some((2, RIGHT)),
                    Axis::Horizontal,
                    now + Duration::from_millis(ms),
                    Motion::Animate,
                )
                .unwrap();
            assert_eq!(frame.outgoing.is_some(), ms < 600);
            if ms == 600 {
                assert_eq!(frame.incoming.bounds, RIGHT);
            }
        }
    }

    #[test]
    fn different_top_rows_independently_scale_at_their_own_locations() {
        let next_row = Rect { y: 50., ..RIGHT };
        let now = Instant::now();
        let mut selection = Selection::default();
        selection.sample(Some((1, LEFT)), Axis::Horizontal, now, Motion::Animate);
        selection.sample(Some((2, next_row)), Axis::Horizontal, now, Motion::Animate);
        let frame = selection
            .sample(
                Some((2, next_row)),
                Axis::Horizontal,
                now + Duration::from_millis(300),
                Motion::Animate,
            )
            .unwrap();
        let outgoing = frame.outgoing.unwrap();
        assert_eq!((outgoing.bounds.x, outgoing.bounds.y), (10., 4.));
        assert_eq!(
            (frame.incoming.bounds.x, frame.incoming.bounds.y),
            (70., 50.)
        );
        assert_eq!(outgoing.opacity, 1.);
        assert_eq!(frame.incoming.opacity, 1.);
        assert!((0. ..20.).contains(&outgoing.bounds.width));
        assert!((0. ..35.).contains(&frame.incoming.bounds.width));
        near(
            outgoing.bounds.width / 20. + frame.incoming.bounds.width / 35.,
            1.,
        );
    }

    #[test]
    fn different_top_rows_use_the_compositors_default_easing() {
        const WIDTH: f32 = 1536.;
        let start = Rect {
            width: WIDTH,
            ..LEFT
        };
        let end = Rect { y: 50., ..start };
        let now = Instant::now();
        let mut selection = Selection::default();
        selection.sample(Some((1, start)), Axis::Horizontal, now, Motion::Animate);
        selection.sample(Some((2, end)), Axis::Horizontal, now, Motion::Animate);
        // Pixel widths captured from a frozen Windows.UI.Composition Scale.X animation.
        for (ms, measured) in [(150, 907.), (300, 1385.), (450, 1495.)] {
            let frame = selection
                .sample(
                    Some((2, end)),
                    Axis::Horizontal,
                    now + Duration::from_millis(ms),
                    Motion::Animate,
                )
                .unwrap();
            let incoming = frame.incoming.bounds.width;
            let outgoing = frame.outgoing.unwrap().bounds.width;
            assert!(
                (incoming - measured).abs() <= 0.5,
                "{incoming} != {measured}"
            );
            assert!((outgoing - (WIDTH - measured)).abs() <= 0.5);
        }
    }

    #[test]
    fn reduced_motion_immediately_finishes_the_current_selection() {
        let now = Instant::now();
        let mut selection = Selection::default();
        selection.sample(Some((1, LEFT)), Axis::Horizontal, now, Motion::Animate);
        selection.sample(Some((2, RIGHT)), Axis::Horizontal, now, Motion::Animate);
        let frame = selection
            .sample(
                Some((2, RIGHT)),
                Axis::Horizontal,
                now + Duration::from_millis(100),
                Motion::Snap,
            )
            .unwrap();
        assert_eq!(frame.outgoing, None);
        assert_eq!(frame.incoming.bounds, RIGHT);
    }
}
