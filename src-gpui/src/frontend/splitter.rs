//! A double-click returns a divider to its default. Direct manipulation
//! always takes over at the last size laid out, including mid-transition.
use super::{App, Window, theme};
use std::time::{Duration, Instant};

const RESET_TIME: Duration = Duration::from_millis(167);

#[derive(Clone, Copy)]
struct Reset {
    from: f32,
    to: f32,
    start: Instant,
}

#[derive(Clone, Copy)]
pub(super) struct PanelSize {
    pub value: f32,
    reset: Option<Reset>,
}

impl PanelSize {
    pub fn new(value: f32) -> Self {
        Self { value, reset: None }
    }

    pub fn resetting(from: f32, to: f32, cx: &App) -> Self {
        if from == to || cx.reduce_motion() {
            return Self::new(to);
        }
        Self {
            value: from,
            reset: Some(Reset {
                from,
                to,
                start: Instant::now(),
            }),
        }
    }

    pub fn interrupt(&mut self) {
        self.reset = None;
    }

    /// Sample once in the owning page, before laying out either side.
    pub fn advance(&mut self, window: &Window, cx: &App) {
        if self.reset.is_some() && self.tick(Instant::now(), cx.reduce_motion()) {
            window.request_animation_frame();
        }
    }

    fn tick(&mut self, now: Instant, reduced: bool) -> bool {
        let Some(reset) = self.reset else {
            return false;
        };
        let elapsed = now.saturating_duration_since(reset.start);
        if elapsed >= RESET_TIME || reduced {
            *self = Self::new(reset.to);
            return false;
        }
        let progress = theme::ease_move(elapsed.as_secs_f32() / RESET_TIME.as_secs_f32());
        self.value = reset.from + (reset.to - reset.from) * progress;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::{Instant, PanelSize, RESET_TIME, Reset};

    #[test]
    fn resets_progress_in_both_directions_and_stop_at_the_exact_target() {
        for (from, to) in [(500., 348.), (200., 248.), (0.8, 0.6)] {
            let start = Instant::now();
            let mut size = PanelSize {
                value: from,
                reset: Some(Reset { from, to, start }),
            };
            for frame in 1..=10 {
                let previous = size.value;
                let running = size.tick(start + RESET_TIME * frame / 10, false);
                assert_eq!(running, frame < 10);
                assert!((size.value - previous) * (to - from) > 0.);
                assert!(size.value >= from.min(to) && size.value <= from.max(to));
            }
            assert_eq!(size.value, to);
            assert!(!size.tick(start + RESET_TIME, false));
        }
    }

    #[test]
    fn interruption_keeps_the_last_frame_and_reduced_motion_finishes() {
        let start = Instant::now();
        let mut size = PanelSize {
            value: 440.,
            reset: Some(Reset {
                from: 440.,
                to: 248.,
                start,
            }),
        };
        assert!(size.tick(start + RESET_TIME / 2, false));
        let mut reduced = size;
        let shown = size.value;
        size.interrupt();
        assert!(!size.tick(start + RESET_TIME, false));
        assert_eq!(size.value, shown);
        assert!(!reduced.tick(start + RESET_TIME / 2, true));
        assert_eq!(reduced.value, 248.);
    }
}
