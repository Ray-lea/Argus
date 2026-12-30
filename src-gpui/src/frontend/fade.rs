//! The process details pane fading in and out where it is laid out, over the
//! part of the list that fades the other way under it, and what it shows
//! fading in when another row is selected. Nothing slides, so that going
//! through rows quickly keeps everything in its place. The fades run on live
//! transforms (`shift::live`): the page and the pane replay their last
//! paint meanwhile, and the chart layer gives the pane's curves the same
//! opacity (`PaneFade::opacity`).
use super::shift::{self, LiveMotions};
use super::theme;
use gpui_kit::*;
use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;
use std::time::Duration;

/// How long the pane takes to go, on `ease_leave`.
const LEAVE: Duration = Duration::from_millis(280);

/// Begins gently, so that the second press of a quick double click, which
/// brings the pane back (`row_click`), finds it little changed, and spreads
/// the rest evenly: a large part of the window does not change at once. It
/// ends without a tail too faint to see.
fn ease_leave(t: f32) -> f32 {
    theme::bezier(0.5, 0., 0.7, 0.9, t)
}

/// The opacity of one part of the window, set or fading.
struct Fade {
    /// Names its animation (`LiveMotions::start`).
    key: &'static str,
    transform: LiveTransform,
    /// As opaque as `transform` is not: for what shows through this part.
    under: LiveTransform,
}

