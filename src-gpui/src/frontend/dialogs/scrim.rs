//! Shared 167 ms backdrop dim (`Scrim`) behind all dialogs.
use super::super::*;

const SCRIM_FADE: Duration = Duration::from_millis(167);

/// Fade clocks for the dim shared by all dialogs. Reversing a fade shifts the
/// new clock so the first frame has the current opacity and the same speed.
#[derive(Default)]
pub(in crate::frontend) struct ScrimState {
    pub(super) shown: Cell<Option<Instant>>,
    leaving: Cell<Option<Instant>>,
}

impl ScrimState {
    pub(super) fn show(&self, now: Instant) -> bool {
        if self.shown.get().is_some() {
            return false;
        }
        let (level, _) = self.sample(now, true);
        self.shown.set(Some(now - SCRIM_FADE.mul_f64(level.into())));
        self.leaving.set(None);
        true
    }

    pub(super) fn start_exit(&self, now: Instant) {
        let (level, _) = self.sample(now, true);
        self.leaving
            .set(Some(now - SCRIM_FADE.mul_f64((1. - level).into())));
    }

    /// Returns the fraction of the theme's dim and whether it needs another frame.
    fn sample(&self, now: Instant, fade: bool) -> (f32, bool) {
        if !fade {
            return (if self.shown.get().is_some() { 1. } else { 0. }, false);
        }
        let (start, leaving) = match (self.shown.get(), self.leaving.get()) {
            (_, Some(start)) => (start, true),
            (Some(start), None) => (start, false),
            (None, None) => return (0., false),
        };
        let t =
            (now.saturating_duration_since(start).as_secs_f32() / SCRIM_FADE.as_secs_f32()).min(1.);
        (if leaving { 1. - t } else { t }, t < 1.)
    }
}

/// The desktop and charts share one dim behind all dialogs. A fade lasts
/// 167 ms. On Mica it needs its own composition surface to keep the page's
/// low-alpha card fills stable. A single-surface Mica window uses a fixed dim.
pub(in crate::frontend) struct Scrim {
    pub state: Rc<ScrimState>,
    /// The part behind the caption buttons, drawn by the title row under
    /// them: the buttons stay bright on the dimmed bar, as the interface's
    /// transparent `.caption` buttons over `.overlay.scrim`. The layer leaves them out.
    pub captions: bool,
}

impl Render for Scrim {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mica = crate::platform::supports_backdrop();
        let separate = mica && window.supports_composition_overlay();
        let fade = !cx.reduce_motion() && (!mica || separate);
        let (level, moving) = self.state.sample(Instant::now(), fade);
        let color = theme::token("scrim", Palette::current(cx).dark).opacity(level);
        if self.captions {
            // A cached view of its own inside the title row: its fade draws
            // only it, while the desktop around it replays.
            if moving {
                window.request_isolated_animation_frame();
            }
            return div()
                .size_full()
                .when(level > 0., |d| d.bg(color))
                .into_any_element();
        }
        if moving {
            window.request_animation_frame();
        }
        // The caption buttons stay above the dim: the toolbar row stops short
        // of them, and the title row dims the room behind them itself.
        let toolbar = theme::dimension("toolbarHeight");
        if separate && moving {
            return canvas(
                |_, _, _| {},
                move |bounds, _, window, _| {
                    let top = toolbar.min(bounds.size.height);
                    let buttons = caption::width().min(bounds.size.width);
                    window.paint_composition_overlay(bounds, |window| {
                        window.paint_quad(fill(
                            Bounds::new(bounds.origin, size(bounds.size.width - buttons, top)),
                            color,
                        ));
                        window.paint_quad(fill(
                            Bounds::new(
                                point(bounds.origin.x, bounds.origin.y + top),
                                size(bounds.size.width, bounds.size.height - top),
                            ),
                            color,
                        ));
                    });
                },
            )
            .absolute()
            .inset_0()
            .size_full()
            .into_any_element();
        }
        let dim = || div().absolute().bg(color);
        div()
            .absolute()
            .inset_0()
            .when(level > 0., |d| {
                d.child(dim().top_0().left_0().right(caption::width()).h(toolbar))
                    .child(dim().top(toolbar).left_0().right_0().bottom_0())
            })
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
        state.shown.set(None);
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
        state.shown.set(None);
        let (tail, moving) = state.sample(closing + Duration::from_millis(100), true);
        assert!(moving && tail > 0. && tail < 0.5);
        assert_eq!(
            state.sample(closing + Duration::from_millis(167), true),
            (0., false)
        );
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
        state.shown.set(None);
        assert!(state.show(reopening));
        assert_eq!(state.sample(reopening, true), (0.25, true));
        assert!(!state.show(reopening + quarter));
        assert_eq!(state.sample(reopening + quarter, true), (0.5, true));
        assert_eq!(state.sample(reopening + quarter * 3, true), (1., false));
    }
}
