use crate::{Pixels, Point, Window, point, px};
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    rc::{Rc, Weak},
    time::{Duration, Instant},
};

/// Chromium's pixels per wheel line on Windows (`kScrollbarPixelsPerLine`):
/// 100 px per notch at the default three lines.
pub const PIXELS_PER_LINE: f32 = 100. / 3.;

/// How a glide eases toward its target. Both are Chromium's
/// (`cc::ScrollOffsetAnimationCurve`); a glide keeps the curve it started
/// with, and the next one takes the curve set then ([`set_curve`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WheelCurve {
    /// The impulse curve (`kImpulse`, behind Chromium's "Windows scrolling
    /// personality" up to version 120): most of a notch's travel in its first
    /// quarter, then a long tail, 1.5 ms per pixel between 200 and 500 ms, so
    /// that a quickly turned wheel coasts further.
    #[default]
    Impulse,
    /// The ease-in-out curve Chromium uses by default: 100 to 200 ms, shorter
    /// as the distance grows. Argus keeps it for reduced motion.
    EaseInOut,
}

impl WheelCurve {
    /// Seconds a segment of `distance` px takes (cc's `ImpulseSegmentDuration`
    /// and its `kInverseDelta` duration).
    pub fn duration(self, distance: f32) -> f32 {
        match self {
            Self::Impulse => {
                const MS_PER_PIXEL: f32 = 1.5;
                const MIN_MS: f32 = 200.;
                const MAX_MS: f32 = 500.;
                (MS_PER_PIXEL * distance.abs()).clamp(MIN_MS, MAX_MS) / 1000.
            }
            Self::EaseInOut => {
                const RAMP_START: f32 = 120.;
                const RAMP_END: f32 = 480.;
                const MIN_FRAMES: f32 = 6.;
                const MAX_FRAMES: f32 = 12.;
                let slope = (MIN_FRAMES - MAX_FRAMES) / (RAMP_END - RAMP_START);
                let frames = (MAX_FRAMES + (distance.abs() - RAMP_START) * slope)
                    .clamp(MIN_FRAMES, MAX_FRAMES);
                frames / 60.
            }
        }
    }

    /// The longest a segment of this curve takes.
    pub fn longest(self) -> Duration {
        match self {
            Self::Impulse => Duration::from_millis(500),
            Self::EaseInOut => Duration::from_millis(200),
        }
    }

    /// Progress at fraction `x` of a segment that starts at `slope` (its
    /// speed relative to the segment's average), and the progress's slope there.
    pub fn ease(self, slope: f32, x: f32) -> (f32, f32) {
        let (x1, y1, x2, y2) = self.control_points(slope);
        bezier(x1, y1, x2, y2, x)
    }

    /// The timing function's control points for an initial slope (cc's
    /// `ImpulseCurveWithInitialSlope` and `EaseInOutWithInitialSlope`).
    fn control_points(self, slope: f32) -> (f32, f32, f32, f32) {
        match self {
            Self::Impulse => {
                // cubic-bezier(0.25, 0.25 * slope, 0, 1), its first point
                // moved toward the start once it would rise past 1.
                let slope = slope.clamp(0., MAX_IMPULSE_SLOPE);
                let (x1, y1) = if 0.25 * slope < 1. {
                    (0.25, 0.25 * slope)
                } else {
                    (1. / slope, 1.)
                };
                (x1, y1, 0., 1.)
            }
            Self::EaseInOut => {
                let slope = slope.clamp(0., MAX_EASE_IN_OUT_SLOPE);
                (0.42, 0.42 * slope, 0.58, 1.)
            }
        }
    }
}

/// Highest initial slope that keeps `cubic-bezier(0.42, 0.42 * slope, 0.58, 1)`
/// monotonic (`0.42 * slope <= 1`), preventing overshoot and velocity reversal.
const MAX_EASE_IN_OUT_SLOPE: f32 = 1. / 0.42;
/// The impulse curve stays monotonic at any slope; this only keeps it finite
/// (cc clamps the ease-in-out slope to the same bound).
const MAX_IMPULSE_SLOPE: f32 = 1000.;

