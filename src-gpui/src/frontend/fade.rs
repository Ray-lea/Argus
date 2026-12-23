//! The process details pane fading in and out where it is laid out, and what
//! it shows fading in when another row is selected. Nothing slides, so that
//! going through rows quickly keeps everything in its place. Both fades run on
//! live transforms (`shift::live`): the page and the pane replay their last
//! paint meanwhile, and the chart layer gives the pane's curves the same
//! opacity (`PaneFade::opacity`).
use super::shift::{self, LiveMotions};
use super::theme;
use gpui_kit::*;
use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;
use std::time::Duration;

/// How long the pane takes to go when a second press may still bring it back
/// (`row_click`), on `release_curve`.
const RELEASE: Duration = Duration::from_millis(220);

/// Starts at once but stays all but opaque for the first half, so that the
/// second press of a quick double click finds the pane as it was. Then fades
/// without a break in speed.
fn release_curve(t: f32) -> f32 {
    let fade = (2. * t - 1.).max(0.);
    0.04 * t + 0.96 * fade * fade * (3. - 2. * fade)
}

/// The opacity of one part of the window, set or fading.
struct Fade {
    /// Names its animation (`LiveMotions::start`).
    key: &'static str,
    transform: LiveTransform,
}

impl Fade {
    fn new(key: &'static str) -> Self {
        Self {
            key,
            transform: LiveTransform::default(),
        }
    }

    fn opacity(&self) -> f32 {
        self.transform.get().opacity
    }

    fn running(&self, motions: &LiveMotions) -> bool {
        motions.elapsed(self.key).is_some()
    }

    /// Draws at `opacity` from now on; a fade under way ends.
    fn set(&self, opacity: f32, motions: &LiveMotions) {
        motions.stop(self.key);
        self.transform.set(faded(opacity));
    }

    /// Fades between the opacities `from` and `to`; `done` runs once after
    /// the last frame.
    fn start(
        &self,
        (from, to): (f32, f32),
        duration: Duration,
        curve: fn(f32) -> f32,
        motions: &LiveMotions,
        done: impl FnOnce(&mut App) + 'static,
    ) {
        let transform = self.transform.clone();
        motions.start(
            self.key,
            duration,
            move |elapsed| {
                transform.set(faded(if elapsed >= duration {
                    to
                } else {
                    from + (to - from) * curve(elapsed.as_secs_f32() / duration.as_secs_f32())
                }));
            },
            done,
        );
    }

    /// `child` at this opacity. At rest it is drawn as it is.
    fn draw(&self, child: impl IntoElement, motions: &LiveMotions) -> AnyElement {
        if self.running(motions) {
            shift::live(
                child,
                self.transform.clone(),
                shift::Anchor::TopLeft,
                Rc::default(),
            )
            .into_any_element()
        } else {
            child.into_any_element()
        }
    }
}

fn faded(opacity: f32) -> LiveTransformValue {
    LiveTransformValue {
        opacity,
        ..LiveTransformValue::default()
    }
}

/// What the details pane is about.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Subject {
    /// The row's key; empty for this computer's overview.
    pub(super) key: String,
    /// The rows picked together, shown as one selection in place of `key`.
    pub(super) picks: Vec<String>,
}

impl Subject {
    /// Names the content: rows picked one after another stay one selection.
    pub(super) fn id(&self) -> &str {
        if self.picks.is_empty() {
            &self.key
        } else {
            "picks"
        }
    }
}

/// How the details pane is drawn, shared with the chart layer.
pub(super) struct PaneFade {
    /// The charts the details region drew when it last rendered.
    pub(super) charts: RefCell<HashSet<String>>,
    pane: Fade,
    content: Fade,
    /// Whether the pane was last to show. `None` while another page shows:
    /// the pane then comes back with its page rather than fading in.
    shown: Cell<Option<bool>>,
    /// What it last showed, which it keeps showing while it fades out.
    subject: RefCell<Option<Subject>>,
}

impl Default for PaneFade {
    fn default() -> Self {
        Self {
            charts: RefCell::default(),
            pane: Fade::new("details-pane"),
            content: Fade::new("details-content"),
            shown: Cell::new(None),
            subject: RefCell::default(),
        }
    }
}

