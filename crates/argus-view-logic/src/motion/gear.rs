//! The Settings gear markers and rotation keyframes from WinUI 2.7.2.
//! <https://github.com/microsoft/microsoft-ui-xaml/blob/1b5b1a0ccc05ce5c8b5931dc303666975b57f498/src/controls/dev/AnimatedIcon/AnimatedVisuals/AnimatedSettingsVisualSource.cpp#L480-L559>
//! <https://github.com/microsoft/microsoft-ui-xaml/blob/1b5b1a0ccc05ce5c8b5931dc303666975b57f498/src/controls/dev/AnimatedIcon/AnimatedVisuals/AnimatedSettingsVisualSource.cpp#L730-L749>

use super::bezier;
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

/// The visual state requested by the navigation item's pointer.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum GearState {
    #[default]
    Normal,
    PointerOver,
    Pressed,
}

/// One frame of the Settings gear.
pub struct GearSample {
    /// Clockwise rotation. A full turn and zero both draw the static icon.
    pub degrees: f32,
    /// Whether time alone will bring a new visible pose.
    pub needs_frame: bool,
}

// The marker pairs are on a 2 s timeline. Both press and release ranges
// start 1/20 of a 60 Hz frame into the corresponding rotation keyframes.
const MARKER_OFFSET: Duration = Duration::from_nanos(833_333);
const HOVER: Duration = Duration::from_millis(150);
const LEAN: Duration = Duration::from_millis(150);
const RELEASE: Duration = Duration::from_millis(650);
const PRESSED_ANGLE: f32 = -20.;
const FULL_TURN: f32 = 360.;
// AnimatedIcon's default QueueOne can hold four destinations after the one in play.
const QUEUE_LENGTH: usize = 4;

#[derive(Clone, Copy)]
enum Rotation {
    Static,
    Lean,
    Release,
}

struct Playback {
    start: Instant,
    duration: Duration,
    rotation: Rotation,
}

/// Plays the WinUI AnimatedIcon's QueueOne transitions for a navigation item.
#[derive(Default)]
pub struct Gear {
    current: GearState,
    requested: GearState,
    pending: VecDeque<GearState>,
    playing: Option<Playback>,
    queue: VecDeque<GearState>,
}

fn is_hover(state: GearState) -> bool {
    matches!(state, GearState::Normal | GearState::PointerOver)
}

impl Gear {
    /// Update the input state. Hover changes coalesce; presses and releases
    /// queue so both play even when they arrive before the next sample.
    pub fn set_state(&mut self, state: GearState) -> bool {
        if self.requested == state {
            return false;
        }
        let coalesce = is_hover(self.requested) && is_hover(state);
        self.requested = state;
        if coalesce {
            if let Some(last) = self.pending.back_mut()
                && is_hover(*last)
            {
                *last = state;
            } else {
                self.pending.push_back(state);
            }
        } else {
            self.pending.push_back(state);
        }
        true
    }

    /// Apply this frame's state change, even when the tab only shows text.
    pub fn layout(&mut self, now: Instant) {
        let mut start = now;
        while self
            .playing
            .as_ref()
            .is_none_or(|play| now >= play.start + play.duration)
        {
            if let Some(play) = self.playing.take() {
                start = play.start + play.duration;
            }
            let Some(next) = self.queue.pop_front() else {
                break;
            };
            self.play(next, start);
        }

        while let Some(next) = self.pending.pop_front() {
            if self.playing.is_some() {
                if self.queue.len() == QUEUE_LENGTH {
                    let front = self.queue.pop_front().expect("full gear queue");
                    self.play(front, now);
                }
                self.queue.push_back(next);
            } else {
                self.play(next, now);
            }
        }
    }

    /// Sample the current pose after applying any state change at this frame.
    pub fn sample(&mut self, now: Instant) -> GearSample {
        self.layout(now);
        let Some(play) = &self.playing else {
            return GearSample {
                degrees: if self.current == GearState::Pressed {
                    PRESSED_ANGLE
                } else {
                    0.
                },
                needs_frame: false,
            };
        };
        let elapsed = now.saturating_duration_since(play.start) + MARKER_OFFSET;
        let progress = (elapsed.as_secs_f32() / play.duration.as_secs_f32()).min(1.);
        let degrees = match play.rotation {
            Rotation::Static => 0.,
            Rotation::Lean => PRESSED_ANGLE * progress,
            Rotation::Release => {
                let eased = bezier(0., 0., 0., 1., progress);
                PRESSED_ANGLE + (FULL_TURN - PRESSED_ANGLE) * eased
            }
        };
        GearSample {
            degrees,
            // Invisible hover transitions still occupy the queue. Without a
            // press waiting, they can finish the next time input is sampled.
            needs_frame: !matches!(play.rotation, Rotation::Static)
                || self.queue.contains(&GearState::Pressed),
        }
    }

