//! Icons that move when their controls are pointed at or swap icons (pause
//! for play). The main navigation's Settings gear follows its pointer states.
//!
//! An icon is one rasterized sprite, so a motion is a transform of the whole
//! icon: a turn, a swing, a nudge, a swell or a squash. Every motion ends on
//! the icon exactly as it rests, drawn untransformed on whole pixels, and
//! none repeats. Under reduced motion nothing starts.
use super::*;
use argus_view_logic::motion::gear::{Gear, GearState};
use std::f32::consts::PI;

/// What an icon does when its control is pointed at.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Motion {
    /// Turns from this many degrees back to its place. The icon looks the
    /// same at the start: a whole turn, or one of its own symmetries.
    Spin(f32),
    /// Swings this many degrees and back.
    Swing(f32),
    /// Moves this far (px) and back.
    Nudge(f32, f32),
    /// Swells a little and settles.
    Pop,
    /// Closes and opens, as an eye.
    Blink,
    /// Comes in for the icon it replaced.
    Enter,
}

/// How an icon is drawn at one moment of its motion.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Pose {
    pub scale: (f32, f32),
    /// Clockwise, in radians.
    pub turn: f32,
    pub shift: (f32, f32),
    pub alpha: f32,
}

impl Pose {
    const REST: Pose = Pose {
        scale: (1., 1.),
        turn: 0.,
        shift: (0., 0.),
        alpha: 1.,
    };
}

/// Out quickly and back at leisure: 0 at both ends, 1 a fifth of the way in.
fn there_and_back(t: f32) -> f32 {
    (PI * theme::ease_enter(t)).sin()
}

impl Motion {
    /// The motion of a product icon. Icons with a direction follow it, those
    /// that turn in real life turn, and the rest swell.
    pub(super) fn of(name: &str) -> Self {
        match name {
            // The gear has six teeth: a sixth of a turn brings it onto itself.
            "SettingsIcon" => Self::Spin(-60.),
            // The crosshair has four arms: a quarter turn brings it onto itself.
            "CrosshairIcon" => Self::Spin(90.),
            "RefreshIcon" | "RestartIcon" => Self::Spin(-360.),
            "ResetIcon" => Self::Spin(360.),
            "HistoryIcon" | "DataIcon" => Self::Swing(-40.),
            "ThemeIcon" => Self::Swing(180.),
            "PinIcon" | "PinFilledIcon" | "UnpinIcon" => Self::Swing(-18.),
            "TimerIcon" | "SparkleIcon" | "MotionIcon" => Self::Swing(18.),
            "ServicesIcon" => Self::Swing(12.),
            "TrashIcon" => Self::Swing(-10.),
            "UpdateIcon" | "DownloadIcon" | "TrayIcon" | "SortDescendingIcon" | "ChevronDown" => {
                Self::Nudge(0., 2.)
            }
            "UploadIcon" | "SortAscendingIcon" | "ChevronUp" | "TransferIcon" => {
                Self::Nudge(0., -2.)
            }
            "ExternalIcon" | "ExternalLinkIcon" => Self::Nudge(1.5, -1.5),
            // Drawn pointing left in a right-to-left interface (`theme::glyph`).
            "ChevronRight" | "GoToIcon" | "ArrowRightIcon"
                if gpui_kit::gpui::is_right_to_left_interface() =>
            {
                Self::Nudge(-2., 0.)
            }
            "GoToIcon" | "ArrowRightIcon" | "LatestIcon" | "ChevronRight" | "RunTaskIcon" => {
                Self::Nudge(2., 0.)
            }
            "KeyboardIcon" => Self::Nudge(0., 1.),
            "EyeIcon" | "EyeOffIcon" => Self::Blink,
            _ => Self::Pop,
        }
    }

    pub(super) fn duration(self) -> Duration {
        Duration::from_millis(match self {
            Self::Spin(degrees) if degrees.abs() >= 180. => 620,
            Self::Spin(_) => 420,
            Self::Swing(_) => 460,
            Self::Nudge(..) => 420,
            Self::Pop => 320,
            Self::Blink => 240,
            Self::Enter => 260,
        })
    }

