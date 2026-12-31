//! The tray's flyouts: the card that shows while the pointer rests on the
//! tray icon, the quick panel a right click opens, and the taskbar monitor's
//! panel a right click on the monitor opens (`monitor`). All use one window,
//! made ahead of time (when the pointer first reaches the tray icon, when
//! the main window goes to the tray, or when Argus starts there) and kept
//! hidden between uses: making a window costs far more than showing one
//! (a new renderer, swap chain and glyph atlas; in development builds the
//! shaders are compiled too), and a right click must answer at once. They
//! show the desktop's latest sample and recent history and act through the
//! desktop.
//!
//! A flyout is shown fully transparent at the height it last had, laid out,
//! fitted to its content beside the icon (`shell::Anchor`) if that changed,
//! and then faded in by its window's opacity; it fades out the same way and
//! is hidden. Without window motion it appears and goes at once.
//!
//! A card that follows the pointer along a monitor glides from beside one
//! reading to beside the next (`Glide`), and a card of another device fades
//! its content in on the way; without window motion it moves at once.
mod adjust;
mod detail;
mod monitor;

pub(in crate::frontend) use adjust::{AdjustAsk, inspect_adjusted};
pub(in crate::frontend) use detail::ApplicationList;

use super::monitors::{TaskbarPanel, TaskbarRow};
use super::pages::components::TaskbarChoice;
use super::units::{ByteUnit, ByteUnitExt, GIGA};
use super::*;
use crate::settings::TrayMenu;
use crate::shell::{Anchor, WindowHandle};
use crate::updater::UpdatePhase;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::frontend) enum Kind {
    Card,
    Panel,
    /// The taskbar monitor's panel.
    Monitor,
    /// The readings the taskbar monitor has no room for, while the pointer
    /// rests on the mark counting them (`cut`).
    Cut,
    /// A reading of the taskbar monitor, while the pointer rests on it
    /// (`detail`).
    Detail,
    /// The strip over the taskbar monitor while it is moved along the
    /// taskbar (`adjust`).
    Adjust,
}

impl Kind {
    fn width(self) -> f32 {
        match self {
            Kind::Card | Kind::Cut => 252.,
            Kind::Panel => 360.,
            Kind::Monitor => 380.,
            Kind::Detail => 320.,
            Kind::Adjust => 420.,
        }
    }
    /// The height before the content was first laid out.
    fn guess(self) -> f32 {
        match self {
            Kind::Card => 170.,
            Kind::Panel => 480.,
            Kind::Monitor => 560.,
            Kind::Cut => 120.,
            Kind::Detail => 440.,
            Kind::Adjust => 84.,
        }
    }
    fn index(self) -> usize {
        self as usize
    }
    /// A card, shown while the pointer rests on what it opened from and
    /// never active.
    fn card(self) -> bool {
        matches!(self, Kind::Card | Kind::Cut | Kind::Detail)
    }
    /// A card that resting on a monitor (the taskbar's or the desktop's)
    /// opened: it follows the pointer from one reading to another and stays
    /// while the pointer goes over to it.
    fn follows_pointer(self) -> bool {
        matches!(self, Kind::Cut | Kind::Detail)
    }
}

/// How many readings the taskbar monitor has no room for, as the card of
/// them is titled.
fn cut_title(count: usize) -> String {
    theme::counted("components.taskbar.cut.title", count as u64, &[])
}

/// A panel that closed this soon before the right button went down was
/// open when it went down: the press itself took the foreground from it,
/// and the click that follows must not open it again.
const PRESS_SLACK: Duration = Duration::from_millis(100);
/// Without a press (the menu key), a panel that closed this recently was
/// sent away by the request's own gesture.
const UNPRESSED_SLACK: Duration = Duration::from_millis(300);
/// A right click's press counts this long.
const PRESS_SPAN: Duration = Duration::from_secs(2);

/// Whether a panel was open when the right click asking for it began:
/// it shows, or it closed no earlier than just before the press (taking
/// the foreground from it, the press closed it first). `closed` is when it
/// last began to close, `press` when the right button last went down.
fn open_at_press(
    shown: bool,
    closed: Option<Instant>,
    press: Option<Instant>,
    now: Instant,
) -> bool {
    if shown {
        return true;
    }
    let Some(closed) = closed else {
        return false;
    };
    match press.filter(|press| now.saturating_duration_since(*press) < PRESS_SPAN) {
        Some(press) => closed + PRESS_SLACK >= press,
        None => now.saturating_duration_since(closed) < UNPRESSED_SLACK,
    }
}
/// How long after going to the tray the flyout window is made: after the
/// window's own fade, before the pointer can reach the icon.
const WARM_DELAY: Duration = Duration::from_millis(1500);
/// How far a flyout keeps from the taskbar and the work area's edges.
const GAP: f32 = 12.;
const FADE_IN: f32 = 0.167;
const FADE_OUT: f32 = 0.12;
/// How long a card takes to glide from one reading to another, seconds,
/// and how long a card of another device takes to fade its content in.
const GLIDE: f32 = 0.2;
const REFILL: f32 = 0.15;

/// A card on its way from beside one reading of a monitor to beside
/// another (`Flyout::switch`): it sets out from the place it had beside
/// `from` (as that place would be at the size it has now, which may change
/// on the way), `offset` from it when it was gliding already.
#[derive(Clone, Copy)]
struct Glide {
    from: Anchor,
    offset: [i32; 2],
    start: Instant,
}
/// The samples a curve shows.
const HISTORY: usize = 60;

/// One of the busiest processes.
#[derive(Clone)]
pub(in crate::frontend) struct Busy {
    name: String,
    cpu: f64,
    pid: Value,
    create_time: Value,
    image: Option<Arc<Image>>,
    glyph: Option<&'static str>,
}