    fn play(&mut self, next: GearState, start: Instant) {
        use GearState::{Normal, PointerOver, Pressed};
        let (duration, rotation) = match (self.current, next) {
            (Normal, PointerOver) => (HOVER + MARKER_OFFSET, Rotation::Static),
            (PointerOver, Normal) => (HOVER, Rotation::Static),
            (Normal | PointerOver, Pressed) => (LEAN, Rotation::Lean),
            (Pressed, Normal | PointerOver) => (RELEASE, Rotation::Release),
            _ => return,
        };
        self.current = next;
        self.playing = Some(Playback {
            start,
            duration,
            rotation,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::{Gear, GearState};
    use std::time::{Duration, Instant};

    #[test]
    fn hover_reserves_the_marker_duration_without_requesting_frames() {
        for (first, rest, end) in [
            (GearState::Normal, GearState::PointerOver, 151),
            (GearState::PointerOver, GearState::Normal, 150),
        ] {
            let mut gear = Gear::default();
            let now = Instant::now();
            gear.set_state(first);
            gear.sample(now);

            let start = now + Duration::from_millis(200);
            gear.set_state(rest);
            let hovering = gear.sample(start);
            assert_eq!(hovering.degrees, 0.);
            assert!(!hovering.needs_frame);

            gear.set_state(GearState::Pressed);
            let waiting = gear.sample(start + Duration::from_millis(100));
            assert_eq!(waiting.degrees, 0.);
            assert!(waiting.needs_frame);
            let before_end = start + Duration::from_micros(end * 1_000 - 500);
            assert_eq!(gear.sample(before_end).degrees, 0.);
            let after_end = start + Duration::from_millis(end);
            assert!(gear.sample(after_end).degrees < -0.1);
        }
    }

    #[test]
    fn primary_press_leans_linearly_on_both_down_segments_and_holds() {
        for first in [GearState::Normal, GearState::PointerOver] {
            let mut gear = Gear::default();
            let now = Instant::now();
            gear.set_state(first);
            gear.sample(now);

            let start = now + Duration::from_millis(200);
            gear.set_state(GearState::Pressed);
            let first_frame = gear.sample(start);
            assert!((first_frame.degrees + 0.1111).abs() < 0.001);
            assert!(first_frame.needs_frame);
            let halfway = start + Duration::from_micros(74_167);
            assert!((gear.sample(halfway).degrees + 10.).abs() < 0.001);

            let held = gear.sample(start + Duration::from_millis(150));
            assert_eq!(held.degrees, -20.);
            assert!(!held.needs_frame);
        }
    }

    #[test]
    fn release_in_either_state_turns_forward_from_the_offset_until_rest() {
        for rest in [GearState::Normal, GearState::PointerOver] {
            let mut gear = Gear::default();
            let start = Instant::now();
            gear.set_state(GearState::Pressed);
            gear.sample(start);

            let release = start + Duration::from_millis(200);
            gear.set_state(rest);
            let first_frame = gear.sample(release);
            assert!((-7.6..-7.4).contains(&first_frame.degrees));
            assert!(first_frame.needs_frame);
            // The curve reaches half its rotation at 1/8 of the keyframe span.
            let halfway = release + Duration::from_micros(80_417);
            assert!((gear.sample(halfway).degrees - 170.).abs() < 0.002);
            let last = gear.sample(release + Duration::from_millis(640));
            assert!((359.9..360.).contains(&last.degrees));

            let settled = gear.sample(release + Duration::from_millis(650));
            assert_eq!(settled.degrees, 0.);
            assert!(!settled.needs_frame);
        }
    }

    #[test]
    fn an_early_release_waits_for_the_down_segment_to_finish() {
        let mut gear = Gear::default();
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        gear.set_state(GearState::Pressed);
        gear.sample(start);
        gear.set_state(GearState::Normal);
        assert!((gear.sample(at(50)).degrees + 6.7778).abs() < 0.001);
        assert!((-20. ..-19.9).contains(&gear.sample(at(149)).degrees));
        assert!((-7.6..-7.4).contains(&gear.sample(at(150)).degrees));
        assert_eq!(gear.sample(at(800)).degrees, 0.);
    }

    #[test]
    fn a_full_queue_cuts_to_the_oldest_target_and_keeps_the_newest() {
        let mut gear = Gear::default();
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        gear.set_state(GearState::Pressed);
        gear.sample(start);
        for (ms, state) in [
            (10, GearState::PointerOver),
            (20, GearState::Normal),
            (30, GearState::Pressed),
            (40, GearState::PointerOver),
        ] {
            gear.set_state(state);
            let down = -20. * (ms as f32 + 0.8333) / 150.;
            assert!((gear.sample(at(ms)).degrees - down).abs() < 0.001);
        }
        gear.set_state(GearState::Pressed);
        assert!((-7.6..-7.4).contains(&gear.sample(at(50)).degrees));
        let held = gear.sample(at(10_000));
        assert_eq!(held.degrees, -20.);
        assert!(!held.needs_frame);
    }

    #[test]
    fn hover_changes_within_one_layout_coalesce() {
        let mut gear = Gear::default();
        let start = Instant::now();
        gear.set_state(GearState::PointerOver);
        gear.set_state(GearState::Normal);
        let coalesced = gear.sample(start);
        assert_eq!(coalesced.degrees, 0.);
        assert!(!coalesced.needs_frame);
        let later = gear.sample(start + Duration::from_secs(1));
        assert_eq!(later.degrees, 0.);
        assert!(!later.needs_frame);
    }

    #[test]
    fn a_press_and_release_before_one_frame_both_play() {
        let mut gear = Gear::default();
        let start = Instant::now();
        gear.set_state(GearState::Pressed);
        gear.set_state(GearState::Normal);

        let pressed = gear.sample(start);
        assert!((pressed.degrees + 0.1111).abs() < 0.001);
        assert!(pressed.needs_frame);
        let released = gear.sample(start + Duration::from_millis(150));
        assert!((-7.6..-7.4).contains(&released.degrees));
        assert!(released.needs_frame);
        let settled = gear.sample(start + Duration::from_millis(800));
        assert_eq!(settled.degrees, 0.);
        assert!(!settled.needs_frame);
    }
}