    /// How far (0 to 1) a play of this motion begun at `since` is at `now`;
    /// `None` without a play and once it is over. A play runs its course
    /// once: a control drawn anew afterwards (another page and back, a
    /// dialog opened again) shows its icon at rest.
    pub(super) fn played(self, since: Option<Instant>, now: Instant) -> Option<f32> {
        let t = now.saturating_duration_since(since?).as_secs_f32() / self.duration().as_secs_f32();
        (t < 1.).then_some(t)
    }

    /// The icon `t` (0 to 1) into the motion; at rest once it is over.
    pub(super) fn pose(self, t: f32) -> Pose {
        if t >= 1. {
            return Pose::REST;
        }
        let t = t.max(0.);
        match self {
            Self::Spin(degrees) => Pose {
                turn: degrees.to_radians() * (1. - theme::ease_move(t)),
                ..Pose::REST
            },
            Self::Swing(degrees) => Pose {
                turn: degrees.to_radians() * there_and_back(t),
                ..Pose::REST
            },
            Self::Nudge(x, y) => {
                let far = there_and_back(t);
                Pose {
                    shift: (x * far, y * far),
                    ..Pose::REST
                }
            }
            Self::Pop => {
                let scale = 1. + 0.14 * there_and_back(t);
                Pose {
                    scale: (scale, scale),
                    ..Pose::REST
                }
            }
            Self::Blink => Pose {
                scale: (1., 1. - 0.82 * (PI * t).sin()),
                ..Pose::REST
            },
            Self::Enter => {
                // Passes its size a little before it settles.
                let scale = 0.6 + 0.4 * theme::bezier(0.34, 1.56, 0.64, 1., t);
                Pose {
                    scale: (scale, scale),
                    alpha: theme::ease_out((t / 0.5).min(1.)),
                    ..Pose::REST
                }
            }
        }
    }
}

/// One control's icon: how often it was set moving and when last, and what
/// it last drew.
pub(super) struct Play {
    plays: u64,
    /// When the last play began. Its progress is taken from here rather than
    /// from the animation's own state, which GPUI drops whenever the control
    /// is not drawn and starts afresh when it is drawn again.
    since: Option<Instant>,
    name: String,
    /// The last play was for a new icon rather than for the pointer.
    entered: bool,
}

/// Every control's icon, shared with the controls' hover listeners; and
/// whether motion is reduced, for the icons swapped while drawing.
#[derive(Default)]
pub(super) struct IconMotions {
    plays: Rc<RefCell<HashMap<SharedString, Play>>>,
    still: Cell<bool>,
    settings_gear: Rc<RefCell<NavSettingsGear>>,
}

