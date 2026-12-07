//! Shared 167 ms backdrop dim (`Scrim`) behind all dialogs.
use super::super::*;
use gpui_kit::gpui::OverlayFade;

const SCRIM_FADE: Duration = Duration::from_millis(167);

/// Fade clocks for the dim shared by all dialogs. Reversing a fade shifts the
/// new clock so the first frame has the current opacity and the same speed.
#[derive(Default)]
pub(in crate::frontend) struct ScrimState {
    /// Single-surface fixed dims last until the panel is removed.
    panel: Cell<bool>,
    ramp: Cell<Option<OverlayFade>>,
}

impl ScrimState {
    pub(super) fn show(&self, now: Instant) -> bool {
        self.panel.set(true);
        self.target(now, true)
    }

    pub(super) fn start_exit(&self, now: Instant) {
        self.target(now, false);
    }

    pub(super) fn remove_panel(&self, now: Instant, immediate: bool) {
        self.panel.set(false);
        if immediate {
            self.ramp.set(None);
        } else {
            self.start_exit(now);
        }
    }

    fn target(&self, now: Instant, showing: bool) -> bool {
        if self.ramp.get().is_some_and(|ramp| ramp.showing) == showing {
            return false;
        }
        let (level, _) = self.sample(now, true);
        self.ramp.set(Some(OverlayFade::from_level(
            now, SCRIM_FADE, showing, level,
        )));
        true
    }

    /// Returns the fraction of the theme's dim and whether it needs another frame.
    fn sample(&self, now: Instant, fade: bool) -> (f32, bool) {
        if !fade {
            return (f32::from(self.panel.get()), false);
        }
        self.ramp.get().map_or((0., false), |fade| fade.sample(now))
    }
}

/// The desktop and charts share one dim behind all dialogs. A fade lasts
/// 167 ms. On Mica it needs its own composition surface to keep the page's
/// low-alpha card fills stable. A single-surface Mica window uses a fixed dim.
pub(in crate::frontend) struct Scrim {
    pub state: Rc<ScrimState>,
}

impl Render for Scrim {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mica = crate::platform::supports_backdrop();
        let separate = mica && window.supports_composition_overlay();
        let fade = !cx.reduce_motion() && (!mica || separate);
        let (level, moving) = self.state.sample(Instant::now(), fade);
        let color = theme::token("scrim", Palette::current(cx).dark);
        let ramp = self.state.ramp.get();
        let native_exit = separate
            && fade
            && ramp.is_some_and(|r| !r.showing)
            && window.composition_overlay_visible();
        if moving || native_exit {
            window.request_animation_frame();
        }
        if mica
            && (moving || level > 0. || native_exit)
            && let Some(mut ramp) = ramp
        {
            // A fixed dim also records what is visible if motion or the
            // compositor becomes available while the same panel is open.
            if !fade {
                ramp.showing = true;
                ramp.duration = Duration::ZERO;
            }
            return canvas(
                |_, _, _| {},
                move |bounds, _, window, _| window.paint_fading_overlay(bounds, color, ramp),
            )
            .absolute()
            .inset_0()
            .size_full()
            .into_any_element();
        }
        div()
            .absolute()
            .inset_0()
            .when(level > 0., |d| d.bg(color.opacity(level)))
            .into_any_element()
    }
}

#[cfg(test)]
mod scrim_tests {
    use super::ScrimState;
    use std::time::{Duration, Instant};

    #[test]
    fn fixed_dim_lasts_until_the_last_panel_is_removed() {
        let state = ScrimState::default();
        let shown = Instant::now();
        let end = shown + Duration::from_secs(1);
        assert_eq!(state.sample(shown, false), (0., false));
        assert!(state.show(shown));
        assert_eq!(state.sample(shown, false), (1., false));
        state.start_exit(end);
        for ms in [0, 50, 99] {
            assert_eq!(
                state.sample(end + Duration::from_millis(ms), false),
                (1., false)
            );
        }
        state.remove_panel(end + Duration::from_millis(100), false);
        assert_eq!(
            state.sample(end + Duration::from_millis(100), false),
            (0., false)
        );
    }

    #[test]
    fn animated_scrim_finishes_its_fade_after_the_panel_is_gone() {
        let state = ScrimState::default();
        let shown = Instant::now();
        assert!(state.show(shown));
        let halfway = Duration::from_micros(83_500);
        assert_eq!(state.sample(shown + halfway, true), (0.5, true));
        let closing = shown + Duration::from_secs(1);
        assert_eq!(state.sample(closing, true), (1., false));
        state.start_exit(closing);
        assert_eq!(state.sample(closing + halfway, true), (0.5, true));
        state.remove_panel(closing + Duration::from_millis(100), false);
        let (tail, moving) = state.sample(closing + Duration::from_millis(100), true);
        assert!(moving && tail > 0. && tail < 0.5);
        assert_eq!(
            state.sample(closing + Duration::from_millis(167), true),
            (0., false)
        );
    }

    #[test]
    fn replacing_a_closing_panel_preserves_the_dim_in_both_directions() {
        let state = ScrimState::default();
        let opened = Instant::now();
        state.show(opened);
        let close = opened + Duration::from_secs(1);
        state.start_exit(close);
        let replace = close + Duration::from_micros(41_750);
        assert!(state.show(replace));
        assert_eq!(state.sample(replace, true), (0.75, true));
        assert!(!state.show(replace));
        state.remove_panel(replace, true);
        assert_eq!(state.sample(replace, true), (0., false));
    }

    #[test]
    fn a_reversed_scrim_fade_resumes_from_the_visible_level() {
        let state = ScrimState::default();
        let start = Instant::now();
        let quarter = Duration::from_micros(41_750);
        state.show(start);
        let closing = start + quarter * 2;
        assert_eq!(state.sample(closing, true), (0.5, true));
        state.start_exit(closing);
        assert_eq!(state.sample(closing, true), (0.5, true));
        let reopening = closing + quarter;
        state.remove_panel(reopening, false);
        assert!(state.show(reopening));
        assert_eq!(state.sample(reopening, true), (0.25, true));
        assert!(!state.show(reopening + quarter));
        assert_eq!(state.sample(reopening + quarter, true), (0.5, true));
        assert_eq!(state.sample(reopening + quarter * 3, true), (1., false));
    }
}