impl PaneFade {
    /// The opacity of what the pane shows, for the curves in it.
    pub(super) fn opacity(&self) -> f32 {
        self.pane.opacity() * self.content.opacity()
    }

    /// The pane's own opacity.
    pub(super) fn pane_opacity(&self) -> f32 {
        self.pane.opacity()
    }

    pub(super) fn subject(&self) -> Option<Subject> {
        self.subject.borrow().clone()
    }

    /// Another page shows.
    pub(super) fn leave(&self, motions: &LiveMotions) {
        if self.shown.take().is_some() {
            self.pane.set(1., motions);
            self.content.set(1., motions);
            self.subject.take();
        }
    }

    /// Shows or hides the pane, fading it when that changed and `animate`
    /// allows. `held`: a second press may still bring it back. Returns whether
    /// it takes its place in the page, which it gives up once it has faded
    /// out; `done` renders the page then.
    pub(super) fn show(
        &self,
        shown: bool,
        held: bool,
        animate: bool,
        motions: &LiveMotions,
        done: impl FnOnce(&mut App) + 'static,
    ) -> bool {
        let before = self.shown.replace(Some(shown));
        let to = f32::from(shown);
        if !animate || before.is_none() {
            self.pane.set(to, motions);
        } else if before != Some(shown) {
            let from = self.pane.opacity();
            if from <= 0. {
                // A pane that was gone brings its content along.
                self.content.set(1., motions);
                self.subject.take();
            }
            let (duration, curve): (_, fn(f32) -> f32) = if shown {
                (theme::motion_duration(), theme::ease_enter)
            } else if held {
                (RELEASE, release_curve)
            } else {
                (theme::motion_duration(), |t| t)
            };
            // Turned back halfway, it has only that far to go.
            let duration = duration.mul_f32((to - from).abs());
            self.pane.start((from, to), duration, curve, motions, done);
        }
        shown || self.pane.opacity() > 0.
    }

    /// The pane shows `subject`, which fades in when it is another one;
    /// `done` renders the pane after that.
    pub(super) fn show_subject(
        &self,
        subject: Subject,
        animate: bool,
        motions: &LiveMotions,
        done: impl FnOnce(&mut App) + 'static,
    ) {
        let before = self.subject.replace(Some(subject));
        let subject = self.subject.borrow();
        let same = before.as_ref().map(Subject::id) == subject.as_ref().map(Subject::id);
        if !animate || before.is_none() {
            self.content.set(1., motions);
        } else if !same {
            // Rows selected in quick succession: the fade goes on from where
            // it is, so that the pane does not blink at each of them.
            let from = if self.content.running(motions) {
                self.content.opacity()
            } else {
                0.
            };
            self.content.start(
                (from, 1.),
                theme::motion_duration(),
                theme::ease_enter,
                motions,
                done,
            );
        }
    }

    pub(super) fn draw_pane(&self, pane: impl IntoElement, motions: &LiveMotions) -> AnyElement {
        self.pane.draw(pane, motions)
    }

    pub(super) fn draw_content(
        &self,
        content: impl IntoElement,
        motions: &LiveMotions,
    ) -> AnyElement {
        self.content.draw(content, motions)
    }
}

#[cfg(test)]
mod tests {
    // Named imports keep the glob-imported GPUI `test` macro out of scope.
    use super::{PaneFade, RELEASE, Subject, release_curve};
    use crate::frontend::shift::LiveMotions;
    use std::time::{Duration, Instant};

    /// One frame at 100 Hz.
    const FRAME: Duration = Duration::from_millis(10);
    /// The curves meet their ends to rounding.
    const NEAR: f32 = 1e-4;

    struct Pane {
        fade: PaneFade,
        motions: LiveMotions,
        now: Instant,
    }

    impl Pane {
        /// A page that has just come in with its pane `shown`.
        fn new(shown: bool) -> Self {
            let pane = Self {
                fade: PaneFade::default(),
                motions: LiveMotions::default(),
                now: Instant::now(),
            };
            pane.show(shown, false);
            pane
        }