impl Fade {
    fn new(key: &'static str) -> Self {
        Self {
            key,
            transform: LiveTransform::default(),
            under: LiveTransform::new(faded(0.)),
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
        self.under.set(faded(1. - opacity));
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
        let (transform, under) = (self.transform.clone(), self.under.clone());
        motions.start(
            self.key,
            duration,
            move |elapsed| {
                let opacity = if elapsed >= duration {
                    to
                } else {
                    from + (to - from) * curve(elapsed.as_secs_f32() / duration.as_secs_f32())
                };
                transform.set(faded(opacity));
                under.set(faded(1. - opacity));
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
#[derive(Clone, Default)]
pub(super) struct Subject {
    /// The row's key; empty for this computer's overview.
    pub(super) key: String,
    /// The rows picked together, shown as one selection in place of `key`.
    pub(super) picks: Vec<String>,
    /// Keep the same read-only content through the closing fade, even
    /// though clearing the selection immediately disables copying it.
    pub(super) exited: Option<Rc<super::pages::ExitedDetails>>,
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
    /// Whether the pane took its place in the page when it was last rendered,
    /// and whether it gave the place up in that render, faded out.
    placed: Cell<bool>,
    gave_way: Cell<bool>,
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
            placed: Cell::new(false),
            gave_way: Cell::new(false),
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

    /// Whether the pane takes its place in the page (`show`).
    pub(super) fn placed(&self) -> bool {
        self.placed.get()
    }

    /// Whether the render under way is the one that takes the pane out of the
    /// page once it has faded out: the list's columns then ease into its room.
    pub(super) fn gave_way(&self) -> bool {
        self.gave_way.get()
    }

    /// Whether the pane is fading in or out, with the list under it.
    pub(super) fn crossing(&self, motions: &LiveMotions) -> bool {
        self.pane.running(motions)
    }

    /// The selection brings the pane in. A change of subject in an open
    /// pane only animates the content, not the row that was just selected.
    pub(super) fn entering(&self, motions: &LiveMotions) -> bool {
        self.shown.get() == Some(true) && self.crossing(motions)
    }

    /// Whether the list ends at the pane rather than at the card's edge.
    pub(super) fn beside(&self, motions: &LiveMotions) -> bool {
        self.placed() && !self.crossing(motions)
    }

    /// The opacity of what lies under the pane.
    pub(super) fn under(&self) -> LiveTransform {
        self.pane.under.clone()
    }

    /// Another page shows.
    pub(super) fn leave(&self, motions: &LiveMotions) {
        if self.shown.take().is_some() {
            self.pane.set(1., motions);
            self.content.set(1., motions);
            self.placed.set(false);
            self.gave_way.set(false);
            self.subject.take();
        }
    }

    /// Shows or hides the pane, fading it when that changed and `animate`
    /// allows. Returns whether it takes its place in the page, which it gives
    /// up once it has faded out; `done` renders the page after either fade,
    /// with the list no longer under the pane.
    pub(super) fn show(
        &self,
        shown: bool,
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
            } else {
                (LEAVE, ease_leave)
            };
            // Turned back halfway, it has only that far to go.
            let duration = duration.mul_f32((to - from).abs());
            self.pane.start((from, to), duration, curve, motions, done);
        }
        let placed = shown || self.pane.opacity() > 0.;
        if !placed {
            self.subject.take();
        }
        let before = self.placed.replace(placed);
        self.gave_way.set(animate && before && !placed);
        placed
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

    /// A part of the list that lies under the pane while it fades.
    pub(super) fn draw_under(&self, part: impl IntoElement) -> AnyElement {
        shift::live(part, self.under(), shift::Anchor::TopLeft, Rc::default()).into_any_element()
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
    use super::{LEAVE, PaneFade, Subject, ease_leave};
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
            pane.show(shown);
            pane
        }

        fn show(&self, shown: bool) -> bool {
            self.fade.show(shown, true, &self.motions, |_| {})
        }

        fn select(&self, key: &str) {
            let subject = Subject {
                key: key.into(),
                ..Default::default()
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
        assert!(!Pane::new(false).show(false));
    }

    #[test]
    fn the_pane_keeps_its_place_until_it_has_faded_out() {
        let mut pane = Pane::new(true);
        pane.select("1:1");
        assert!(pane.show(false));
        pane.frames(16);
        let halfway = pane.fade.pane_opacity();
        assert!(halfway > 0.4 && halfway < 0.6);
        assert!(pane.show(false) && pane.fade.placed());
        assert_eq!(pane.fade.subject().unwrap().key, "1:1");
        pane.frames(30);
        assert_eq!(pane.fade.pane_opacity(), 0.);
        assert!(!pane.show(false) && !pane.fade.placed());
        assert!(pane.fade.subject().is_none());
    }

    #[test]
    fn the_list_shows_under_the_pane_as_much_as_that_has_faded() {
        let mut pane = Pane::new(true);
        let under = |pane: &Pane| pane.fade.under().get().opacity;
        let crossing = |pane: &Pane| pane.fade.crossing(&pane.motions);
        assert!(under(&pane) < NEAR && pane.fade.beside(&pane.motions));
        for shown in [false, true, false] {
            pane.show(shown);
            assert_eq!(pane.fade.entering(&pane.motions), shown);
            // Over the last frames too, neither changes at once.
            let mut last = under(&pane);
            while crossing(&pane) {
                assert!(!pane.fade.beside(&pane.motions));
                assert!((under(&pane) + pane.fade.pane_opacity() - 1.).abs() < NEAR);
                assert!((under(&pane) - last).abs() < 0.2);
                last = under(&pane);
                pane.frames(0);
            }
            assert!((under(&pane) - f32::from(!shown)).abs() < NEAR);
            assert!(!pane.fade.entering(&pane.motions));
            assert_eq!(pane.show(shown), shown);
            assert_eq!(pane.fade.beside(&pane.motions), shown);
        }
    }

    #[test]
    fn the_columns_ease_once_the_pane_has_faded_out() {
        let mut pane = Pane::new(true);
        pane.show(false);
        assert!(!pane.fade.gave_way());
        pane.frames(40);
        // In the render that takes the pane out, not in the next.
        pane.show(false);
        assert!(pane.fade.gave_way());
        pane.show(false);
        assert!(!pane.fade.gave_way());
        // The list makes room for a pane at once.
        pane.show(true);
        assert!(!pane.fade.gave_way());
        // Nothing eases without animation, or with a page that comes back.
        pane.fade.show(false, false, &pane.motions, |_| {});
        assert!(!pane.fade.gave_way());
        pane.show(true);
        pane.fade.leave(&pane.motions);
        pane.show(false);
        assert!(!pane.fade.gave_way());
    }

    #[test]
    fn a_pane_turned_back_goes_on_from_its_opacity() {
        let mut pane = Pane::new(true);
        pane.show(false);
        pane.frames(15);
        let left = pane.fade.pane_opacity();
        assert!(pane.show(true));
        assert!(pane.fade.entering(&pane.motions));
        assert!((pane.fade.pane_opacity() - left).abs() < NEAR);
        pane.frames(30);
        assert_eq!(pane.fade.pane_opacity(), 1.);
        assert!(!pane.motions.active());
    }

    #[test]
    fn without_animation_the_pane_is_there_or_gone() {
        let pane = Pane::new(true);
        assert!(!pane.fade.show(false, false, &pane.motions, |_| {}));
        assert!(pane.fade.show(true, false, &pane.motions, |_| {}));
        assert!(!pane.fade.entering(&pane.motions));
        assert!(!pane.motions.active());
    }

    #[test]
    fn the_pane_does_not_go_all_at_once() {
        assert!(ease_leave(0.) < NEAR && ease_leave(1.) > 1. - NEAR);
        // Never more than a tenth of it in a frame at 60 Hz.
        let frame = 1. / 60. / LEAVE.as_secs_f32();
        assert!((0..100).all(|i| {
            let t = i as f32 / 100.;
            let step = ease_leave((t + frame).min(1.)) - ease_leave(t);
            step > 0. && step < 0.11
        }));
        // The second press of a quick double click finds it little changed.
        let mut pane = Pane::new(true);
        pane.show(false);
        pane.frames(7);
        assert!(pane.fade.pane_opacity() > 0.9);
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
        assert!(!pane.fade.entering(&pane.motions));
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
        pane.show(false);
        pane.frames(40);
        pane.show(true);
        pane.select("2:1");
        // One fade, the pane's: the content does not fade in inside it.
        pane.frames(5);
        assert_eq!(pane.fade.opacity(), pane.fade.pane_opacity());
    }
}