impl IconMotions {
    /// Follows the interface's motion setting.
    pub(super) fn set_still(&self, still: bool) {
        self.still.set(still);
        if still {
            *self.settings_gear.borrow_mut() = NavSettingsGear::default();
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum GearPointer {
    Mouse,
    Touch(TouchId),
}

#[derive(Default)]
struct NavSettingsGear {
    motion: Gear,
    pressed: Option<GearPointer>,
    pressed_in_active_window: bool,
    over: bool,
}

impl NavSettingsGear {
    fn request_pose(&mut self) -> bool {
        self.motion.set_state(if self.pressed.is_some() {
            GearState::Pressed
        } else if self.over {
            GearState::PointerOver
        } else {
            GearState::Normal
        })
    }

    fn press(&mut self, pointer: GearPointer, window: &Window) {
        self.pressed = Some(pointer);
        self.pressed_in_active_window = window.is_window_active();
    }

    fn cancel_inactive_press(&mut self, window: &Window) {
        if self.pressed.is_some() && self.pressed_in_active_window && !window.is_window_active() {
            self.pressed = None;
            self.request_pose();
        }
    }

    fn update_mouse_button(&mut self, button: Option<MouseButton>) {
        // A move without the button also clears a press if capture was lost.
        if self.pressed == Some(GearPointer::Mouse) && button != Some(MouseButton::Left) {
            self.pressed = None;
        }
    }

    fn observe_mouse<E: MouseEvent>(
        gear: &Rc<RefCell<Self>>,
        window: &mut Window,
        observe: impl Fn(&mut Self, &E, &Window) + 'static,
    ) {
        let gear = gear.clone();
        let view = window.current_view();
        window.on_mouse_event(move |event: &E, phase, window, cx| {
            if phase.capture() && !cx.reduce_motion() {
                let mut gear = gear.borrow_mut();
                observe(&mut gear, event, window);
                if gear.request_pose() {
                    cx.notify(view);
                }
            }
        });
    }

    fn observe_tab(gear: Rc<RefCell<Self>>, hitbox: Hitbox, window: &mut Window) {
        Self::observe_mouse(&gear, window, {
            let hitbox = hitbox.clone();
            move |gear, event: &MouseDownEvent, window| {
                if event.button == MouseButton::Left
                    && gear.pressed.is_none()
                    && !window.last_input_was_touch()
                    && hitbox.is_hovered(window)
                {
                    gear.press(GearPointer::Mouse, window);
                }
            }
        });
        Self::observe_mouse(&gear, window, {
            let hitbox = hitbox.clone();
            move |gear, event: &MouseUpEvent, window| {
                if event.button == MouseButton::Left
                    && gear.pressed == Some(GearPointer::Mouse)
                    && !crate::platform::primary_mouse_button_is_down()
                {
                    gear.pressed = None;
                    gear.over = hitbox.is_hovered(window);
                }
            }
        });
        Self::observe_mouse(&gear, window, {
            let hitbox = hitbox.clone();
            move |gear, event: &MouseMoveEvent, window| {
                gear.over = hitbox.is_hovered(window);
                gear.update_mouse_button(event.pressed_button);
            }
        });
        Self::observe_mouse(&gear, window, |gear, event: &MouseExitEvent, _| {
            gear.over = false;
            gear.update_mouse_button(event.pressed_button);
        });
        window.observe_touch_contacts(move |event, window, cx| {
            if cx.reduce_motion() {
                return false;
            }
            let mut gear = gear.borrow_mut();
            let pointer = GearPointer::Touch(event.id);
            match event.phase {
                TouchPhase::Started
                    if gear.pressed.is_none() && hitbox.is_hovered_at(event.position, window) =>
                {
                    gear.over = false;
                    gear.press(pointer, window);
                }
                TouchPhase::Ended | TouchPhase::Cancelled if gear.pressed == Some(pointer) => {
                    gear.pressed = None;
                    gear.over = false;
                }
                _ => return false,
            }
            gear.request_pose()
        });
    }
}

impl Desktop {
    pub(in crate::frontend) fn nav_settings_icon(&self, window: &Window) -> AnyElement {
        let glyph = theme::glyph("SettingsIcon");
        if self.nav.icon_motions.still.get() {
            return glyph.into_any_element();
        }
        let mut gear = self.nav.icon_motions.settings_gear.borrow_mut();
        gear.cancel_inactive_press(window);
        let sample = gear.motion.sample(Instant::now());
        if sample.needs_frame {
            window.request_animation_frame();
        }
        if sample.degrees == 0. || sample.degrees == 360. {
            return glyph.into_any_element();
        }
        glyph
            .transform(Transformation::rotate(radians(sample.degrees.to_radians())))
            .into_any_element()
    }

    /// Observe the tab's entire hitbox and leave input for the tab to handle.
    pub(in crate::frontend) fn nav_settings_icon_probe(&self) -> Stateful<Div> {
        let probe = div().id("settings-gear-probe").absolute().inset_0();
        if self.nav.icon_motions.still.get() {
            return probe;
        }
        let gear = self.nav.icon_motions.settings_gear.clone();
        let test = self.options.test;
        probe.child(
            canvas(
                |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
                move |_, hitbox, window, cx| {
                    if cx.reduce_motion() {
                        return;
                    }
                    {
                        let mut settings = gear.borrow_mut();
                        settings.over = (test || window.is_window_hovered())
                            && !window.last_input_was_touch()
                            && hitbox.is_hovered(window);
                        settings.cancel_inactive_press(window);
                        settings.request_pose();
                        // A text-only tab keeps time without scheduling frames.
                        settings.motion.layout(Instant::now());
                    }
                    NavSettingsGear::observe_tab(gear, hitbox, window);
                },
            )
            .absolute()
            .inset_0(),
        )
    }

    /// The icon of the control `control`, drawn through the motion it was
    /// last set on (`icon_probe`). Without a colour it takes the text
    /// colour around it.
    pub(in crate::frontend) fn moving_icon(
        &self,
        control: &SharedString,
        name: &str,
        color: Option<Hsla>,
        side: Option<Pixels>,
    ) -> AnyElement {
        let still = self.nav.icon_motions.still.get();
        let (plays, entered, since) = {
            let mut all = self.nav.icon_motions.plays.borrow_mut();
            // Notices and dialogs bring controls under ever new names: start
            // over rather than keep every one of them.
            if all.len() > 512 && !all.contains_key(control) {
                all.clear();
            }
            let play = all.entry(control.clone()).or_insert_with(|| Play {
                plays: 0,
                since: None,
                name: name.to_owned(),
                entered: false,
            });
            // The control shows another icon than it did: that one comes in.
            if play.name != name {
                play.name = name.to_owned();
                if !still {
                    play.plays += 1;
                    play.since = Some(Instant::now());
                    play.entered = true;
                }
            }
            (play.plays, play.entered, play.since)
        };
        let glyph = match color {
            Some(color) => icon(name, color),
            None => theme::glyph(name),
        };
        let glyph = match side {
            Some(side) => glyph.size(side),
            None => glyph,
        };
        let motion = if entered {
            Motion::Enter
        } else {
            Motion::of(name)
        };
        // At rest without a play, and once the last one is over: no
        // animation, so no frames.
        let now = Instant::now();
        let Some(since) = since.filter(|&at| !still && motion.played(Some(at), now).is_some())
        else {
            return glyph.into_any_element();
        };
        // A new id for each play keeps the frames coming until it is over;
        // the pose follows the play's own clock, so a control drawn anew
        // during a play takes it up where it is.
        glyph
            .with_animation(
                ElementId::NamedInteger("icon-motion".into(), plays),
                Animation::new(motion.duration()),
                move |glyph, _| {
                    let t = motion.played(Some(since), Instant::now()).unwrap_or(1.);
                    let pose = motion.pose(t);
                    if pose == Pose::REST {
                        return glyph;
                    }
                    let glyph = glyph.transform(
                        Transformation::scale(size(pose.scale.0, pose.scale.1))
                            .with_rotation(radians(pose.turn))
                            .with_translation(point(px(pose.shift.0), px(pose.shift.1))),
                    );
                    match color {
                        Some(color) if pose.alpha < 1. => {
                            glyph.text_color(color.opacity(pose.alpha))
                        }
                        _ => glyph,
                    }
                },
            )
            .into_any_element()
    }

    /// A cover the control `control` lays over itself (it must be
    /// `relative`): the pointer coming onto it sets the control's icon
    /// moving. Its hover style changes nothing to see: it is there because a
    /// view draws again when the pointer comes onto or leaves an element
    /// with one, which starts the motion, also where the control's own fill
    /// follows the pointer in place (`hover_fills_in_place`).
    pub(in crate::frontend) fn icon_probe(&self, control: &SharedString) -> Stateful<Div> {
        let plays = self.nav.icon_motions.plays.clone();
        let control = control.clone();
        div()
            .id("icon-probe")
            .absolute()
            .inset_0()
            .hover(|style| style)
            // Where tests take hold of the control, under its own name.
            .when(self.options.test, |probe| {
                let anchors = self.nav.anchors.clone();
                let control = control.clone();
                probe.child(
                    canvas(
                        move |bounds, _, _| {
                            anchors.borrow_mut().insert(control.clone(), bounds);
                        },
                        |_, _, _, _| {},
                    )
                    .absolute()
                    .inset_0(),
                )
            })
            .on_hover(move |hovered, _, cx| {
                if *hovered
                    && !cx.reduce_motion()
                    && let Some(play) = plays.borrow_mut().get_mut(&control)
                {
                    play.plays += 1;
                    play.since = Some(Instant::now());
                    play.entered = false;
                }
            })
    }
}

#[cfg(test)]
mod tests {
    use super::{Motion, Pose, there_and_back};
    use std::time::{Duration, Instant};

    #[test]
    fn a_play_runs_once_whenever_its_icon_is_drawn_again() {
        let since = Instant::now();
        let at = |ms: u64| since + Duration::from_millis(ms);
        let motion = Motion::Spin(-60.);
        // Never set moving: at rest.
        assert_eq!(motion.played(None, at(0)), None);
        // Partway through, by the play's own clock.
        let t = motion.played(Some(since), at(210)).unwrap();
        assert!((t - 0.5).abs() < 1e-3, "{t}");
        // Drawn again after the play is over (another page and back, a
        // dialog opened again): at rest rather than playing anew.
        assert_eq!(motion.played(Some(since), since + motion.duration()), None);
        assert_eq!(motion.played(Some(since), at(60_000)), None);
        // Drawn a moment before the play's stamp: at its start.
        assert_eq!(motion.played(Some(at(5)), since), Some(0.));
    }

    fn at_rest(pose: Pose) -> bool {
        (pose.scale.0 - 1.).abs() < 1e-4
            && (pose.scale.1 - 1.).abs() < 1e-4
            && pose.turn.abs() < 1e-4
            && pose.shift.0.abs() < 1e-4
            && pose.shift.1.abs() < 1e-4
            && pose.alpha > 0.9999
    }

    const ALL: [Motion; 8] = [
        Motion::Spin(-60.),
        Motion::Spin(360.),
        Motion::Swing(-18.),
        Motion::Nudge(2., 0.),
        Motion::Nudge(1.5, -1.5),
        Motion::Pop,
        Motion::Blink,
        Motion::Enter,
    ];

    #[test]
    fn every_motion_ends_on_the_icon_at_rest() {
        for motion in ALL {
            assert_eq!(motion.pose(1.), Pose::REST, "{motion:?}");
            assert_eq!(motion.pose(1.5), Pose::REST, "{motion:?}");
            assert!(motion.duration().as_millis() <= 700, "{motion:?}");
            // Close to rest just before the end: nothing jumps on the last frame.
            let last = motion.pose(0.995);
            assert!((last.scale.0 - 1.).abs() < 0.02, "{motion:?}");
            assert!((last.scale.1 - 1.).abs() < 0.02, "{motion:?}");
            assert!(last.turn.abs() < 0.03, "{motion:?}");
            assert!(
                last.shift.0.abs() < 0.1 && last.shift.1.abs() < 0.1,
                "{motion:?}"
            );
            assert!(last.alpha > 0.99, "{motion:?}");
        }
    }

    #[test]
    fn motions_that_go_and_return_start_at_rest_too() {
        assert!(there_and_back(0.).abs() < 1e-5);
        assert!(there_and_back(0.2) > 0.9);
        for motion in [
            Motion::Swing(-18.),
            Motion::Nudge(2., 0.),
            Motion::Pop,
            Motion::Blink,
        ] {
            assert!(at_rest(motion.pose(0.)), "{motion:?}");
        }
        // A nudge goes where it points and no further.
        let far = (0..=100)
            .map(|step| Motion::Nudge(2., -1.).pose(step as f32 / 100.).shift)
            .fold((0f32, 0f32), |far, at| (far.0.max(at.0), far.1.min(at.1)));
        assert!(far.0 > 1.9 && far.0 <= 2.);
        assert!(far.1 < -0.95 && far.1 >= -1.);
    }

    #[test]
    fn a_spin_starts_on_a_symmetry_of_the_icon_and_turns_one_way() {
        // The gear turns clockwise through a sixth of a turn.
        let start = Motion::Spin(-60.).pose(0.).turn;
        assert!((start + std::f32::consts::FRAC_PI_3).abs() < 1e-4);
        let mut last = start;
        for step in 1..=100 {
            let turn = Motion::Spin(-60.).pose(step as f32 / 100.).turn;
            assert!(turn >= last - 1e-4);
            last = turn;
        }
        assert!(Motion::Spin(360.).pose(0.).turn > 6.2);
    }

    #[test]
    fn icons_get_the_motion_their_shape_asks_for() {
        assert_eq!(Motion::of("SettingsIcon"), Motion::Spin(-60.));
        assert_eq!(Motion::of("CrosshairIcon"), Motion::Spin(90.));
        assert_eq!(Motion::of("RestartIcon"), Motion::of("RefreshIcon"));
        assert_eq!(Motion::of("EyeOffIcon"), Motion::Blink);
        assert_eq!(Motion::of("UpdateIcon"), Motion::Nudge(0., 2.));
        assert_eq!(Motion::of("ProcessesIcon"), Motion::Pop);
        assert_eq!(Motion::of("NoSuchIcon"), Motion::Pop);
        // An icon coming in grows from small and faint.
        let coming = Motion::Enter.pose(0.);
        assert!(coming.scale.0 < 0.7 && coming.alpha < 0.1);
    }
}
