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

/// How a glide moves toward its target. A glide keeps the curve it started
/// with, and the next one takes the curve set then ([`set_curve`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WheelCurve {
    /// The motion of Apple's interfaces, physical and without a set
    /// duration: the point the content heads for eases out exponentially
    /// toward the wheel's target, as UIKit decelerates, and the content
    /// follows that point on a critically damped spring (SwiftUI's `.smooth`,
    /// no bounce) of the same rate, [`SPRING_OMEGA`]. That is three
    /// identical first-order lags in a row: from rest a notch starts moving
    /// at once but without a jolt, is fastest a little after its start and
    /// eases out, and it never passes the target.
    ///
    /// The motion is linear: a notch during a glide adds its own motion to
    /// what is running (the segment toward the extended target starts at
    /// the glide's velocity and acceleration), so neither jumps, a quickly
    /// turned wheel scrolls at a nearly even speed, and the glide settles in
    /// about the same time after the last notch however fast the wheel turned.
    #[default]
    Spring,
    /// The ease-in-out curve Chromium uses by default
    /// (`cc::ScrollOffsetAnimationCurve`): 100 to 200 ms, shorter as the
    /// distance grows. Argus keeps it for reduced motion.
    EaseInOut,
}

/// How a segment starts moving, relative to its distance: its velocity over
/// the distance (per second) and its acceleration over it (per second²).
/// A retargeted glide carries the motion it has into the next segment.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Motion {
    /// Velocity over the distance, per second.
    pub rate: f32,
    /// Acceleration over the distance, per second².
    pub accel: f32,
}

/// The rate of each of the spring's three stages (per second; each lags by
/// 1/ω ≈ 18 ms). A notch of 100 px moves 6 px in its first 16 ms, is
/// fastest at 2/ω ≈ 36 ms (1,500 px/s), and is within half a pixel of its
/// end at 170 ms, inside the 200 ms WebKit gives an animated scroll. Faster
/// would make quick turning less even, slower would trail the wheel.
pub const SPRING_OMEGA: f32 = 55.;
/// A spring segment ends this close to its target (px): it only creeps from
/// there, and the last step is less than a device pixel at 200 %.
const SPRING_SETTLE: f32 = 0.5;
/// A spring segment ends by then however far it goes (seconds); one of
/// 100,000 px settles in 0.32 s.
const SPRING_LONGEST: f32 = 0.4;