impl PartialEq for Busy {
    fn eq(&self, other: &Self) -> bool {
        self.name == other.name
            && self.cpu.to_bits() == other.cpu.to_bits()
            && self.pid == other.pid
            && self.create_time == other.create_time
            && self.glyph == other.glyph
            && match (&self.image, &other.image) {
                (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                (None, None) => true,
                _ => false,
            }
    }
}

/// A resource tile: its figure, a secondary reading, and its recent
/// curve on a 0–1 scale.
#[derive(Clone, Default, PartialEq)]
pub(in crate::frontend) struct Tile {
    figure: String,
    detail: String,
    curve: Vec<f64>,
    /// The performance page's device for it.
    device: String,
}

/// What a flyout shows, taken from the desktop with each sample.
#[derive(Clone, Default, PartialEq)]
pub(in crate::frontend) struct Readings {
    cpu: f64,
    memory: f64,
    gpu: Option<f64>,
    npu: Option<f64>,
    has_npu: bool,
    received: String,
    sent: String,
    tiles: [Tile; 5],
    busiest: Vec<Busy>,
    update: Option<String>,
    paused: bool,
    version: String,
    /// A right click opens the menu rather than the panel (the card's hint).
    menu: bool,
    /// Whether the card shows the click and right-click hints.
    hints: bool,
    /// The readings the taskbar monitor has no room for (`Kind::Cut`).
    cut: Vec<TaskbarRow>,
    /// The reading of the taskbar monitor the pointer rests on
    /// (`Kind::Detail`).
    detail: Option<detail::Detail>,
    /// The taskbar monitor being moved (`Kind::Adjust`).
    adjust: Option<crate::shell::TaskbarAdjusted>,
}

/// What the flyouts can ask of the desktop.
#[derive(Clone)]
enum Ask {
    Open,
    Update,
    Pause,
    Settings,
    Quit,
    Device(String),
    Reveal(Value, Value),
    /// A control of the taskbar monitor's panel.
    Taskbar(TaskbarChoice),
    /// The history page.
    History,
    /// A card of Settings → Permissions, pointed out: the kernel sensors'
    /// or the privileged service's.
    Sensors(&'static str),
    /// A program's folder, the program chosen in it.
    Locate(String),
    /// The processes of an application, by their key
    /// (`model::AppKeys`), to be ended once confirmed; and its name.
    End(String, String),
}

impl Ask {
    /// Whether it opens a page of the main window: that page stays when
    /// the window comes back from the tray for it.
    fn opens_page(&self) -> bool {
        matches!(
            self,
            Self::Settings | Self::Device(_) | Self::Reveal(..) | Self::History | Self::Sensors(_)
        )
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Phase {
    /// Not on screen; the window waits for the next flyout.
    Hidden,
    /// Shown fully transparent until its content was laid out.
    Placing,
    Entering(Instant),
    Shown,
    Leaving(Instant),
}

/// The flyout window.
#[derive(Clone)]
pub(in crate::frontend) struct Open {
    window: AnyWindowHandle,
    flyout: Entity<Flyout>,
}

/// A flyout asked for while its window was still being made: shown once the
/// window is there, unless closed first.
struct PendingShow {
    kind: Kind,
    anchor: Anchor,
    readings: Readings,
    requested: Instant,
}

/// The desktop's flyout window, once made.
#[derive(Default)]
pub(in crate::frontend) struct Flyouts {
    open: Option<Open>,
    /// The window is being made: GPUI opens windows from a task.
    opening: bool,
    /// The latest flyout asked for while `opening`.
    pending: Option<PendingShow>,
    /// The window is to be made once the interface is idle.
    warming: bool,
    /// Where the pointer is gets looked at, for a card that resting on a
    /// monitor opened (`Desktop::watch_monitor_card`).
    watching: bool,
}

pub(in crate::frontend) struct Flyout {
    /// What shows, or showed last.
    kind: Kind,
    anchor: Anchor,
    readings: Readings,
    /// What the taskbar monitor's panel shows, and the device each of its
    /// kinds shows the options of.
    monitor: TaskbarPanel,
    tabs: HashMap<&'static str, Option<String>>,
    /// A kind of reading or a reading of the taskbar monitor's panel being
    /// dragged to another place.
    order: super::reorder::Reorder,
    desktop: WeakEntity<Desktop>,
    desktop_window: AnyWindowHandle,
    host: Host,
    hwnd: WindowHandle,
    phase: Phase,
    /// Which flyout last began to close, and when.
    closed: Option<(Kind, Instant)>,
    fade: bool,
    /// Take the foreground when shown (not in tests: they must not touch
    /// the desktop's focus).
    activate: bool,
    /// Shown without taking activation: the card, and a quick panel opened from
    /// the hidden icons flyout, which closes when it is no longer active.
    passive: bool,
    /// The content's height as last laid out, logical pixels.
    measured: Rc<Cell<f32>>,
    /// The height the window was last given.
    placed: f32,
    /// Each kind's height as last laid out: a flyout opens at it, so it
    /// usually needs no second placement.
    heights: [Option<f32>; 6],
    /// The list of the card of readings left out, where it is taller than
    /// the card has room for (`cut_card`); from the top each time it opens.
    cut_scroll: ScrollHandle,
    /// The styles and readings of the taskbar monitor's panel, where the
    /// panel is taller than the work area has room for (`monitor_panel`);
    /// from the top each time it opens.
    panel_scroll: ScrollHandle,
    /// A card gliding to the reading the pointer moved to, and when a card
    /// of another device began to fade its content in.
    glide: Option<Glide>,
    refill: Option<Instant>,
    /// The application of a reading's card whose menu is open, by its
    /// processes' key; and where each application's row lies, for its menu.
    detail_menu: Option<String>,
    detail_rows: Rc<RefCell<HashMap<String, Bounds<Pixels>>>>,
    /// Whether the strip over the taskbar monitor being moved, as it goes,
    /// keeps the place (done) or goes back (cancelled); unsaid, it keeps it.
    adjust_keep: Option<bool>,
    /// The taskbar whose taking the foreground leaves the strip over the
    /// monitor being moved open (`watch_adjust`), once watched.
    adjust_watch: Option<isize>,
    /// Laid out off screen once after the window was made, so the first
    /// panel finds its text shaped, its glyphs drawn and its height known.
    priming: bool,
    focus: FocusHandle,
    _activation: Subscription,
    /// When the flyout was asked for, frames drawn while it faded in, and
    /// whether to report its timings (test instances, `tray-flyout` events).
    requested: Instant,
    frames: u32,
    trace: bool,
}

/// Reports how long a flyout took to reach `phase` since it was asked for.
fn trace(trace: bool, kind: Kind, phase: &str, requested: Instant, frames: u32) {
    if trace {
        println!(
            "{}",
            json!({"event":"tray-flyout","kind":format!("{kind:?}"),"phase":phase,"ms":requested.elapsed().as_secs_f64()*1000.,"frames":frames})
        );
    }
}

impl Flyout {
    fn new(
        desktop: WeakEntity<Desktop>,
        desktop_window: AnyWindowHandle,
        host: Host,
        activate: bool,
        trace: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let hwnd = crate::shell::flyout::install(window);
        // A panel goes when another window takes the foreground.
        let activation = cx.observe_window_activation(window, |this: &mut Self, window, cx| {
            if !this.kind.card()
                && this.activate
                && !this.passive
                && !window.is_window_active()
                && matches!(this.phase, Phase::Entering(_) | Phase::Shown)
                // The strip over the monitor being moved closes on a change
                // of the foreground window instead (`watch_adjust`).
                && this.kind != Kind::Adjust
            {
                this.close(window, cx);
            }
        });
        Self {
            kind: Kind::Card,
            anchor: Anchor {
                icon: [0; 4],
                work: [0; 4],
                monitor: [0; 4],
                scale: 1.,
                overflow: None,
                aside: None,
            },
            readings: Readings::default(),
            monitor: TaskbarPanel::default(),
            tabs: HashMap::new(),
            order: Default::default(),
            desktop,
            desktop_window,
            host,
            hwnd,
            phase: Phase::Hidden,
            closed: None,
            fade: false,
            activate,
            passive: true,
            measured: Rc::new(Cell::new(0.)),
            placed: 0.,
            heights: [None; 6],
            cut_scroll: ScrollHandle::new(),
            panel_scroll: ScrollHandle::new(),
            glide: None,
            refill: None,
            detail_menu: None,
            detail_rows: Rc::default(),
            adjust_keep: None,
            adjust_watch: None,
            priming: false,
            focus: cx.focus_handle(),
            _activation: activation,
            requested: Instant::now(),
            frames: 0,
            trace,
        }
    }

    /// Whether a flyout of `kind` is on screen (or on its way).
    fn showing(&self, kind: Option<Kind>) -> bool {
        !self.priming
            && matches!(
                self.phase,
                Phase::Placing | Phase::Entering(_) | Phase::Shown
            )
            && kind.is_none_or(|kind| kind == self.kind)
    }

    /// Lays the panel out once, transparent and off screen, then hides it.
    fn prime(&mut self, readings: Readings, window: &mut Window, cx: &mut Context<Self>) {
        self.kind = Kind::Panel;
        self.readings = readings;
        self.requested = Instant::now();
        self.priming = true;
        self.phase = Phase::Placing;
        crate::shell::flyout::set_alpha(self.hwnd, Some(0));
        self.place(Kind::Panel.guess(), window, cx);
        cx.notify();
    }

    /// Shows the flyout `kind` beside the icon: transparent at the height
    /// it last had, until its content was laid out (`settle`).
    fn show(
        &mut self,
        kind: Kind,
        anchor: Anchor,
        readings: Readings,
        requested: Instant,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Another flyout in place of the strip over the monitor being moved.
        if kind != Kind::Adjust {
            self.leave_adjust(cx);
        }
        self.kind = kind;
        self.anchor = anchor;
        self.readings = readings;
        self.requested = requested;
        self.priming = false;
        self.cut_scroll = ScrollHandle::new();
        self.panel_scroll = ScrollHandle::new();
        self.detail_menu = None;
        self.detail_rows.borrow_mut().clear();
        self.passive = kind.card() || anchor.overflow.is_some();
        crate::shell::set_card_open(kind == Kind::Card);
        crate::shell::flyout::set_passive(self.passive);
        self.frames = 0;
        self.fade = crate::window_motion::enabled() && crate::shell::animations_enabled();
        self.phase = Phase::Placing;
        self.glide = None;
        self.refill = None;
        crate::shell::flyout::set_alpha(self.hwnd, Some(0));
        let height = self.heights[kind.index()].unwrap_or(kind.guess());
        self.place(height, window, cx);
        cx.notify();
    }

    /// Shows `kind` in place of the monitor's card that shows, beside what
    /// the pointer rests on now. With window motion the card glides there
    /// from where it is (`Glide`), and a card of another device fades its
    /// content in on the way; without, it moves at once.
    fn switch(
        &mut self,
        kind: Kind,
        anchor: Anchor,
        readings: Readings,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.kind == kind && self.anchor == anchor && self.readings == readings {
            return;
        }
        if self.kind != kind
            || self.readings.detail.as_ref().map(|d| &d.reading)
                != readings.detail.as_ref().map(|d| &d.reading)
        {
            self.detail_menu = None;
        }
        if self.kind != kind {
            self.cut_scroll = ScrollHandle::new();
        }
        let card = |kind: Kind, readings: &Readings| {
            (kind, readings.detail.as_ref().map(detail::Detail::card))
        };
        let other = card(self.kind, &self.readings) != card(kind, &readings);
        let seen = self.fade && matches!(self.phase, Phase::Entering(_) | Phase::Shown);
        if seen && self.anchor != anchor {
            self.glide = Some(self.setting_out(window));
        }
        if seen && other {
            self.refill = Some(Instant::now());
        }
        self.kind = kind;
        self.anchor = anchor;
        self.readings = readings;
        let height = self.heights[kind.index()].unwrap_or(kind.guess());
        self.place(height, window, cx);
        cx.notify();
    }

    /// Where the card sets out from as it leaves the place beside its
    /// anchor for another: that place, and how far off it the card is now
    /// (on its way there still, or not yet settled).
    fn setting_out(&self, window: &Window) -> Glide {
        let [x, y, right, bottom] = crate::shell::flyout::rect(self.hwnd);
        let gap = (GAP * window.scale_factor()).round() as i32;
        let (rest_x, rest_y) = self.anchor.place(right - x, bottom - y, gap);
        Glide {
            from: self.anchor,
            offset: [x - rest_x, y - rest_y],
            start: Instant::now(),
        }
    }

    /// Where the card, `width` × `tall` physical pixels, goes now: beside
    /// its anchor, or on its way there (`glide`); and whether it is there.
    fn position(&self, width: i32, tall: i32, gap: i32) -> ((i32, i32), bool) {
        let rest = self.anchor.place(width, tall, gap);
        let Some(glide) = &self.glide else {
            return (rest, true);
        };
        let t = (glide.start.elapsed().as_secs_f32() / GLIDE).min(1.);
        let (x, y) = glide.from.place(width, tall, gap);
        let from = (x + glide.offset[0], y + glide.offset[1]);
        let eased = theme::ease_move(t);
        let between = |a: i32, b: i32| a + ((b - a) as f32 * eased).round() as i32;
        let at = (between(from.0, rest.0), between(from.1, rest.1));
        (at, t >= 1.)
    }

    /// Gives the window `height` logical pixels beside the icon, or where
    /// it has glided to on its way there, and shows it.
    fn place(&mut self, height: f32, window: &mut Window, cx: &mut Context<Self>) {
        let scale = window.scale_factor();
        let width = (self.kind.width() * scale).round() as i32;
        let tall = (height * scale).round() as i32;
        let (x, y) = if self.priming {
            (-32000, -32000)
        } else {
            self.position(width, tall, (GAP * scale).round() as i32).0
        };
        crate::shell::flyout::place(self.hwnd, x, y, width, tall);
        self.placed = height;
        // Moving it reported the new size while the window was busy here.
        window.bounds_changed(cx);
        window.refresh();
    }

    /// Moves a gliding card on a step; true while it is on its way.
    fn step_glide(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.glide.is_none() {
            return false;
        }
        let scale = window.scale_factor();
        let width = (self.kind.width() * scale).round() as i32;
        let tall = (self.placed * scale).round() as i32;
        let ((x, y), there) = self.position(width, tall, (GAP * scale).round() as i32);
        crate::shell::flyout::move_to(self.hwnd, x, y);
        if there {
            self.glide = None;
            // Its moves were reported while the window was busy drawing.
            window.defer(cx, |window, cx| window.bounds_changed(cx));
        }
        !there
    }

    /// How much of a card's content shows while a card of another device
    /// fades it in (`switch`): 0–1, none once it shows in full.
    fn refilled(&self) -> Option<f32> {
        let t = self.refill?.elapsed().as_secs_f32() / REFILL;
        (t < 1.).then(|| theme::ease_out(t))
    }

    /// The content was laid out: fit the window to it, then fade in.
    fn settle(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let measured = self.measured.get();
        if measured <= 0. || self.phase == Phase::Hidden {
            return;
        }
        self.heights[self.kind.index()] = Some(measured);
        if state::measurement_changed(px(self.placed), px(measured), window.scale_factor()) {
            // Laid out again at the new size before it shows.
            self.place(measured, window, cx);
            return;
        }
        if self.priming {
            self.priming = false;
            trace(self.trace, self.kind, "primed", self.requested, self.frames);
            self.hide(window, cx);
            return;
        }
        if self.phase == Phase::Placing {
            trace(
                self.trace,
                self.kind,
                "visible",
                self.requested,
                self.frames,
            );
            if self.fade {
                self.phase = Phase::Entering(Instant::now());
            } else {
                crate::shell::flyout::set_alpha(self.hwnd, None);
                self.phase = Phase::Shown;
            }
            if self.activate && !self.kind.card() {
                if self.passive {
                    // Opened from the hidden icons flyout: that stays active
                    // (it closes otherwise), and a window taking the foreground
                    // from it closes this panel too.
                    let opener = self.anchor.overflow.map_or(0, |overflow| overflow.window);
                    crate::shell::flyout::dismiss_on_foreground(Some((self.hwnd, opener)));
                } else {
                    crate::shell::flyout::activate(self.hwnd);
                    self.focus.focus(window, cx);
                }
            }
            window.refresh();
        }
    }

    /// Fades out and hides the window.
    pub(in crate::frontend) fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // A drag the panel had begun ends with it, arranging nothing.
        self.order.drop_lift();
        self.leave_adjust(cx);
        if matches!(
            self.phase,
            Phase::Placing | Phase::Entering(_) | Phase::Shown
        ) && !self.priming
        {
            self.closed = Some((self.kind, Instant::now()));
        }
        match self.phase {
            Phase::Hidden | Phase::Leaving(_) => {}
            Phase::Entering(_) | Phase::Shown if self.fade => {
                self.phase = Phase::Leaving(Instant::now());
                window.refresh();
            }
            _ => self.hide(window, cx),
        }
    }

    /// Takes the window off screen, transparent for the next flyout.
    fn hide(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.phase = Phase::Hidden;
        self.glide = None;
        self.refill = None;
        crate::shell::set_card_open(false);
        crate::shell::flyout::dismiss_on_foreground(None);
        self.adjust_watch = None;
        crate::shell::flyout::set_alpha(self.hwnd, Some(0));
        let hwnd = self.hwnd;
        // Shown again before the deferred steps ran: without a fade, a right
        // click closes the card and opens the panel in the same window within
        // one frame. Hiding it then would leave the panel open but unseen.
        let this = cx.weak_entity();
        let entity = this.clone();
        let reshown = move |cx: &App| {
            this.upgrade()
                .is_some_and(|flyout| flyout.read(cx).phase != Phase::Hidden)
        };
        let reshown_closed = reshown.clone();
        // Hidden after this frame: the window is busy drawing now.
        window.defer(cx, move |window, cx| {
            if reshown(cx) {
                return;
            }
            if let Some(flyout) = entity.upgrade() {
                let previews = flyout.update(cx, |flyout, _| {
                    flyout.readings = Readings::default();
                    std::mem::take(&mut flyout.monitor).previews
                });
                let mut dropped = false;
                for image in previews.into_iter().flatten() {
                    let _ = window.drop_image(image);
                    dropped = true;
                }
                if dropped {
                    window.invalidate_render_cache();
                }
            }
            crate::shell::flyout::hide(hwnd);
            window.bounds_changed(cx);
        });
        let desktop = self.desktop.clone();
        cx.defer(move |cx| {
            if reshown_closed(cx) {
                return;
            }
            let _ = desktop.update(cx, |desktop, _| desktop.tray_closed());
        });
    }

    /// Steps the fade, a card's glide and its content fading in; true while
    /// any runs.
    fn step(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let fading = self.step_fade(window, cx);
        if self.phase == Phase::Hidden {
            return false;
        }
        let gliding = self.step_glide(window, cx);
        if self.refilled().is_none() {
            self.refill = None;
        }
        fading || gliding || self.refill.is_some()
    }

    /// Steps the fade in or out; true while it runs.
    fn step_fade(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        match self.phase {
            Phase::Entering(start) => {
                self.frames += 1;
                let t = (start.elapsed().as_secs_f32() / FADE_IN).min(1.);
                if t >= 1. {
                    crate::shell::flyout::set_alpha(self.hwnd, None);
                    self.phase = Phase::Shown;
                    trace(self.trace, self.kind, "shown", self.requested, self.frames);
                    return false;
                }
                crate::shell::flyout::set_alpha(
                    self.hwnd,
                    Some((theme::ease_out(t) * 255.).round() as u8),
                );
                true
            }
            Phase::Leaving(start) => {
                let t = (start.elapsed().as_secs_f32() / FADE_OUT).min(1.);
                if t >= 1. {
                    self.hide(window, cx);
                    return false;
                }
                crate::shell::flyout::set_alpha(
                    self.hwnd,
                    Some(((1. - theme::ease_in(t)) * 255.).round() as u8),
                );
                true
            }
            _ => false,
        }
    }

    fn set_readings(&mut self, readings: Readings, cx: &mut Context<Self>) {
        if self.readings == readings {
            return;
        }
        self.readings = readings;
        cx.notify();
    }

    /// What the taskbar monitor's panel shows; previews it no longer shows
    /// leave the window's atlas.
    fn set_monitor(&mut self, panel: TaskbarPanel, window: &mut Window, cx: &mut Context<Self>) {
        if panel == self.monitor {
            return;
        }
        let old = std::mem::replace(&mut self.monitor, panel);
        let mut dropped = false;
        for image in old.previews.into_iter().flatten() {
            let kept = self
                .monitor
                .previews
                .iter()
                .flatten()
                .any(|new| Arc::ptr_eq(new, &image));
            if !kept {
                let _ = window.drop_image(image);
                dropped = true;
            }
        }
        if dropped {
            window.invalidate_render_cache();
        }
        cx.notify();
    }

    /// Carries out `ask` through the desktop, in its own window. The
    /// taskbar monitor's panel stays open while its style and readings
    /// change.
    fn ask(&mut self, ask: Ask, window: &mut Window, cx: &mut Context<Self>) {
        if let Ask::Taskbar(choice) = ask {
            // Another display takes the monitor away from under the panel.
            let closes = matches!(
                choice,
                TaskbarChoice::Settings | TaskbarChoice::Hide | TaskbarChoice::Display(_)
            );
            let desktop = self.desktop.clone();
            let handle = self.desktop_window;
            cx.defer(move |cx| {
                let _ = handle.update(cx, |_, window, cx| {
                    let _ = desktop
                        .update(cx, |desktop, cx| desktop.taskbar_choice(choice, window, cx));
                });
            });
            if closes {
                self.close(window, cx);
            }
            return;
        }
        let host = self.host.clone();
        // A program's folder opens in Explorer, leaving the window as it is.
        let shows = !matches!(ask, Ask::Pause | Ask::Quit | Ask::Locate(_));
        let closes = !matches!(ask, Ask::Pause | Ask::Quit);
        if ask.opens_page() {
            crate::shell::show_main_at_page(&host);
        } else if shows {
            crate::shell::show_main(&host);
        }
        match &ask {
            Ask::Quit => host.exit(0),
            Ask::Update => host.emit(crate::native_runtime::HostEvent::ShowUpdate),
            Ask::Pause => self.readings.paused = !self.readings.paused,
            _ => {}
        }
        let desktop = self.desktop.clone();
        let handle = self.desktop_window;
        cx.defer(move |cx| {
            let _ = handle.update(cx, |_, window, cx| {
                let _ = desktop.update(cx, |desktop, cx| match ask {
                    Ask::Pause => desktop.act(FrontendAction::Pause, window, cx),
                    Ask::Settings => desktop.open_components("tray", window, cx),
                    Ask::Device(device) => desktop.act(FrontendAction::Device(device), window, cx),
                    Ask::Reveal(pid, create_time) => desktop.reveal_process_payload(
                        json!({"pid": pid, "createTime": create_time}),
                        window,
                        cx,
                    ),
                    Ask::History => desktop.act(FrontendAction::Page(Page::History), window, cx),
                    Ask::Sensors(card) => desktop.locate_setting("privilege", card, window, cx),
                    Ask::Locate(path) => desktop.act(
                        FrontendAction::Invoke(crate::app_command::UiCommand::RevealInExplorer {
                            path,
                        }),
                        window,
                        cx,
                    ),
                    Ask::End(key, name) => desktop.end_application(&key, name, window, cx),
                    Ask::Open | Ask::Update | Ask::Quit | Ask::Taskbar(_) => {}
                });
            });
        });
        if closes {
            self.close(window, cx);
        } else {
            cx.notify();
        }
    }

    /// A row of a hover state and a click, named for screen readers.
    fn pressable(
        &self,
        id: impl Into<ElementId>,
        name: String,
        ask: Ask,
        hover: Hsla,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        div()
            .id(id)
            .role(Role::Button)
            .aria_label(name)
            .rounded(px(4.))
            .hover(move |s| s.bg(hover))
            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                this.ask(ask.clone(), window, cx)
            }))
    }

