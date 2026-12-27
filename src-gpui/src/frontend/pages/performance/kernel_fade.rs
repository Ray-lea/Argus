//! A single live opacity for every logical processor. The chart layer ticks
//! it while the performance page and the two curve rasters stay unchanged.
use super::super::super::{shift::LiveMotions, theme};
use gpui_kit::App;
use std::{cell::Cell, rc::Rc};

const MOTION: &str = "cpu-core-kernel";

/// Draw both series until a fade out finishes. At rest the ordinary raster
/// holds all visible series together.
pub(super) struct Layer {
    pub(super) visible: bool,
    pub(super) opacity: Option<Rc<Cell<f32>>>,
}

pub(super) struct Fade {
    target: bool,
    level: Rc<Cell<f32>>,
}

impl Fade {
    pub(super) fn new(shown: bool, motions: &LiveMotions) -> Self {
        // A page that left mid-fade may still have a tick queued.
        motions.stop(MOTION);
        Self {
            target: shown,
            level: Rc::new(Cell::new(f32::from(shown))),
        }
    }

    pub(super) fn update(
        &mut self,
        shown: bool,
        animate: bool,
        motions: &LiveMotions,
        done: impl FnOnce(&mut App) + 'static,
    ) -> Layer {
        let changed = self.target != shown;
        self.target = shown;
        let to = f32::from(shown);
        let from = self.level.get();
        if !animate || (changed && from == to) {
            motions.stop(MOTION);
            self.level.set(to);
        } else if changed {
            // Reversing partway keeps the current opacity and speed.
            let duration = theme::motion_duration().mul_f32((to - from).abs());
            let level = self.level.clone();
            motions.start(
                MOTION,
                duration,
                move |elapsed| {
                    if elapsed >= duration {
                        level.set(to);
                    } else {
                        level.set(
                            from + (to - from) * elapsed.as_secs_f32() / duration.as_secs_f32(),
                        );
                    }
                },
                done,
            );
        }
        let fading = motions.elapsed(MOTION).is_some();
        Layer {
            visible: shown || fading,
            opacity: fading.then(|| self.level.clone()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Fade, LiveMotions};
    use std::time::{Duration, Instant};

    #[test]
    fn core_layer_fades_each_frame_without_restarting_on_samples() {
        let motions = LiveMotions::default();
        let mut fade = Fade::new(true, &motions);
        let initial = fade.update(true, true, &motions, |_| {});
        assert!(initial.visible && initial.opacity.is_none());
        let start = Instant::now();
        let layer = fade.update(false, true, &motions, |_| {});
        assert!(layer.visible);
        let level = layer.opacity.unwrap();
        let mut last = level.get();
        for frame in 0..=15 {
            motions.step(start + Duration::from_millis(frame * 10));
            let sample = fade.update(false, true, &motions, |_| {});
            assert!(sample.visible);
            assert_eq!(level.get(), sample.opacity.unwrap().get());
            if frame > 0 {
                assert!(level.get() < last && level.get() > 0.);
            }
            last = level.get();
        }
        for frame in 16..=20 {
            motions.step(start + Duration::from_millis(frame * 10));
        }
        let hidden = fade.update(false, true, &motions, |_| {});
        assert!(!hidden.visible && hidden.opacity.is_none());
        assert_eq!(level.get(), 0.);
    }

    #[test]
    fn reversing_a_core_fade_continues_from_its_current_level_and_can_snap() {
        let motions = LiveMotions::default();
        let mut fade = Fade::new(false, &motions);
        let start = Instant::now();
        let rising = fade.update(true, true, &motions, |_| {}).opacity.unwrap();
        motions.step(start);
        motions.step(start + Duration::from_millis(15));
        let midway = rising.get();
        assert!(midway > 0. && midway < 1.);
        let falling = fade.update(false, true, &motions, |_| {}).opacity.unwrap();
        assert_eq!(falling.get(), midway);
        motions.step(start + Duration::from_millis(20));
        motions.step(start + Duration::from_millis(25));
        assert!(falling.get() < midway && falling.get() > 0.);
        let hidden = fade.update(false, false, &motions, |_| {});
        assert!(!hidden.visible && hidden.opacity.is_none() && !motions.active());
        assert_eq!(falling.get(), 0.);
        let shown = fade.update(true, false, &motions, |_| {});
        assert!(shown.visible && shown.opacity.is_none() && !motions.active());
    }
}