thread_local! {
    static CURVE: Cell<WheelCurve> = const { Cell::new(WheelCurve::Impulse) };
}

/// The curve of the glides that start from now on.
pub fn set_curve(curve: WheelCurve) {
    CURVE.set(curve);
}

/// The curve new glides take.
pub fn curve() -> WheelCurve {
    CURVE.get()
}

struct Glide {
    curve: WheelCurve,
    from: Point<Pixels>,
    to: Point<Pixels>,
    start: Instant,
    /// Seconds; `None` until the first frame, which clamps the target to
    /// the scrollable range and then times the segment.
    duration: Option<f32>,
    /// The timing function's initial slope, carrying a retargeted glide's velocity.
    slope: f32,
    /// The velocity (px/s along the larger axis) when the segment began.
    velocity: f32,
    /// The offset the glide last wrote; anything else means someone else scrolled.
    written: Point<Pixels>,
}

thread_local! {
    static GLIDES: RefCell<HashMap<usize, Glide>> = RefCell::new(HashMap::new());
}

/// The larger component of a delta, keeping its sign (cc's MaximumDimension).
fn major(delta: Point<Pixels>) -> f32 {
    let (x, y) = (f32::from(delta.x), f32::from(delta.y));
    if x.abs() > y.abs() { x } else { y }
}

/// cubic-bezier(x1, y1, x2, y2): progress at `x`, and its slope.
fn bezier(x1: f32, y1: f32, x2: f32, y2: f32, x: f32) -> (f32, f32) {
    let (cx, cy) = (3. * x1, 3. * y1);
    let (bx, by) = (3. * (x2 - x1) - cx, 3. * (y2 - y1) - cy);
    let (ax, ay) = (1. - cx - bx, 1. - cy - by);
    let curve_x = |t: f32| ((ax * t + bx) * t + cx) * t;
    let speed_x = |t: f32| (3. * ax * t + 2. * bx) * t + cx;
    let mut t = x;
    for _ in 0..8 {
        let error = curve_x(t) - x;
        let speed = speed_x(t);
        if error.abs() < 1e-6 || speed.abs() < 1e-6 {
            break;
        }
        t = (t - error / speed).clamp(0., 1.);
    }
    if (curve_x(t) - x).abs() > 1e-4 {
        let (mut low, mut high) = (0f32, 1f32);
        for _ in 0..32 {
            t = (low + high) / 2.;
            if curve_x(t) < x { low = t } else { high = t }
        }
    }
    let y = ((ay * t + by) * t + cy) * t;
    let dy = (3. * ay * t + 2. * by) * t + cy;
    let dx = speed_x(t);
    (y, if dx.abs() < 1e-6 { 0. } else { dy / dx })
}

impl Glide {
    fn progress(&self, now: Instant) -> f32 {
        match self.duration {
            Some(duration) if duration > 0. => {
                (now.saturating_duration_since(self.start).as_secs_f32() / duration).min(1.)
            }
            _ => 0.,
        }
    }

    fn value(&self, now: Instant) -> Point<Pixels> {
        let (y, _) = self.curve.ease(self.slope, self.progress(now));
        self.from + (self.to - self.from) * y
    }

    /// Velocity in px/s along the larger axis of the segment.
    fn velocity(&self, now: Instant) -> f32 {
        match self.duration {
            Some(duration) if duration > 0. => {
                let x = self.progress(now);
                if x >= 1. {
                    return 0.;
                }
                self.curve.ease(self.slope, x).1 * major(self.to - self.from) / duration
            }
            _ => self.velocity,
        }
    }
}