    fn icon_button(
        &self,
        id: &'static str,
        glyph: &str,
        name: String,
        ask: Ask,
        p: Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.pressable(id, name, ask, p.hover, cx)
            .size(px(32.))
            .flex()
            .items_center()
            .justify_center()
            .child(icon(glyph, p.ink).size(px(16.)))
            .into_any_element()
    }

    fn card(&self, p: Palette, window: &Window, cx: &App) -> Div {
        let r = &self.readings;
        // The names share one column as wide as the longest in this language
        // ("Memory", "Arbeitsspeicher"), never narrower than it was: in a
        // fixed width they broke between letters.
        let names = [
            label("common.resource.cpu"),
            label("common.resource.memory"),
            label("common.resource.gpu"),
            label("common.resource.network"),
        ];
        let size = theme::font(12.);
        thread_local! {
            static CARD_NAME_WIDTH: Cell<Option<(argus_core::i18n::Revision, u32, Pixels)>> =
                const { Cell::new(None) };
        }
        let key = (argus_core::i18n::revision(), f32::from(size).to_bits());
        let name_width = CARD_NAME_WIDTH.with(|slot| match slot.get() {
            Some((language, bits, width)) if language == key.0 && bits == key.1 => width,
            _ => {
                let width = names
                    .iter()
                    .map(|name| {
                        window
                            .text_system()
                            .layout_line(
                                name,
                                size,
                                &[theme::text_run(name, FontWeight::NORMAL, cx)],
                                None,
                            )
                            .width
                    })
                    .fold(px(40.), Pixels::max)
                    .ceil();
                slot.set(Some((key.0, key.1, width)));
                width
            }
        });
        let name = move |text: String| {
            div()
                .w(name_width)
                .flex_shrink_0()
                .whitespace_nowrap()
                .text_color(p.muted)
                .child(text)
        };
        let [cpu, memory, gpu_name, network] = names;
        let bar = |value: f64, color: Hsla| {
            div().h(px(4.)).rounded(px(2.)).bg(p.stroke_strong).child(
                div()
                    .h_full()
                    .w(relative((value / 100.).clamp(0., 1.) as f32))
                    .rounded(px(2.))
                    .bg(color),
            )
        };
        let row = |text: String, value: f64, color: Hsla| {
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .child(name(text))
                .child(div().flex_1().child(bar(value, color)))
                .child(
                    div()
                        .w(px(40.))
                        .text_right()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(format!("{}%", value.round())),
                )
        };
        let mut rows = vec![row(cpu, r.cpu, p.cpu), row(memory, r.memory, p.memory)];
        if let Some(gpu) = r.gpu {
            rows.push(row(gpu_name, gpu, p.gpu));
        }
        if r.has_npu {
            let title = label("common.resource.npu");
            if let Some(value) = r.npu {
                rows.push(row(title, value, p.npu));
            } else {
                rows.push(
                    div()
                        .flex()
                        .justify_between()
                        .child(name(title))
                        .child(label("format.missing")),
                );
            }
        }
        div()
            .p(px(12.))
            .flex()
            .flex_col()
            .text_size(theme::font(12.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .mb(px(12.))
                    .child(widgets::logo(16.))
                    .child(div().font_weight(FontWeight::SEMIBOLD).child("Argus"))
                    .when_some(r.update.clone(), |d, version| {
                        d.child(
                            div()
                                .ml_auto()
                                .flex()
                                .items_center()
                                .gap(px(5.))
                                .text_color(p.muted)
                                .child(div().size(px(6.)).rounded_full().bg(p.accent))
                                .child(tr!("components.card.update", version = version)),
                        )
                    }),
            )
            .child(div().flex().flex_col().gap(px(9.)).children(rows))
            .child(
                div()
                    .mt(px(9.))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(name(network))
                    .child(
                        div()
                            .flex_1()
                            .text_right()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(format!("↓ {}   ↑ {}", r.received, r.sent)),
                    ),
            )
            .when(r.hints, |card| {
                card.child(div().h(px(1.)).mx(px(-12.)).my(px(10.)).bg(p.stroke))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .text_color(p.muted)
                            .child(label("components.card.click"))
                            .child(label(if r.menu {
                                "components.card.rightMenu"
                            } else {
                                "components.card.rightPanel"
                            })),
                    )
            })
    }