impl WheelCurve {
    /// Seconds a segment of `distance` px takes that starts with `motion`:
    /// the spring's time to settle, or Chromium's `kInverseDelta` duration.
    pub fn duration(self, distance: f32, motion: Motion) -> f32 {
        match self {
            Self::Spring => {
                let distance = distance.abs();
                let close = |t: f32| spring(motion, t).0 * distance <= SPRING_SETTLE;
                if close(0.) {
                    return 0.;
                }
                if !close(SPRING_LONGEST) {
                    return SPRING_LONGEST;
                }
                // The remaining distance only falls until the target is
                // reached, and the segment ends before it would be passed.
                let (mut low, mut high) = (0f32, SPRING_LONGEST);
                for _ in 0..24 {
                    let mid = (low + high) / 2.;
                    if close(mid) { high = mid } else { low = mid }
                }
                high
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
            // `SPRING_LONGEST`, exactly.
            Self::Spring => Duration::from_millis(400),
            Self::EaseInOut => Duration::from_millis(200),
        }
    }

    /// Progress at `t` seconds into a segment of `duration` that starts with
    /// `motion`, and its motion there; the segment is at its end, at rest,
    /// from `duration` on.
    pub fn progress(self, motion: Motion, duration: f32, t: f32) -> (f32, Motion) {
        if t >= duration {
            return (1., Motion::default());
        }
        match self {
            Self::Spring => {
                let (left, motion) = spring(motion, t);
                ((1. - left).min(1.), motion)
            }
            Self::EaseInOut => {
                // cc's `EaseInOutWithInitialSlope`: the slope relative to
                // the segment's average speed, kept monotonic. A glide that
                // turns to this curve leaves its acceleration behind.
                let slope = (motion.rate * duration).clamp(0., MAX_EASE_IN_OUT_SLOPE);
                let (y, slope) = bezier(0.42, 0.42 * slope, 0.58, 1., t / duration);
                (
                    y,
                    Motion {
                        rate: slope / duration,
                        accel: 0.,
                    },
                )
            }
        }
    }
}

/// Highest initial slope that keeps `cubic-bezier(0.42, 0.42 * slope, 0.58, 1)`
/// monotonic (`0.42 * slope <= 1`), preventing overshoot and velocity reversal.
const MAX_EASE_IN_OUT_SLOPE: f32 = 1. / 0.42;

/// Three first-order lags in a row from 0 toward 1, starting with `motion`:
/// what is left of the way is `P(t) e^(-ωt)` with `P` quadratic and fixed by
/// the start (left 1, with the motion's rate and acceleration), so from rest
/// `P = 1 + ωt + (ωt)²/2`. What is left at `t` seconds, and the motion there.
fn spring(motion: Motion, t: f32) -> (f32, Motion) {
    let omega = SPRING_OMEGA;
    let a = 1.;
    let b = omega * a - motion.rate;
    let c = (omega * omega * a - 2. * omega * motion.rate - motion.accel) / 2.;
    let decay = (-omega * t).exp();
    let p = a + (b + c * t) * t;
    let dp = b + 2. * c * t;
    let left = p * decay;
    let left_rate = (dp - omega * p) * decay;
    let left_accel = (2. * c - 2. * omega * dp + omega * omega * p) * decay;
    (
        left,
        Motion {
            rate: -left_rate,
            accel: -left_accel,
        },
    )
}

thread_local! {
    static CURVE: Cell<WheelCurve> = const { Cell::new(WheelCurve::Spring) };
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
    /// How the segment starts moving, carrying a retargeted glide's motion.
    motion: Motion,
    /// The velocity (px/s) and acceleration (px/s²) along the larger axis
    /// when the segment began.
    velocity: (f32, f32),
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
    /// Progress along the segment and its motion; none until it is timed.
    fn at(&self, now: Instant) -> Option<(f32, Motion)> {
        let duration = self.duration?;
        let t = now.saturating_duration_since(self.start).as_secs_f32();
        Some(self.curve.progress(self.motion, duration, t))
    }

    fn ended(&self, now: Instant) -> bool {
        self.duration.is_some_and(|duration| {
            now.saturating_duration_since(self.start).as_secs_f32() >= duration
        })
    }

    fn value(&self, now: Instant) -> Point<Pixels> {
        let y = self.at(now).map_or(0., |(y, _)| y);
        self.from + (self.to - self.from) * y
    }

    /// Velocity (px/s) and acceleration (px/s²) along the larger axis of
    /// the segment.
    fn velocity(&self, now: Instant) -> (f32, f32) {
        match self.at(now) {
            Some((_, motion)) => {
                let distance = major(self.to - self.from);
                (motion.rate * distance, motion.accel * distance)
            }
            None => self.velocity,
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
                // A reversal starts from rest: the motion away from the new
                // target, and its acceleration with it, is dropped.
                let velocity = glide.velocity(now);
                let distance = major(to - from);
                let velocity = if velocity.0 * distance > 0. {
                    velocity
                } else {
                    (0., 0.)
                };
                (from, velocity)
            }
            _ => (current, (0., 0.)),
        };
        glides.insert(
            key,
            Glide {
                curve: CURVE.get(),
                from,
                to,
                start: now,
                duration: None,
                motion: Motion::default(),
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
            // The segment carries the glide's motion when it heads the same
            // way; each curve keeps itself from passing the target.
            let (velocity, acceleration) = glide.velocity;
            glide.motion = if velocity * distance > 0. {
                Motion {
                    rate: velocity / distance,
                    accel: acceleration / distance,
                }
            } else {
                Motion::default()
            };
            glide.duration = Some(glide.curve.duration(distance, glide.motion));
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
        if glide.ended(now) {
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