/// Where a running glide is heading, or `current` when none is.
pub fn target(key: usize, current: Point<Pixels>) -> Point<Pixels> {
    GLIDES.with_borrow(|glides| match glides.get(&key) {
        Some(glide) if glide.written == current => glide.to,
        _ => current,
    })
}

/// Base offset for a wheel step of `delta`: a running glide's target along axes
/// continuing in the same direction, or the last painted position on reversal.
pub fn step_from(key: usize, current: Point<Pixels>, delta: Point<Pixels>) -> Point<Pixels> {
    GLIDES.with_borrow(|glides| match glides.get(&key) {
        Some(glide) if glide.written == current => {
            let travel = glide.to - glide.from;
            let axis = |at: Pixels, to: Pixels, travel: Pixels, step: Pixels| {
                if f32::from(travel) * f32::from(step) < 0. {
                    at
                } else {
                    to
                }
            };
            point(
                axis(current.x, glide.to.x, travel.x, delta.x),
                axis(current.y, glide.to.y, travel.y, delta.y),
            )
        }
        _ => current,
    })
}

/// Glides from `current` to `to`, continuing a running glide's motion when it
/// heads the same way and starting fresh on a direction reversal.
pub fn glide_to(key: usize, current: Point<Pixels>, to: Point<Pixels>) {
    let now = Instant::now();
    GLIDES.with_borrow_mut(|glides| {
        let (from, velocity) = match glides.get(&key) {
            Some(glide) if glide.written == current => {
                // Keep inter-frame progress only along the path from the last
                // paint to the new target. The old curve may have run far past
                // the visible offset since the last frame.
                let pos = glide.value(now);
                let axis = |pos: Pixels, at: Pixels, to: Pixels| pos.clamp(at.min(to), at.max(to));
                let from = point(axis(pos.x, current.x, to.x), axis(pos.y, current.y, to.y));
                let velocity = glide.velocity(now);
                let distance = major(to - from);
                let velocity = if velocity * distance > 0. {
                    velocity
                } else {
                    0.
                };
                (from, velocity)
            }
            _ => (current, 0.),
        };
        glides.insert(
            key,
            Glide {
                curve: CURVE.get(),
                from,
                to,
                start: now,
                duration: None,
                slope: 0.,
                velocity,
                written: current,
            },
        );
    });
}