    /// The readings the taskbar monitor has no room for, while the pointer
    /// rests on it: how many, each in its device's colour with its values
    /// as the monitor writes them, and where room is made. No taller than
    /// the work area has room for (`Anchor::tallest`): a longer list
    /// scrolls between the title and the hint.
    fn cut_card(&self, p: Palette, window: &Window) -> Div {
        let scale = window.scale_factor();
        let tallest = self.anchor.tallest((GAP * scale).round() as i32) as f32 / scale;
        let cut = &self.readings.cut;
        // A value too long to go beside its name goes on under it, to the
        // right: the name is not squeezed to make room for it.
        let rows = cut.iter().map(|row| {
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_x(px(12.))
                .child(
                    div()
                        .min_w_0()
                        .max_w_full()
                        .truncate()
                        .text_color(super::monitors::metric_color(row.metric, p))
                        .child(row.name.clone()),
                )
                .child(
                    div()
                        .ml_auto()
                        .flex_shrink_0()
                        .font_features(theme::tabular())
                        .child(row.value.clone()),
                )
        });
        div()
            .max_h(px(tallest))
            .px(px(12.))
            .pt(px(9.))
            .pb(px(10.))
            .flex()
            .flex_col()
            .text_size(theme::font(12.))
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(theme::font(12.5))
                    .child(cut_title(cut.len())),
            )
            .child(
                // Its scrollbar goes in the card's right padding, clear of
                // the values.
                div()
                    .id("tray-cut-list")
                    .relative()
                    .min_h_0()
                    .mt(px(6.))
                    .mr(px(-12.))
                    .pr(px(12.))
                    .overflow_y_scroll()
                    .track_scroll(&self.cut_scroll)
                    .child(scrollbar::scrollbar(
                        "tray-cut-scrollbar",
                        &self.cut_scroll,
                        p.dark,
                    ))
                    .child(div().flex().flex_col().gap(px(3.)).children(rows)),
            )
            .child(
                div()
                    .mt(px(7.))
                    .text_size(theme::font(11.5))
                    .text_color(p.muted)
                    .child(label("components.taskbar.cut.hint")),
            )
    }

    fn tile(
        &self,
        index: usize,
        glyph: &str,
        name: String,
        color: Hsla,
        p: Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let tile = self.readings.tiles[index].clone();
        // The capacity pair needs more space than a translated memory
        // label leaves in the heading. Pair it with the percentage instead.
        let memory = tile.device == "memory";
        let curve = tile.curve.clone();
        let line = color;
        let area = color.opacity(0.12);
        self.pressable(
            ("tray-tile", index),
            name.clone(),
            Ask::Device(tile.device.clone()),
            p.hover,
            cx,
        )
        .relative()
        .h(px(92.))
        .rounded(px(6.))
        .border_1()
        .border_color(p.stroke)
        .bg(p.layer_strong)
        .overflow_hidden()
        .child(
            canvas(
                |_, _, _| {},
                move |bounds, _, window, _| {
                    if curve.len() < 2 {
                        return;
                    }
                    let height = f32::from(bounds.size.height);
                    let width = f32::from(bounds.size.width);
                    let at = |index: usize, value: f64| {
                        point(
                            bounds.origin.x + px(width * index as f32 / (curve.len() - 1) as f32),
                            bounds.origin.y
                                + px(height - 1. - (height - 4.) * value.clamp(0., 1.) as f32),
                        )
                    };
                    let mut fill = PathBuilder::fill();
                    fill.move_to(point(bounds.origin.x, bounds.bottom()));
                    for (index, value) in curve.iter().enumerate() {
                        fill.line_to(at(index, *value));
                    }
                    fill.line_to(point(bounds.right(), bounds.bottom()));
                    fill.close();
                    if let Ok(path) = fill.build() {
                        window.paint_path(path, area);
                    }
                    let mut stroke = PathBuilder::stroke(px(1.5));
                    for (index, value) in curve.iter().enumerate() {
                        if index == 0 {
                            stroke.move_to(at(index, *value));
                        } else {
                            stroke.line_to(at(index, *value));
                        }
                    }
                    if let Ok(path) = stroke.build() {
                        window.paint_path(path, line);
                    }
                },
            )
            .absolute()
            .left_0()
            .right_0()
            .bottom_0()
            .h(px(30.)),
        )
        .child(
            div()
                .relative()
                .flex()
                .items_center()
                .gap(px(6.))
                .px(px(12.))
                .pt(px(10.))
                .text_size(theme::font(12.))
                .text_color(p.muted)
                .child(icon(glyph, color).size(px(14.)))
                .child(name)
                .when(!memory && !tile.detail.is_empty(), |row| {
                    row.child(div().ml_auto().truncate().child(tile.detail.clone()))
                }),
        )
        .child(
            div()
                .relative()
                .px(px(12.))
                .pt(px(2.))
                .flex()
                .items_center()
                .gap(px(4.))
                .child(
                    div()
                        .flex_shrink_0()
                        .text_size(theme::font(20.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(tile.figure),
                )
                .when(memory, |row| {
                    row.child(
                        div()
                            .ml_auto()
                            .truncate()
                            .text_size(theme::font(12.))
                            .text_color(p.muted)
                            .child(tile.detail),
                    )
                }),
        )
        .into_any_element()
    }

    fn panel(&self, p: Palette, cx: &mut Context<Self>) -> Div {
        let r = self.readings.clone();
        let header = div()
            .flex()
            .items_center()
            .gap(px(12.))
            .px(px(16.))
            .pt(px(14.))
            .pb(px(12.))
            .child(widgets::logo(28.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .text_size(theme::font(14.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Argus"),
                    )
                    .child(
                        div()
                            .text_size(theme::font(12.))
                            .text_color(p.muted)
                            .child(r.version.clone()),
                    ),
            );
        let update = r.update.clone().map(|version| {
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .mx(px(12.))
                .mb(px(12.))
                .pl(px(12.))
                .pr(px(10.))
                .py(px(10.))
                .rounded(px(6.))
                .bg(p.accent.opacity(0.1))
                .child(icon("DownloadIcon", p.accent).size(px(16.)))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(tr!("components.panel.update", version = version))
                        .child(
                            div()
                                .text_size(theme::font(12.))
                                .text_color(p.muted)
                                .child(label("components.panel.updateHint")),
                        ),
                )
                .child(
                    self.pressable(
                        "tray-update",
                        label("components.panel.install"),
                        Ask::Update,
                        p.hover,
                        cx,
                    )
                    .h(px(28.))
                    .px(px(12.))
                    .flex()
                    .items_center()
                    .border_1()
                    .border_color(p.stroke_strong)
                    .bg(p.control_face)
                    .child(label("components.panel.install")),
                )
        });
        let tiles = div()
            .grid()
            .grid_cols(2)
            .gap(px(8.))
            .px(px(12.))
            .child(self.tile(0, "CpuIcon", label("common.resource.cpu"), p.cpu, p, cx))
            .child(self.tile(
                1,
                "MemoryIcon",
                label("common.resource.memory"),
                p.memory,
                p,
                cx,
            ))
            .child(self.tile(2, "GpuIcon", label("common.resource.gpu"), p.gpu, p, cx))
            .child(self.tile(
                3,
                "NetworkIcon",
                label("common.resource.network"),
                p.network,
                p,
                cx,
            ));
        let rows = r
            .busiest
            .iter()
            .enumerate()
            .map(|(index, busy)| {
                self.pressable(
                    ("tray-process", index),
                    busy.name.clone(),
                    Ask::Reveal(busy.pid.clone(), busy.create_time.clone()),
                    p.hover,
                    cx,
                )
                .h(px(32.))
                .mx(px(4.))
                .px(px(10.))
                .flex()
                .items_center()
                .gap(px(10.))
                .child(match busy.image.clone() {
                    Some(image) => img(image).size(px(16.)).flex_shrink_0().into_any_element(),
                    None => icon(busy.glyph.unwrap_or("AppIcon"), p.muted)
                        .size(px(16.))
                        .flex_shrink_0()
                        .into_any_element(),
                })
                .child(div().flex_1().min_w_0().truncate().child(busy.name.clone()))
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(crate::regional::number!("{:.1}%", busy.cpu)),
                )
            })
            .collect::<Vec<_>>();
        let open = self
            .pressable(
                "tray-open",
                label("components.panel.open"),
                Ask::Open,
                p.accent.opacity(0.9),
                cx,
            )
            .h(px(32.))
            .px(px(14.))
            .flex()
            .items_center()
            .gap(px(8.))
            .bg(p.accent)
            .text_color(p.on_accent)
            .child(icon("AppIcon", p.on_accent).size(px(16.)))
            .child(label("components.panel.open"));
        let (pause_glyph, pause_name) = if r.paused {
            ("PlayIcon", label("shell.resume"))
        } else {
            ("PauseIcon", label("shell.pause"))
        };
        div()
            .flex()
            .flex_col()
            .child(header)
            .children(update)
            .child(tiles)
            .when(!r.tiles[4].device.is_empty(), |panel| {
                panel.child(div().pt(px(8.)).px(px(12.)).child(self.tile(
                    4,
                    "CpuIcon",
                    label("common.resource.npu"),
                    p.npu,
                    p,
                    cx,
                )))
            })
            .child(
                div()
                    .flex()
                    .justify_between()
                    .px(px(16.))
                    .pt(px(14.))
                    .pb(px(6.))
                    .text_size(theme::font(12.))
                    .text_color(p.muted)
                    .child(
                        div()
                            .font_weight(theme::LABEL_WEIGHT)
                            .child(label("components.panel.busiest")),
                    )
                    .child(label("common.resource.cpu")),
            )
            .child(div().flex().flex_col().pb(px(8.)).children(rows))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .px(px(12.))
                    .py(px(10.))
                    .border_t_1()
                    .border_color(p.stroke)
                    .bg(p.layer)
                    .child(open)
                    .child(div().flex_1())
                    .child(self.icon_button(
                        "tray-pause",
                        pause_glyph,
                        pause_name,
                        Ask::Pause,
                        p,
                        cx,
                    ))
                    .child(self.icon_button(
                        "tray-settings",
                        "SettingsIcon",
                        label("components.panel.settings"),
                        Ask::Settings,
                        p,
                        cx,
                    ))
                    .child(self.icon_button(
                        "tray-quit",
                        "SignOutIcon",
                        label("components.panel.quit"),
                        Ask::Quit,
                        p,
                        cx,
                    )),
            )
    }
}