        fn show(&self, shown: bool, held: bool) -> bool {
            self.fade.show(shown, held, true, &self.motions, |_| {})
        }

        fn select(&self, key: &str) {
            let subject = Subject {
                key: key.into(),
                picks: Vec::new(),
            };
            self.fade.show_subject(subject, true, &self.motions, |_| {});
        }

        /// The first frame only begins an animation, so one more is drawn.
        fn frames(&mut self, count: u32) {
            for _ in 0..=count {
                self.motions.step(self.now);
                self.now += FRAME;
            }
        }
    }

    #[test]
    fn a_page_comes_back_with_its_pane_as_it_is() {
        let pane = Pane::new(true);
        assert_eq!(pane.fade.opacity(), 1.);
        assert!(!pane.motions.active());
        assert!(!Pane::new(false).show(false, false));
    }

    #[test]
    fn the_pane_keeps_its_place_until_it_has_faded_out() {
        let mut pane = Pane::new(true);
        assert!(pane.show(false, false));
        pane.frames(5);
        let halfway = pane.fade.pane_opacity();
        assert!(halfway > 0. && halfway < 1.);
        assert!(pane.show(false, false));
        pane.frames(30);
        assert_eq!(pane.fade.pane_opacity(), 0.);
        assert!(!pane.show(false, false));
    }

    #[test]
    fn a_pane_turned_back_goes_on_from_its_opacity() {
        let mut pane = Pane::new(true);
        pane.show(false, false);
        pane.frames(8);
        let left = pane.fade.pane_opacity();
        assert!(pane.show(true, false));
        assert!((pane.fade.pane_opacity() - left).abs() < NEAR);
        pane.frames(30);
        assert_eq!(pane.fade.pane_opacity(), 1.);
        assert!(!pane.motions.active());
    }

    #[test]
    fn without_animation_the_pane_is_there_or_gone() {
        let pane = Pane::new(true);
        assert!(!pane.fade.show(false, true, false, &pane.motions, |_| {}));
        assert!(pane.fade.show(true, false, false, &pane.motions, |_| {}));
        assert!(!pane.motions.active());
    }

    #[test]
    fn a_quick_double_click_finds_the_pane_all_but_opaque() {
        assert_eq!(release_curve(0.), 0.);
        assert_eq!(release_curve(1.), 1.);
        assert!(
            (1..=100)
                .all(|i| { release_curve(i as f32 / 100.) > release_curve((i - 1) as f32 / 100.) })
        );
        let mut pane = Pane::new(true);
        pane.show(false, true);
        pane.frames(RELEASE.as_millis() as u32 / 20);
        assert!(pane.fade.pane_opacity() > 0.97);
    }

    #[test]
    fn another_row_fades_in_and_the_same_one_stays() {
        let mut pane = Pane::new(true);
        pane.select("1:1");
        assert_eq!(pane.fade.opacity(), 1.);
        pane.select("1:1");
        assert!(!pane.motions.active());
        pane.select("2:1");
        assert!(pane.fade.opacity() < NEAR);
        pane.frames(30);
        assert_eq!(pane.fade.opacity(), 1.);
    }

    #[test]
    fn rows_selected_in_quick_succession_do_not_blink() {
        let mut pane = Pane::new(true);
        pane.select("1:1");
        pane.select("2:1");
        pane.frames(3);
        let mut seen = pane.fade.opacity();
        assert!(seen > 0.);
        for row in 3..12 {
            pane.select(&format!("{row}:1"));
            assert!(pane.fade.opacity() > seen - NEAR);
            pane.frames(3);
            seen = pane.fade.opacity();
        }
        assert!(seen > 0.9);
    }

    #[test]
    fn a_pane_that_was_gone_brings_its_content_along() {
        let mut pane = Pane::new(true);
        pane.select("1:1");
        pane.show(false, false);
        pane.frames(30);
        pane.show(true, false);
        pane.select("2:1");
        // One fade, the pane's: the content does not fade in inside it.
        pane.frames(5);
        assert_eq!(pane.fade.opacity(), pane.fade.pane_opacity());
    }
}