thread_local! {
    static CLAIMED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// A wheel event starts its dispatch: no scroller has taken it yet.
pub fn new_event() {
    CLAIMED.set(false);
}

/// A scroller moved for the event being dispatched; outer scrollers leave it.
pub fn claim() {
    CLAIMED.set(true);
}

/// Whether a scroller already moved for the event being dispatched.
pub fn claimed() -> bool {
    CLAIMED.get()
}

/// Ends a running glide where it is.
pub fn cancel(key: usize) {
    GLIDES.with_borrow_mut(|glides| glides.remove(&key));
}

/// Whether a glide is running.
pub fn running(key: usize) -> bool {
    GLIDES.with_borrow(|glides| glides.contains_key(&key))
}

/// Whether a glide is running and not past its end. The scroller's
/// prepaint takes the last step and ends the glide; one whose scroller
/// is no longer drawn stays in the list, and stops counting here once it
/// would have ended (the longest segment, until its first step times it).
pub(super) fn stepping(key: usize) -> bool {
    let now = Instant::now();
    GLIDES.with_borrow(|glides| {
        glides.get(&key).is_some_and(|glide| {
            let length = glide
                .duration
                .unwrap_or_else(|| glide.curve.longest().as_secs_f32());
            now.saturating_duration_since(glide.start).as_secs_f32() <= length + 0.1
        })
    })
}

thread_local! {
    /// The offsets whose glides ask for isolated frames (`ScrollHandle::isolate_glides`).
    static ISOLATED: RefCell<Vec<Weak<RefCell<Point<Pixels>>>>> = const { RefCell::new(Vec::new()) };
}

/// The glides of `offset` ask for isolated frames from now on.
pub(super) fn isolate(offset: &Rc<RefCell<Point<Pixels>>>) {
    ISOLATED.with_borrow_mut(|isolated| {
        isolated.retain(|known| known.strong_count() > 0);
        if !isolated
            .iter()
            .any(|known| std::ptr::eq(known.as_ptr(), Rc::as_ptr(offset)))
        {
            isolated.push(Rc::downgrade(offset));
        }
    });
}

/// Whether the glides of `offset` ask for isolated frames.
pub(super) fn isolated(offset: &Rc<RefCell<Point<Pixels>>>) -> bool {
    ISOLATED.with_borrow(|isolated| {
        isolated
            .iter()
            .any(|known| std::ptr::eq(known.as_ptr(), Rc::as_ptr(offset)))
    })
}

/// Moves the offset along a running glide, keeping the target inside the
/// scrollable range, and asks for the next frame until the glide ends:
/// an isolated one (`Window::request_isolated_animation_frame`) if the
/// scroller's handle asked for that.
pub(super) fn advance(
    key: usize,
    offset: &mut Point<Pixels>,
    max: Point<Pixels>,
    isolated: bool,
    window: &mut Window,
) {
    GLIDES.with_borrow_mut(|glides| {
        let Some(glide) = glides.get_mut(&key) else {
            return;
        };
        if *offset != glide.written {
            glides.remove(&key);
            return;
        }
        let clamp = |p: Point<Pixels>| point(p.x.clamp(-max.x, px(0.)), p.y.clamp(-max.y, px(0.)));
        let to = clamp(glide.to);
        if glide.duration.is_none() || to != glide.to {
            // Time the segment from where it began, toward the reachable target.
            if glide.duration.is_some() {
                let now = Instant::now();
                glide.velocity = glide.velocity(now);
                glide.from = clamp(glide.value(now));
                glide.start = now;
            } else {
                glide.from = clamp(glide.from);
            }
            glide.to = to;
            let distance = major(to - glide.from);
            if distance.abs() < 0.01 {
                *offset = to;
                glides.remove(&key);
                return;
            }
            let duration = glide.curve.duration(distance);
            glide.duration = Some(duration);
            // Each curve clamps the slope to what keeps it monotonic.
            glide.slope = if glide.velocity * distance > 0. {
                glide.velocity * duration / distance
            } else {
                0.
            };
        }
        let now = Instant::now();
        // On whole device pixels, each frame of a glide moves the content
        // by a whole number of them: the renderer can copy it instead of
        // drawing it again (`ScrollRegion`). An edge off the device grid
        // (a fractional scale factor, or the scroll max rounded to two
        // decimals) snaps past itself, so the snapped offset is clamped
        // again here: the prepaint's own clamp would otherwise move it off
        // what the glide wrote, the next step would take that for someone
        // else's scroll and end the glide, and a glide leaving that edge
        // would never get away from it.
        if glide.progress(now) >= 1. {
            // Land exactly at a targeted edge. Snapping inward leaves a
            // remainder that claims the next notch meant for the parent.
            let snapped = clamp(window.pixel_snap_point(to));
            *offset = point(
                if to.x == -max.x { to.x } else { snapped.x },
                if to.y == -max.y { to.y } else { snapped.y },
            );
            glides.remove(&key);
        } else {
            *offset = clamp(window.pixel_snap_point(clamp(glide.value(now))));
            glide.written = *offset;
        }
        // Once more after the last step: what reads the offset while
        // rendering, before this prepaint moves it (a pinned group
        // header), shows where the glide ended. On whole pixels, the
        // last step can be a pixel or two.
        if isolated {
            window.request_isolated_animation_frame();
        } else {
            window.request_animation_frame();
        }
    });
}

// The curves are tested from Argus (`src-gpui/tests/wheel_glide.rs`): GPUI's own
// tests need its development dependencies, which this workspace leaves out.