impl Render for Flyout {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.phase == Phase::Hidden {
            return div().id("tray-flyout").size_full();
        }
        if self.step(window, cx) {
            window.request_animation_frame();
        }
        let p = Palette::current(cx);
        let measured = self.measured.clone();
        let owner = cx.entity().downgrade();
        let placing = self.phase == Phase::Placing;
        let content = match self.kind {
            Kind::Card => self.card(p, window, cx),
            Kind::Panel => self.panel(p, cx),
            Kind::Monitor => self.monitor_panel(p, window, cx),
            Kind::Cut => self.cut_card(p, window),
            Kind::Detail => self.detail_card(p, cx),
            Kind::Adjust => self.adjust_strip(p, cx),
        };
        let content = match self.refilled() {
            Some(shown) => content.opacity(shown),
            None => content,
        };
        let name = match self.kind {
            Kind::Monitor => label("components.taskbar.title"),
            Kind::Cut => cut_title(self.readings.cut.len()),
            Kind::Detail => self
                .readings
                .detail
                .as_ref()
                .map(detail::Detail::title)
                .unwrap_or_default(),
            Kind::Card | Kind::Panel => label("components.panel.label"),
            Kind::Adjust => label("components.taskbar.adjust.title"),
        };
        div()
            .id("tray-flyout")
            .role(Role::Dialog)
            .aria_label(name)
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if this.kind == Kind::Adjust && this.adjust_key(event, window, cx) {
                    return;
                }
                if event.keystroke.key == "escape" {
                    this.close(window, cx);
                }
            }))
            .size_full()
            .overflow_hidden()
            .bg(widgets::solid(p.flyout))
            .text_color(p.ink)
            .text_size(theme::font(13.))
            .line_height(theme::line_height())
            // A column: the content keeps its own height, which the window follows.
            .flex()
            .flex_col()
            .child(
                content.relative().flex_shrink_0().child(
                    canvas(
                        move |bounds, window, cx| {
                            let height = f32::from(bounds.size.height);
                            let before = measured.get();
                            let changed = state::measurement_changed(
                                px(before),
                                px(height),
                                window.scale_factor(),
                            );
                            if changed {
                                measured.set(height);
                            }
                            // Placing, every layout settles; shown, a change of height.
                            if changed || placing {
                                let owner = owner.clone();
                                window.defer(cx, move |window, cx| {
                                    let _ = owner.update(cx, |this, cx| this.settle(window, cx));
                                });
                            }
                        },
                        |_, _, _, _| {},
                    )
                    .absolute()
                    .inset_0(),
                ),
            )
    }
}

impl Desktop {
    pub(in crate::frontend) fn tray_test_state(&self, cx: &App) -> Value {
        let sampling_shown = self.host.get_window("main").is_some_and(|window| {
            window.hwnd().is_ok_and(|hwnd| {
                crate::shell::sampling_state(hwnd) == argus_app::sampler::WindowState::Shown
            })
        });
        let Some(open) = &self.tray.open else {
            return json!({"visible":false,"panel":false,"samplingShown":sampling_shown,"cutScrolls":false,"cutEnd":false,"monitorScrolls":false});
        };
        let flyout = open.flyout.read(cx);
        let detail = flyout
            .showing(Some(Kind::Detail))
            .then(|| flyout.readings.detail.as_ref().map(detail::Detail::inspect))
            .flatten();
        let rect = crate::shell::flyout::rect(flyout.hwnd);
        let [left, top, right, bottom] = flyout.anchor.work;
        let in_work = rect[0] >= left && rect[1] >= top && rect[2] <= right && rect[3] <= bottom;
        let cut_scrolls =
            flyout.showing(Some(Kind::Cut)) && f32::from(flyout.cut_scroll.max_offset().y) >= 0.5;
        let monitor_scrolls = flyout.showing(Some(Kind::Monitor))
            && f32::from(flyout.panel_scroll.max_offset().y) >= 0.5;
        // That list scrolled to its end: the column of its rows, after its
        // scrollbar, ends at the list's bottom, inside the window.
        let cut_end = flyout.showing(Some(Kind::Cut)) && {
            let list = &flyout.cut_scroll;
            let bottom = f32::from(list.bounds().bottom());
            let offset = f32::from(list.offset().y);
            let rows = list.children_count().checked_sub(1);
            rows.and_then(|rows| list.bounds_for_item(rows))
                .is_some_and(|rows| {
                    offset <= 0.5 - f32::from(list.max_offset().y)
                        && f32::from(rows.bottom()) + offset <= bottom + 0.5
                        && bottom <= flyout.placed + 0.5
                })
        };
        json!({
            "visible": crate::shell::flyout::visible(flyout.hwnd),
            "panel":flyout.showing(Some(Kind::Panel)),
            "monitor":flyout.showing(Some(Kind::Monitor)),
            "adjust":flyout.showing(Some(Kind::Adjust)),
            "card":flyout.showing(Some(Kind::Card)),
            "hints":flyout.showing(Some(Kind::Card)) && flyout.readings.hints,
            "cut":flyout.showing(Some(Kind::Cut)),
            "detail":detail,
            "detailMenu":flyout.detail_menu.is_some(),
            "animated":flyout.fade,
            // A card on its way from one reading to another, and its
            // place on screen now (physical pixels).
            "gliding":flyout.glide.is_some(),
            "rect":rect,
            // Wholly inside its display's work area, and whether the card
            // of the readings left out scrolls its list there, and has it
            // scrolled to its last reading; whether the taskbar monitor's
            // panel scrolls its styles and readings there.
            "inWork":in_work,
            "cutScrolls":cut_scrolls,
            "cutEnd":cut_end,
            "monitorScrolls":monitor_scrolls,
            "samplingShown":sampling_shown,
        })
    }

    /// What the flyouts show now. `full_panel` adds the four 60-sample curves
    /// and the three busiest processes that only the quick panel displays.
    fn tray_readings(&self, full_panel: bool, scale: f32) -> Readings {
        let menu = self.held.settings.tray_menu == TrayMenu::Menu;
        let hints = self.held.settings.tray_card_hints;
        let Some(snapshot) = self.snapshot.as_ref() else {
            return Readings {
                paused: self.paused,
                version: if full_panel {
                    format!("v{}", self.shown_version())
                } else {
                    String::new()
                },
                menu,
                hints,
                ..Default::default()
            };
        };
        let sys = &snapshot.system;
        let hw = &snapshot.hardware;
        let bits = self.prefs.get::<String>("netUnit", "bytes".into()) == "bits";
        let mem_total = (sys.mem_total as f64).max(1.);
        let mem_used = sys.mem_used as f64;
        let npu = argus_view_logic::monitor_projection::busiest_npu(hw);
        let gpu =
            hw.gpus.iter().fold(
                None::<&argus_core::hardware::GpuStats>,
                |busiest, g| match busiest {
                    Some(b) if g.util <= b.util => Some(b),
                    _ => Some(g),
                },
            );
        let received = hw.nics.iter().map(|n| n.rx as f64).sum::<f64>();
        let sent = hw.nics.iter().map(|n| n.tx as f64).sum::<f64>();
        let rate = |value: f64| {
            if value < 1. {
                theme::idle_rate(bits)
            } else {
                theme::network(value, bits)
            }
        };
        let rx_text = rate(received);
        let tx_text = rate(sent);
        let update = self
            .held
            .updates
            .get()
            .filter(|status| matches!(status.state, UpdatePhase::Ready | UpdatePhase::Available))
            .and_then(|status| status.version.clone());
        if !full_panel {
            return Readings {
                cpu: f64::from(sys.cpu),
                memory: mem_used / mem_total * 100.,
                gpu: gpu.map(|g| f64::from(g.util)),
                npu: npu.and_then(|n| n.util).map(f64::from),
                has_npu: npu.is_some(),
                received: rx_text,
                sent: tx_text,
                update,
                paused: self.paused,
                menu,
                hints,
                ..Default::default()
            };
        }
        let history = |key: &model::SeriesKey, scale: f64| -> Vec<f64> {
            self.charts
                .timeline
                .samples
                .get(key)
                .map(|samples| {
                    let skip = samples.len().saturating_sub(HISTORY);
                    samples
                        .iter()
                        .skip(skip)
                        .map(|(_, value)| value.unwrap_or(0.) / scale)
                        .collect()
                })
                .unwrap_or_default()
        };
        let mut network = history(&model::SeriesKey::TotalsNetwork, 1.);
        let network_top = network.iter().copied().fold(1., f64::max);
        for value in &mut network {
            *value /= network_top;
        }
        let units = ByteUnit::current();
        let gb = |bytes: f64| units.gigabytes(bytes);
        let tiles = [
            Tile {
                figure: format!("{}%", f64::from(sys.cpu).round()),
                detail: String::new(),
                curve: history(&model::SeriesKey::SystemCpu, 100.),
                device: "cpu".into(),
            },
            Tile {
                figure: format!("{}%", (mem_used / mem_total * 100.).round()),
                detail: format!(
                    "{} / {} {}",
                    gb(mem_used),
                    gb(mem_total),
                    units.symbol(GIGA)
                ),
                curve: history(&model::SeriesKey::SystemMemUsed, mem_total),
                device: "memory".into(),
            },
            Tile {
                figure: gpu
                    .map(|g| format!("{}%", f64::from(g.util).round()))
                    .unwrap_or_else(|| label("format.missing")),
                detail: String::new(),
                curve: history(&model::SeriesKey::TotalsGpu, 100.),
                device: gpu.map_or_else(|| "cpu".into(), |g| format!("gpu:{}", g.info.id)),
            },
            Tile {
                figure: format!("↓ {rx_text}"),
                detail: format!("↑ {tx_text}"),
                curve: network,
                device: format!(
                    "nic:{}",
                    hw.nics
                        .first()
                        .map(|n| n.info.id.as_str())
                        .unwrap_or_default()
                ),
            },
            Tile {
                figure: npu
                    .and_then(|n| n.util)
                    .map(|v| format!("{}%", v.round()))
                    .unwrap_or_else(|| label("format.missing")),
                detail: String::new(),
                curve: npu.map_or_else(Vec::new, |_| history(&model::SeriesKey::TotalsNpu, 100.)),
                device: npu.map(|n| format!("npu:{}", n.id)).unwrap_or_default(),
            },
        ];
        let mut top: [Option<&argus_core::ProcessRow>; 3] = [None; 3];
        for p in snapshot.processes.iter().filter(|p| p.pid > 0) {
            for slot in 0..top.len() {
                if top[slot].is_none_or(|cur| p.cpu.total_cmp(&cur.cpu).is_gt()) {
                    top.copy_within(slot..2, slot + 1);
                    top[slot] = Some(p);
                    break;
                }
            }
        }
        let busiest = top
            .into_iter()
            .flatten()
            .map(|p| {
                let picture = self.process_picture(p, 16. * scale);
                Busy {
                    name: p
                        .description
                        .as_deref()
                        .filter(|d| !d.trim().is_empty())
                        .unwrap_or(&p.name)
                        .to_owned(),
                    cpu: f64::from(p.cpu),
                    pid: json!(p.pid),
                    create_time: json!(p.create_time.0),
                    image: picture.id.and_then(|id| self.process_image(id)),
                    glyph: picture.glyph,
                }
            })
            .collect();
        Readings {
            cpu: f64::from(sys.cpu),
            memory: mem_used / mem_total * 100.,
            gpu: gpu.map(|g| f64::from(g.util)),
            npu: npu.and_then(|n| n.util).map(f64::from),
            has_npu: npu.is_some(),
            received: rx_text,
            sent: tx_text,
            tiles,
            busiest,
            update,
            paused: self.paused,
            version: format!("v{}", self.shown_version()),
            menu,
            hints,
            cut: Vec::new(),
            detail: None,
            adjust: None,
        }
    }

    /// Whether a flyout is used at all: the tray's hover card, the quick
    /// panel on a right click (both only while the icon shows), or the
    /// taskbar monitor's panel.
    fn tray_flyouts_used(&self) -> bool {
        let settings = &self.held.settings;
        (settings.tray_visible && (settings.tray_card || settings.tray_menu == TrayMenu::Panel))
            || settings.taskbar_monitor.enabled
    }

    /// Makes the flyout window, hidden, unless it exists: a flyout then only
    /// has to be shown.
    pub(in crate::frontend) fn warm_tray(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.tray.open.is_some() || self.tray.opening || !self.tray_flyouts_used() {
            return;
        }
        let started = Instant::now();
        let desktop = cx.entity().downgrade();
        let desktop_window = window.window_handle();
        let host = self.host.clone();
        let (activate, test) = (!self.options.test, self.options.test);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::centered(
                None,
                size(px(Kind::Panel.width()), px(Kind::Panel.guess())),
                cx,
            )),
            titlebar: None,
            focus: false,
            show: false,
            kind: WindowKind::PopUp,
            is_movable: false,
            is_resizable: false,
            is_minimizable: false,
            window_background: WindowBackgroundAppearance::Opaque,
            // The flyouts are seldom the active window (the card never is): their
            // fades keep the display's pace, as the main window does.
            inactive_frame_interval: None,
            ..Default::default()
        };
        // Made while Argus starts to the tray, the flyout may be the first
        // window to create a swap chain and, once shown, to present.
        let creating = crate::graphics_startup::hold();
        let opened = gpui_kit::open_window(options, cx, move |window, cx| {
            crate::graphics_startup::opened(creating, window);
            cx.new(|cx| Flyout::new(desktop, desktop_window, host, activate, test, window, cx))
        });
        self.tray.opening = true;
        cx.spawn_in(window, async move |this, cx| {
            let opened = opened.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.tray.opening = false;
                this.tray_window_opened(opened, started, test, window, cx);
            });
        })
        .detach();
    }

    /// Keeps the flyout window `warm_tray` asked for and shows the flyout
    /// asked for meanwhile, if any.
    fn tray_window_opened(
        &mut self,
        opened: anyhow::Result<(AnyWindowHandle, Entity<Flyout>)>,
        started: Instant,
        test: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let pending = self.tray.pending.take();
        let (flyout_window, flyout) = match opened {
            Ok(opened) => opened,
            Err(error) => {
                argus_core::diagnostics::warn(
                    "tray flyout creation",
                    argus_core::diagnostics::error_chain(error.as_ref()),
                );
                return;
            }
        };
        if test {
            println!(
                "{}",
                json!({"event":"tray-flyout","phase":"made","ms":started.elapsed().as_secs_f64()*1000.})
            );
        }
        let readings = self.tray_readings(true, window.scale_factor());
        let _ = flyout_window.update(cx, |_, window, cx| {
            flyout.update(cx, |flyout, cx| flyout.prime(readings, window, cx))
        });
        self.tray.open = Some(Open {
            window: flyout_window,
            flyout,
        });
        if let Some(PendingShow {
            kind,
            anchor,
            readings,
            requested,
        }) = pending
        {
            self.show_tray_since(kind, anchor, readings, requested, window, cx);
        }
    }

    /// The shell asks for the flyout window ahead of use: now when a flyout
    /// may be asked for in a moment, otherwise a little later, when the
    /// window has gone to the tray or Argus has just started there.
    pub(in crate::frontend) fn schedule_tray_warm(
        &mut self,
        soon: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.tray.open.is_some() {
            return;
        }
        if soon {
            self.warm_tray(window, cx);
            return;
        }
        if std::mem::replace(&mut self.tray.warming, true) {
            return;
        }
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(WARM_DELAY).await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.tray.warming = false;
                this.warm_tray(window, cx);
            });
        })
        .detach();
    }

    /// Gives the flyout window back, unless a flyout shows: Argus has been
    /// hidden long enough to return its memory (`memory.releaseHidden`).
    pub(in crate::frontend) fn release_tray(
        &mut self,
        mut window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        self.release_monitor_caches(window.as_deref_mut(), cx);
        if !crate::shell::flyout_open() {
            self.process.icons.borrow_mut().release_hidden(window, cx);
        }
        let Some(Open { window, flyout }) = self.tray.open.clone() else {
            return;
        };
        if flyout.read(cx).showing(None) {
            return;
        }
        self.tray.open = None;
        let _ = window.update(cx, |_, window, _| window.remove_window());
    }

    /// Shows the flyout `kind`, making its window first if need be.
    fn open_tray(
        &mut self,
        kind: Kind,
        anchor: Anchor,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let readings = match kind {
            Kind::Card => self.tray_readings(false, anchor.scale),
            Kind::Panel => self.tray_readings(true, anchor.scale),
            Kind::Monitor | Kind::Detail | Kind::Adjust => Readings::default(),
            Kind::Cut => self.cut_readings(),
        };
        self.show_tray(kind, anchor, readings, window, cx);
    }

    /// Shows the flyout `kind` with `readings`, making its window first if
    /// need be.
    fn show_tray(
        &mut self,
        kind: Kind,
        anchor: Anchor,
        readings: Readings,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.show_tray_since(kind, anchor, readings, Instant::now(), window, cx);
    }

    /// `show_tray` for a flyout asked for at `requested`.
    fn show_tray_since(
        &mut self,
        kind: Kind,
        anchor: Anchor,
        readings: Readings,
        requested: Instant,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.warm_tray(window, cx);
        let Some(Open { window, flyout }) = self.tray.open.clone() else {
            // A card does not take the place of a panel asked for, as it
            // would not of one shown.
            let panel_pending = self
                .tray
                .pending
                .as_ref()
                .is_some_and(|pending| !pending.kind.card());
            if self.tray.opening && !(kind.card() && panel_pending) {
                self.tray.pending = Some(PendingShow {
                    kind,
                    anchor,
                    readings,
                    requested,
                });
            }
            return;
        };
        let panel = (kind == Kind::Monitor).then(|| self.taskbar_panel(anchor.scale));
        let _ = window.update(cx, |_, window, cx| {
            flyout.update(cx, |flyout, cx| {
                if let Some(panel) = panel {
                    flyout.set_monitor(panel, window, cx);
                }
                flyout.show(kind, anchor, readings, requested, window, cx)
            })
        });
        crate::shell::set_flyout_open(true);
        // A fresh sample now; the sampler keeps the shown window's pace meanwhile.
        self.host
            .app()
            .sampler
            .send(crate::sampler::Control::Refresh);
    }

    /// Closes the flyout, if `kind` (or any) shows, with its fade.
    fn close_tray(&mut self, kind: Option<Kind>, cx: &mut App) {
        if self
            .tray
            .pending
            .as_ref()
            .is_some_and(|pending| kind.is_none_or(|kind| kind == pending.kind))
        {
            self.tray.pending = None;
        }
        if let Some(Open { window, flyout }) = self.tray.open.clone()
            && flyout.read(cx).showing(kind)
        {
            let _ = window.update(cx, |_, window, cx| {
                flyout.update(cx, |flyout, cx| flyout.close(window, cx))
            });
        }
    }

    /// The flyout has gone: the sampler slows down again.
    fn tray_closed(&mut self) {
        crate::shell::set_flyout_open(false);
    }

    /// The tray asks for the quick panel, or the taskbar monitor for its
    /// panel (`kind`): it closes when it was open as the right button went
    /// down, and opens otherwise, at once, however soon after it closed.
    pub(in crate::frontend) fn tray_flyout(
        &mut self,
        kind: Kind,
        anchor: crate::shell::Anchor,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // A panel asked for while the flyout's window is still being made
        // counts as shown, so that a second click takes it back.
        let pending = (self.tray.pending.as_ref()).is_some_and(|pending| pending.kind == kind);
        let (shown, closed) = self.tray.open.as_ref().map_or((pending, None), |open| {
            let flyout = open.flyout.read(cx);
            (
                flyout.showing(Some(kind)),
                flyout
                    .closed
                    .filter(|(closed, _)| *closed == kind)
                    .map(|(_, at)| at),
            )
        });
        if open_at_press(shown, closed, crate::shell::right_press(), Instant::now()) {
            if shown {
                self.close_tray(Some(kind), cx);
            }
            return;
        }
        self.open_tray(kind, anchor, window, cx);
    }

    /// Closes the quick panel or the taskbar monitor's, whichever is open.
    pub(in crate::frontend) fn close_tray_panel(&mut self, cx: &mut Context<Self>) {
        self.close_tray(Some(Kind::Panel), cx);
        self.close_tray(Some(Kind::Monitor), cx);
        // The strip over the monitor being moved, once a press on the
        // monitor gave the taskbar the foreground (`watch_adjust`).
        self.close_tray(Some(Kind::Adjust), cx);
    }

    /// The pointer rests on the tray icon, or left it.
    pub(in crate::frontend) fn tray_card(
        &mut self,
        open: bool,
        anchor: Option<crate::shell::Anchor>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !open {
            self.close_tray(Some(Kind::Card), cx);
            return;
        }
        // The panel, or the card already, shows.
        if self
            .tray
            .open
            .as_ref()
            .is_some_and(|open| open.flyout.read(cx).showing(None))
        {
            let card_showing = self
                .tray
                .open
                .as_ref()
                .is_some_and(|open| open.flyout.read(cx).showing(Some(Kind::Card)));
            crate::shell::set_card_open(card_showing);
            return;
        }
        let Some(anchor) = anchor else {
            crate::shell::set_card_open(false);
            return;
        };
        self.open_tray(Kind::Card, anchor, window, cx);
    }

    /// A test's drag in the taskbar monitor's panel (`taskbarPanelDrag`):
    /// pressed at the middle of one part the drag knows (list, part, item:
    /// `Flyout::item_bounds`), moved in eight steps to a fraction of
    /// another's height and let go, as a pointer would. False when either
    /// part is not drawn.
    pub(in crate::frontend) fn drag_in_taskbar_panel(
        &mut self,
        from: [&str; 3],
        to: [&str; 3],
        fraction: f32,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(open) = self.tray.open.clone() else {
            return false;
        };
        let flyout = open.flyout.read(cx);
        let (Some(from), Some(to)) = (
            flyout.item_bounds(from[0], from[1], from[2]),
            flyout.item_bounds(to[0], to[1], to[2]),
        ) else {
            return false;
        };
        let start = from.center();
        let end = point(to.center().x, to.top() + to.size.height * fraction);
        let moved = |position, pressed_button| {
            PlatformInput::MouseMove(MouseMoveEvent {
                position,
                pressed_button,
                ..Default::default()
            })
        };
        let mut inputs = vec![
            moved(start, None),
            PlatformInput::MouseDown(MouseDownEvent {
                position: start,
                button: MouseButton::Left,
                click_count: 1,
                ..Default::default()
            }),
        ];
        for step in 1..=8 {
            let t = step as f32 / 8.;
            inputs.push(moved(start + (end - start) * t, Some(MouseButton::Left)));
        }
        inputs.push(PlatformInput::MouseUp(MouseUpEvent {
            position: end,
            button: MouseButton::Left,
            click_count: 1,
            ..Default::default()
        }));
        let _ = open.window.update(cx, move |_, window, cx| {
            window.defer(cx, move |window, cx| {
                for input in inputs {
                    window.dispatch_event(input, cx);
                }
            });
            window.refresh();
        });
        true
    }

    /// A test's mouse wheel turned `lines` over the middle of the list of
    /// the card of readings left out (`taskbarCardWheel`), less than zero
    /// down. False when that card does not show.
    pub(in crate::frontend) fn wheel_in_cut_card(&mut self, lines: f32, cx: &mut App) -> bool {
        let Some(open) = self.tray.open.clone() else {
            return false;
        };
        let flyout = open.flyout.read(cx);
        if !flyout.showing(Some(Kind::Cut)) {
            return false;
        }
        let event = ScrollEvent {
            position: flyout.cut_scroll.bounds().center(),
            delta: ScrollDelta::Lines(point(0., lines)),
            modifiers: Modifiers::default(),
            touch_phase: TouchPhase::Moved,
            source: ScrollSource::Pointer,
        };
        let _ = open.window.update(cx, move |_, window, cx| {
            window.defer(cx, move |window, cx| {
                window.dispatch_event(PlatformInput::Scroll(event), cx);
            });
            window.refresh();
        });
        true
    }

    /// A new sample, an update or a pause: a flyout that shows follows.
    pub(in crate::frontend) fn refresh_tray(&mut self, cx: &mut Context<Self>) {
        let Some(open) = self.tray.open.clone() else {
            return;
        };
        let flyout = open.flyout.read(cx);
        if !flyout.showing(None) {
            return;
        }
        if flyout.kind == Kind::Monitor {
            let panel = self.taskbar_panel(flyout.anchor.scale);
            let _ = open.window.update(cx, |_, window, cx| {
                open.flyout
                    .update(cx, |flyout, cx| flyout.set_monitor(panel, window, cx))
            });
            return;
        }
        let kind = flyout.kind;
        // The strip over the monitor being moved follows the monitor alone
        // (`taskbar_adjusted`).
        if kind == Kind::Adjust {
            return;
        }
        // A reading's list holds still while one of its menus is open.
        if kind == Kind::Detail && flyout.detail_menu.is_some() {
            return;
        }
        let reading = flyout
            .readings
            .detail
            .as_ref()
            .map(|detail| detail.reading.clone());
        let readings = match kind {
            Kind::Cut => self.cut_readings(),
            Kind::Detail => match reading
                .and_then(|reading| self.reading_detail(&reading, flyout.anchor.scale))
            {
                Some(detail) => Readings {
                    detail: Some(detail),
                    ..Readings::default()
                },
                None => {
                    self.close_tray(Some(Kind::Detail), cx);
                    return;
                }
            },
            kind => self.tray_readings(kind == Kind::Panel, flyout.anchor.scale),
        };
        // Room for every reading again: the card of those without goes.
        if kind == Kind::Cut && readings.cut.is_empty() {
            self.close_tray(Some(Kind::Cut), cx);
            return;
        }
        open.flyout
            .update(cx, |flyout, cx| flyout.set_readings(readings, cx));
    }

    /// What the card of the readings the taskbar monitor has no room for
    /// lists: their names and latest values, in the monitor's order.
    fn cut_readings(&self) -> Readings {
        Readings {
            cut: self.taskbar_cut_rows(),
            ..Readings::default()
        }
    }

    /// The pointer rests on the taskbar monitor (`open`, what it rests on
    /// in `shell::taskbar_hovered`), or it clicked there or the monitor went:
    /// the card of what it rests on opens or takes the place of the one that
    /// shows (`open_monitor_card`), or goes.
    pub(in crate::frontend) fn taskbar_card(
        &mut self,
        open: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !open {
            if self
                .tray
                .open
                .as_ref()
                .is_some_and(|open| open.flyout.read(cx).anchor.aside.is_none())
            {
                self.close_tray(Some(Kind::Cut), cx);
                self.close_tray(Some(Kind::Detail), cx);
            }
            return;
        }
        if let Some((target, anchor)) = crate::shell::taskbar_hovered() {
            self.open_monitor_card(target, anchor, window, cx);
        }
    }

    /// A test's pointer resting on `target` of the taskbar monitor
    /// (`taskbarCard`): the card of its block opens beside the block, or
    /// beside the monitor when it has no room.
    pub(in crate::frontend) fn rest_on_taskbar(
        &mut self,
        target: crate::shell::TaskbarTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some((target, anchor)) = crate::shell::rest_on_test_taskbar(target) {
            self.open_monitor_card(target, anchor, window, cx);
        }
    }

    /// The pointer rests on a group of the desktop monitor (`open`, what it
    /// rests on in `shell::desk_hovered`), or pressed there: the card of the
    /// group's device opens beside the monitor or takes the place of the one
    /// that shows (`open_monitor_card`), or goes.
    pub(in crate::frontend) fn desk_card(
        &mut self,
        open: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !open {
            self.close_tray(Some(Kind::Detail), cx);
            return;
        }
        if let Some((reading, anchor)) = crate::shell::desk_hovered() {
            let target = crate::shell::TaskbarTarget::Reading(reading);
            self.open_monitor_card(target, anchor, window, cx);
        }
    }

    /// A test's pointer resting on the desktop monitor's group whose first
    /// reading is `reading` (`desktopCard`): its card opens beside the
    /// monitor. False while the monitor does not show the group.
    pub(in crate::frontend) fn rest_on_desk(
        &mut self,
        reading: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(anchor) = crate::shell::desk_spot(&reading) else {
            return false;
        };
        let target = crate::shell::TaskbarTarget::Reading(reading);
        self.open_monitor_card(target, anchor, window, cx);
        true
    }

    /// The card of `target` of a monitor beside `anchor`: a reading's
    /// (`Kind::Detail`), or, for the taskbar monitor's mark, the readings it
    /// has no room for (`Kind::Cut`). It takes the place of a card of a
    /// monitor that shows, at once; another flyout keeps its place. Resting
    /// where no card opens (a battery's charge, a monitor whose cards are
    /// turned off) sends the one there away.
    fn open_monitor_card(
        &mut self,
        target: crate::shell::TaskbarTarget,
        anchor: Anchor,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let settings = &self.held.settings;
        // Only the desktop monitor's cards open beside its window.
        let wanted = match anchor.aside {
            Some(_) => settings.desktop_monitor.card,
            None => settings.taskbar_monitor.card,
        };
        let card = match target {
            _ if !wanted => None,
            crate::shell::TaskbarTarget::More => Some(self.cut_readings())
                .filter(|readings| !readings.cut.is_empty())
                .map(|readings| (Kind::Cut, readings)),
            crate::shell::TaskbarTarget::Reading(key) => {
                self.reading_detail(&key, anchor.scale).map(|detail| {
                    let readings = Readings {
                        detail: Some(detail),
                        ..Readings::default()
                    };
                    (Kind::Detail, readings)
                })
            }
        };
        let shown = self.tray.open.clone().and_then(|open| {
            let flyout = open.flyout.read(cx);
            flyout.showing(None).then_some((open, flyout.kind))
        });
        let Some((kind, readings)) = card else {
            self.close_tray(Some(Kind::Cut), cx);
            self.close_tray(Some(Kind::Detail), cx);
            return;
        };
        match shown {
            Some((open, shown)) if shown.follows_pointer() => {
                let _ = open.window.update(cx, |_, window, cx| {
                    open.flyout.update(cx, |flyout, cx| {
                        flyout.switch(kind, anchor, readings, window, cx)
                    })
                });
            }
            Some(_) => return,
            None => self.show_tray(kind, anchor, readings, window, cx),
        }
        self.watch_monitor_card(window, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::open_at_press;
    use std::time::{Duration, Instant};

    #[test]
    fn a_right_click_closes_only_a_panel_open_as_it_began() {
        let now = Instant::now() + Duration::from_secs(10);
        let ms = |ms: u64| Duration::from_millis(ms);
        // Open: the click closes it.
        assert!(open_at_press(true, None, Some(now - ms(80)), now));
        // The press took the foreground from it and closed it first, its
        // fade may be over by now: the click must not open it again.
        assert!(open_at_press(
            false,
            Some(now - ms(75)),
            Some(now - ms(80)),
            now
        ));
        assert!(open_at_press(
            false,
            Some(now - ms(110)),
            Some(now - ms(80)),
            now
        ));
        // Closed by the click before (or a click elsewhere), then a quick
        // right click: it opens.
        assert!(!open_at_press(
            false,
            Some(now - ms(320)),
            Some(now - ms(80)),
            now
        ));
        assert!(!open_at_press(false, None, Some(now - ms(80)), now));
        // The menu key, no press: only a panel closed a moment ago.
        assert!(open_at_press(false, Some(now - ms(100)), None, now));
        assert!(!open_at_press(false, Some(now - ms(600)), None, now));
        // An old press does not count.
        assert!(!open_at_press(
            false,
            Some(now - ms(2_400)),
            Some(now - ms(2_500)),
            now
        ));
    }
}
