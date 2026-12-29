//! Dragging what the monitor edited shows, over the stage and the page of
//! groups: what is taken hold of follows the pointer as it looks there, and
//! both show the monitor as it would be if it were let go, its place tinted,
//! the rest making room. The monitor itself changes only once it is let go.
//! Where it goes is told from where everything was when it was taken: what
//! makes room does not change what the pointer is over.
use super::arrange::{Laid, Shelf, Subject, Unit};
use super::card::About;
use super::glide::{Glides, plain};
use super::stage::TAG;
use super::*;
use crate::frontend::crop::fitted;
use crate::frontend::layout::anchor_probe;
use crate::frontend::mirror::{PlacedAt as _, logical_key};
use crate::frontend::monitors::{desk_group_key, desk_value_key};
use crate::settings::{
    DeskLayout, DeskStyle, DesktopMonitor, MonitorGroup, TaskbarMonitor, desk_name_of,
};
use argus_view_logic::monitor_drop::{Rect, Scene};
use argus_view_logic::monitor_groups::{Arranged, Place};

/// How far the pointer goes before what it pressed is dragged.
const FIRM: f32 = 5.;
/// How far under what is dragged stands what is said of it, and how wide
/// that gets.
const SAYS: (f32, f32) = (6., 260.);
/// How high it is, and how far from the window's edges it stays.
const SAID: f32 = 24.;
const CLEAR: f32 = 8.;
/// Around a value that is dragged by itself, as around its frame there.
const AROUND: (f32, f32) = (4., 1.);
/// How large a reading shows that the monitor did not have.
const NEW: Size<f32> = Size {
    width: 180.,
    height: 110.,
};
/// This near an end of the page of groups, a drag scrolls it.
const EDGE: Pixels = px(30.);

/// What letting go of what is dragged does.
enum Fate {
    Stays,
    Goes(Arranged),
    /// It is taken off the monitor.
    Off(Arranged),
}

impl Fate {
    /// The monitor as it would be; none where it stays as it is.
    fn arranged(&self) -> Option<&Arranged> {
        match self {
            Self::Stays => None,
            Self::Goes(arranged) | Self::Off(arranged) => Some(arranged),
        }
    }
}

/// How what is dragged looks by the pointer.
#[derive(Clone, Copy)]
enum Look {
    /// As on the stage: what the monitor shows there, from its corner.
    Stage(Bounds<Pixels>),
    /// As its line or its box on the page of groups, which is this large.
    Board(Size<Pixels>),
    /// The monitor did not show it: as it would alone.
    New,
}

/// Where everything was as something was taken: what the pointer is over.
struct Ground {
    /// The stage, the monitor's corner on it, what it shows, and ＋.
    stage: Option<Bounds<Pixels>>,
    from: Point<Pixels>,
    laid: Vec<Laid>,
    plus: Option<Bounds<Pixels>>,
    /// The page of groups with the box for a new one, how far it was
    /// scrolled.
    board: Vec<Laid>,
    new: Option<Bounds<Pixels>>,
    scrolled: Pixels,
}

/// Something pressed, and dragged once the pointer has gone far enough.
pub(super) struct Lifting {
    pub what: Subject,
    name: String,
    /// Where it was pressed, and the pointer now.
    from: Point<Pixels>,
    at: Point<Pixels>,
    /// How it looks and how far the pointer is from its corner, and where
    /// everything was, once it is dragged.
    held: Option<(Look, Point<Pixels>, Ground)>,
    fate: Fate,
    /// The change that shows the monitor as it would be.
    preview: Option<MonitorPatch>,
    says: String,
    /// It would go into a group of its own after all others.
    pub last: bool,
}

/// What the stage says of what was taken off.
pub(super) fn said_of(name: String) -> String {
    tr!("components.editor.said.removed", name = name)
}

fn rect_of(at: Bounds<Pixels>, from: Point<Pixels>) -> Rect {
    let at = Bounds::new(at.origin + from, at.size);
    let [left, top, right, bottom] = [at.left(), at.top(), at.right(), at.bottom()].map(f32::from);
    Rect::new(left, top, right, bottom)
}

/// Where what is said, `wide`, stands for something `high` that is dragged at
/// `at` in a window of `view`.
fn said_at(at: (f32, f32), high: f32, wide: f32, view: (f32, f32)) -> (f32, f32) {
    let left = at.0.min(view.0 - wide - CLEAR).max(CLEAR);
    let under = at.1 + high + SAYS.0;
    if under + SAID + CLEAR <= view.1 {
        (left, under.max(CLEAR))
    } else {
        (left, at.1 - SAYS.0 - SAID)
    }
}

/// What the line of `reading` on the page of groups glides under, and what
/// the box of the group `id` does.
pub(super) fn line_key(reading: &Reading) -> String {
    format!("line:{}", reading.text())
}

pub(super) fn box_key(id: &str) -> String {
    format!("box:{id}")
}

/// What the `nth` place of a value on the taskbar glides under, whose key is
/// `text`.
pub(super) fn bar_key(text: &str, nth: usize) -> String {
    format!("{text}#{nth}")
}

/// Whether `reading` is `of`, or one rate of that pair.
fn is_of(reading: &Reading, of: &Reading) -> bool {
    reading == of || (of.rate.is_none() && reading.whole() == *of)
}

/// Where the groups are that hold what is dragged, and its values.
fn found<'a>(what: &Subject, laid: &'a [Laid], shelves: &[Shelf]) -> Vec<&'a Unit> {
    let mut units = Vec::new();
    for group in laid {
        // The monitor may have fewer groups than when they were laid out.
        let shelf = shelves.get(group.index);
        let whole = matches!(what, Subject::Group(id) if shelf.is_some_and(|of| of.id == *id));
        units.extend(group.units.iter().filter(|unit| match what {
            Subject::Group(_) => whole,
            Subject::Reading(of) => is_of(&unit.reading, of),
        }));
    }
    units
}

impl Desktop {
    /// Has `button`, which stands for `what` and is called `name`, dragged
    /// and moved with the arrow keys; a click opens the card of `opens`
    /// beside it, whom tests and the focus know as `anchor`.
    pub(super) fn holds(
        &self,
        button: Button,
        what: Subject,
        opens: Subject,
        name: String,
        anchor: SharedString,
        cx: &Context<Self>,
    ) -> Button {
        let (lifted, called) = (what.clone(), name.clone());
        button
            .track_focus(&self.focus_for(&anchor, cx))
            .accessibility_label(name)
            .child(anchor_probe(anchor.clone(), self.nav.anchors.clone()))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    this.take_hold(lifted.clone(), called.clone(), event.position, cx);
                    // Not what lies under it as well.
                    cx.stop_propagation();
                }),
            )
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                if this.click_dropped(event) {
                    return;
                }
                let keyboard = matches!(event, ClickEvent::Keyboard(_));
                let about = About::Held(opens.clone());
                this.open_card(about, anchor.to_string(), keyboard, window, cx);
            }))
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                // What is dragged goes where it is let go, or back with Esc.
                if event.keystroke.modifiers.modified() || this.dragged().is_some() {
                    return;
                }
                match logical_key(&event.keystroke.key) {
                    "left" | "up" => this.step_subject(&what, false, window, cx),
                    "right" | "down" => this.step_subject(&what, true, window, cx),
                    "delete" => this.take_off(&what, window, cx),
                    _ => return,
                }
                cx.stop_propagation();
            }))
    }

    /// `what`, called `name`, was pressed at `at`: it may be dragged.
    pub(super) fn take_hold(
        &mut self,
        what: Subject,
        name: String,
        at: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        self.editor.dropped = false;
        self.editor.lifting = Some(Lifting {
            what,
            name,
            from: at,
            at,
            held: None,
            fate: Fate::Stays,
            preview: None,
            says: String::new(),
            last: false,
        });
        self.notify_editor(cx);
    }

    /// Whether the click just made is the end of a drag, and no more than
    /// that.
    pub(super) fn click_dropped(&mut self, event: &ClickEvent) -> bool {
        let dropped = std::mem::take(&mut self.editor.dropped);
        dropped && !matches!(event, ClickEvent::Keyboard(_))
    }

    /// What is dragged, once it is.
    pub(super) fn dragged(&self) -> Option<&Lifting> {
        let lifting = self.editor.lifting.as_ref();
        lifting.filter(|lifting| lifting.held.is_some())
    }

    /// How far down the stage the monitor was as something was taken from it:
    /// it stays there until that is let go, however high it gets.
    pub(super) fn lifted_from(&self) -> Option<Pixels> {
        let (_, _, ground) = self.dragged()?.held.as_ref()?;
        Some(ground.from.y - ground.stage?.top())
    }

    /// Whether what is dragged is `reading`, or the pair it is of.
    pub(super) fn drags(&self, reading: &Reading) -> bool {
        self.dragged().is_some_and(|lifting| match &lifting.what {
            Subject::Reading(of) => is_of(reading, of),
            Subject::Group(_) => false,
        })
    }

    /// Has what the next arrangement moves glide there.
    pub(super) fn arm_glides(&self, cx: &App) {
        if !cx.reduce_motion() {
            self.editor.glides.arm();
            self.editor.board_glides.arm();
        }
    }

    // ---- What is taken -----------------------------------------------------

    /// Where everything is as something is taken.
    fn ground(&self, monitor: Monitor, shelves: &[Shelf]) -> Ground {
        let (board, new) = if self.editor.sheet == Sheet::Order {
            self.board_rects(shelves)
        } else {
            (Vec::new(), None)
        };
        let anchors = self.nav.anchors.borrow();
        let at = |key: &str| anchors.get(key).copied();
        Ground {
            stage: at("editor-stage"),
            from: at("editor-monitor").map_or_else(Default::default, |of| of.origin),
            laid: self.laid(monitor, shelves),
            plus: at("editor-plus").filter(|_| !self.unshown(monitor).is_empty()),
            board,
            new,
            scrolled: self.editor.scroll.offset().y,
        }
    }

    /// The groups of the page of groups and their lines, in the window, and
    /// the box for a new one.
    fn board_rects(&self, shelves: &[Shelf]) -> (Vec<Laid>, Option<Bounds<Pixels>>) {
        let anchors = self.nav.anchors.borrow();
        let found = shelves.iter().enumerate().filter_map(|(index, shelf)| {
            let at = anchors.get(format!("board-group-{}", shelf.id).as_str())?;
            let units = shelf.items.iter().enumerate().filter_map(|(first, item)| {
                let key = format!("board-{}", item.reading.text());
                Some(Unit {
                    first,
                    count: 1,
                    reading: item.reading.clone(),
                    saved: item.saved.clone(),
                    at: *anchors.get(key.as_str())?,
                })
            });
            Some(Laid {
                index,
                at: *at,
                units: units.collect(),
            })
        });
        (found.collect(), anchors.get("board-new").copied())
    }

    /// How `what`, pressed at `at`, looks by the pointer, and how far that is
    /// from its corner.
    fn look_of(
        &self,
        what: &Subject,
        at: Point<Pixels>,
        shelves: &[Shelf],
        ground: &Ground,
    ) -> (Look, Point<Pixels>) {
        let all = |units: &[&Unit]| {
            let places = units.iter().map(|unit| unit.at);
            places.reduce(|all, at| all.union(&at))
        };
        let group = |laid: &[Laid]| {
            let of =
                |laid: &&Laid| matches!(what, Subject::Group(id) if shelves[laid.index].id == *id);
            laid.iter().find(of).map(|laid| laid.at)
        };
        let on_stage = ground.stage.is_some_and(|stage| stage.contains(&at));
        if on_stage {
            let of_group = group(&ground.laid);
            let shown = of_group.or_else(|| all(&found(what, &ground.laid, shelves)));
            if let Some(mut shown) = shown {
                if of_group.is_none() && self.editor.subject == Monitor::Desktop {
                    let (x, y) = (px(AROUND.0), px(AROUND.1));
                    shown = shown.extend(Edges {
                        left: x,
                        right: x,
                        top: y,
                        bottom: y,
                    });
                }
                let corner = ground.from + shown.origin;
                if self.editor.subject == Monitor::Taskbar {
                    // A group taken by its name over it brings that along.
                    return (Look::Stage(shown), at - corner);
                }
                // A group taken by the dots before it comes to the pointer.
                let grab = (at - corner).max(&Point::default());
                let most = point(shown.size.width, shown.size.height);
                return (Look::Stage(shown), grab.min(&most));
            }
        }
        let shown = group(&ground.board).or_else(|| all(&found(what, &ground.board, shelves)));
        match shown {
            Some(shown) => (Look::Board(shown.size), at - shown.origin),
            None => (Look::New, point(px(18.), px(14.))),
        }
    }

    // ---- Where it goes -----------------------------------------------------

    /// Follows the pointer with what is dragged.
    pub(super) fn follow_lift(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(mut lifting) = self.editor.lifting.take() else {
            return;
        };
        lifting.at = at;
        let gone = at - lifting.from;
        if lifting.held.is_none() && f32::from(gone.x).hypot(f32::from(gone.y)) >= FIRM {
            let monitor = self.editor.subject;
            let shelves = self.shelves(monitor);
            let ground = self.ground(monitor, &shelves);
            let (look, grab) = self.look_of(&lifting.what, lifting.from, &shelves, &ground);
            lifting.held = Some((look, grab, ground));
            self.editor.card = None;
            self.editor.said = None;
            self.follow_hint(tour::Hint::Group);
        }
        if lifting.held.is_some() {
            self.aim(&mut lifting, cx);
            self.notify_editor(cx);
        }
        self.editor.lifting = Some(lifting);
    }

    /// Scrolls the page of groups while something is dragged near either end
    /// of it.
    pub(super) fn scroll_lift(&mut self, window: &Window, cx: &App) {
        let handle = &self.editor.scroll;
        let (view, offset) = (handle.bounds(), handle.offset());
        let Some(at) = self.dragged().map(|lifting| lifting.at) else {
            return;
        };
        if self.editor.sheet != Sheet::Order || !view.contains(&at) {
            return;
        }
        let past =
            (at.y - view.bottom() + EDGE).max(px(0.)) + (at.y - view.top() - EDGE).min(px(0.));
        let wanted = (offset.y - past * 0.3).clamp(-handle.max_offset().y, px(0.));
        if (wanted - offset.y).abs() < px(0.5) {
            return;
        }
        handle.set_offset(point(offset.x, wanted));
        window.request_animation_frame();
        if let Some(mut lifting) = self.editor.lifting.take() {
            self.aim(&mut lifting, cx);
            self.editor.lifting = Some(lifting);
        }
    }

    /// Finds out where what is dragged would go, and has the monitor shown so.
    fn aim(&self, lifting: &mut Lifting, cx: &App) {
        let monitor = self.editor.subject;
        let arranged = self.arranged_now(monitor);
        let (fate, says, last) = self.fate_of(lifting, monitor, &arranged);
        (lifting.says, lifting.last) = (says, last);
        if fate.arranged() != lifting.fate.arranged() {
            lifting.preview = fate
                .arranged()
                .map(|shown| self.arranged_patch(monitor, shown.clone()));
            self.arm_glides(cx);
        }
        lifting.fate = fate;
    }

    /// What letting go does now, what is said of it, and whether that makes a
    /// group after all others.
    fn fate_of(
        &self,
        lifting: &Lifting,
        monitor: Monitor,
        arranged: &Arranged,
    ) -> (Fate, String, bool) {
        let nowhere = || (Fate::Stays, label("components.editor.drag.where"), false);
        let Some((_, _, ground)) = &lifting.held else {
            return nowhere();
        };
        let shelves = self.shelves(monitor);
        let over = |of: &Option<Bounds<Pixels>>, at| of.is_some_and(|of| of.contains(&at));
        let on_strip = monitor == Monitor::Desktop
            && self.held.settings.desktop_monitor.layout == DeskLayout::Strip;
        let band = monitor == Monitor::Taskbar || on_strip;
        // A band over the page goes on past the window's sides.
        let within = match &ground.stage {
            Some(stage) if band => lifting.at.y < stage.bottom(),
            stage => over(stage, lifting.at),
        };
        let on_board = self.editor.sheet == Sheet::Order && !within;
        // The page of groups may have been scrolled since.
        let scrolled = self.editor.scroll.offset().y - ground.scrolled;
        let at = if on_board {
            lifting.at - point(px(0.), scrolled)
        } else {
            lifting.at
        };
        let (laid, new, from) = if on_board {
            (&ground.board, over(&ground.new, at), Point::default())
        } else {
            (&ground.laid, over(&ground.plus, at), ground.from)
        };
        let at = (f32::from(at.x), f32::from(at.y));
        let rects = laid.iter().map(|laid| rect_of(laid.at, from));
        let groups = rects.collect::<Vec<_>>();
        let values = laid.iter().map(|laid| {
            let units = laid.units.iter();
            units.map(|unit| rect_of(unit.at, from)).collect()
        });
        let values = values.collect::<Vec<Vec<_>>>();
        let whole = groups.iter().copied().reduce(|all, group| all.with(&group));
        let on_bar = !on_board && monitor == Monitor::Taskbar;
        let scene = whole.map(|whole| Scene {
            // The names over the taskbar's groups are of the monitor too.
            whole: Rect {
                top: whole.top - if on_bar { TAG.1 } else { 0. },
                ..whole
            },
            groups: &groups,
            values: &values,
            // The taskbar's picture is not mirrored.
            mirrored: gpui_kit::gpui::is_right_to_left_interface()
                && (on_board || monitor == Monitor::Desktop),
            row: band && !on_board,
        });
        let before = |place: usize| laid.get(place).map_or(shelves.len(), |laid| laid.index);
        let mut moved = arranged.clone();
        let mut says = "components.editor.drag.move";
        let mut into = None;
        match &lifting.what {
            Subject::Reading(reading) => {
                let target = scene.as_ref().filter(|_| !new);
                let place = match target.and_then(|scene| scene.reading(at)) {
                    Some(Place::Alone { before: place }) => Place::Alone {
                        before: before(place),
                    },
                    Some(Place::Into { group, at }) => {
                        let laid = &laid[group];
                        let place = match laid.units.get(at) {
                            Some(unit) => unit.first,
                            None => laid.units.last().map_or(0, |unit| unit.first + unit.count),
                        };
                        Place::Into {
                            group: laid.index,
                            at: place,
                        }
                    }
                    None if new || (scene.is_none() && within) => Place::Alone {
                        before: shelves.len(),
                    },
                    // One that was not shown stays so.
                    None if arranged.find(reading).is_none() => return nowhere(),
                    None => {
                        moved.remove(reading);
                        return (Fate::Off(moved), label("components.editor.drag.off"), false);
                    }
                };
                match place {
                    Place::Alone { .. } => says = "components.editor.drag.alone",
                    Place::Into { group, .. } => {
                        let here = arranged.find(reading).map(|(group, _)| group);
                        if here != Some(group) {
                            let shelf = shelves.get(group);
                            into = shelf.map(|shelf| self.titled(monitor, shelf));
                        }
                    }
                }
                moved.put(reading, place);
            }
            Subject::Group(id) => {
                let place = arranged.groups().iter().position(|group| group.id == *id);
                let Some(place) = place else {
                    return nowhere();
                };
                match scene.as_ref().and_then(|scene| scene.group(at)) {
                    Some(to) => moved.move_group(place, before(to)),
                    None if new => return nowhere(),
                    None => {
                        moved.remove_group(place);
                        return (Fate::Off(moved), label("components.editor.drag.off"), false);
                    }
                }
            }
        }
        if moved == *arranged {
            return nowhere();
        }
        let says = match into {
            Some(name) => tr!("components.editor.drag.into", name = name),
            None => label(says),
        };
        (Fate::Goes(moved), says, new)
    }

    /// Has the monitors held be as what is dragged would leave them, and says
    /// what they are.
    pub(super) fn preview_lift(&mut self) -> Option<(DesktopMonitor, TaskbarMonitor)> {
        let patch = self.dragged()?.preview.clone()?;
        let settings = &mut self.held.settings.settings;
        let kept = (
            settings.desktop_monitor.clone(),
            settings.taskbar_monitor.clone(),
        );
        patch.apply_to_held(settings);
        Some(kept)
    }

    /// Has the monitors held be what they are again.
    pub(super) fn end_preview(&mut self, kept: Option<(DesktopMonitor, TaskbarMonitor)>) {
        if let Some((desktop, taskbar)) = kept {
            let settings = &mut self.held.settings.settings;
            (settings.desktop_monitor, settings.taskbar_monitor) = (desktop, taskbar);
        }
    }

    // ---- Letting go --------------------------------------------------------

    /// Lets go of what is dragged where it is; says whether anything was.
    pub(super) fn drop_lift(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(lifting) = self.editor.lifting.take() else {
            return false;
        };
        self.editor.dropped = lifting.held.is_some();
        self.land(&lifting, cx);
        let monitor = self.editor.subject;
        match lifting.fate {
            _ if lifting.held.is_none() => {}
            Fate::Stays => {}
            Fate::Goes(arranged) => {
                self.keep_arranged(monitor, arranged, window, cx);
            }
            Fate::Off(arranged) => {
                let said = said_of(lifting.name);
                if self.keep_arranged(monitor, arranged, window, cx) {
                    self.say(said, cx);
                }
            }
        }
        true
    }

    /// Puts what is dragged back; says whether anything was.
    pub(super) fn cancel_lift(&mut self, cx: &App) -> bool {
        let dragged = self.dragged().is_some();
        if dragged {
            let lifting = self.editor.lifting.take();
            if let Some(lifting) = lifting {
                self.land(&lifting, cx);
            }
            self.editor.dropped = true;
        }
        dragged
    }

    /// Has what was dragged glide to its place from the pointer, and what
    /// made room back where it is no longer needed.
    fn land(&self, lifting: &Lifting, cx: &App) {
        let Some((look, grab, ground)) = &lifting.held else {
            return;
        };
        if cx.reduce_motion() {
            return;
        }
        let corner = lifting.at - *grab;
        let monitor = self.editor.subject;
        let shelves = self.shelves(monitor);
        // What was taken together lands together.
        let of = |laid: &[Laid], all: Bounds<Pixels>| {
            let units = found(&lifting.what, laid, &shelves).into_iter();
            let places = units.map(|unit| (unit.reading.clone(), unit.at.origin - all.origin));
            places.collect::<Vec<_>>()
        };
        let origin = Point::default();
        let mut parts = match look {
            Look::Stage(all) => of(&ground.laid, *all),
            Look::Board(size) => {
                let holds = |laid: &&Laid| !of(std::slice::from_ref(*laid), laid.at).is_empty();
                let at = ground.board.iter().find(holds).map(|laid| laid.at);
                match (&lifting.what, at) {
                    (Subject::Group(_), Some(at)) => of(&ground.board, at),
                    _ => of(&ground.board, Bounds::new(origin, *size))
                        .into_iter()
                        .map(|(reading, _)| (reading, origin))
                        .collect(),
                }
            }
            Look::New => Vec::new(),
        };
        if parts.is_empty()
            && let Subject::Reading(reading) = &lifting.what
        {
            parts.extend(reading.halves().into_iter().map(|half| (half, origin)));
        }
        let over_stage = ground.stage.is_some_and(|at| at.contains(&lifting.at));
        if over_stage || matches!(look, Look::Stage(_)) {
            self.land_on_stage(&lifting.what, &parts, corner);
        }
        if !over_stage && self.editor.sheet == Sheet::Order {
            let glides = &self.editor.board_glides;
            let corner = corner - point(px(0.), self.editor.scroll.offset().y);
            if let Subject::Group(id) = &lifting.what {
                glides.from(&box_key(id), plain(corner));
            }
            for (reading, off) in &parts {
                let halves = reading.halves();
                for reading in halves.iter().chain([reading]) {
                    glides.from(&line_key(reading), plain(corner + *off));
                }
            }
        }
        self.arm_glides(cx);
    }

    fn land_on_stage(
        &self,
        what: &Subject,
        parts: &[(Reading, Point<Pixels>)],
        corner: Point<Pixels>,
    ) {
        let glides: &Glides = &self.editor.glides;
        if self.editor.subject == Monitor::Taskbar {
            // Its picture's places are told from the side it keeps to.
            let anchors = self.nav.anchors.borrow();
            let monitor = anchors.get("editor-monitor").copied().unwrap_or_default();
            let corner = corner - self.bar_side_of(monitor);
            for (reading, off) in parts {
                for text in [reading.text(), reading.whole().text()] {
                    for nth in 0..2 {
                        glides.from(&bar_key(&text, nth), plain(corner + *off));
                    }
                }
            }
            return;
        }
        if let Subject::Group(id) = what {
            let shelves = self.shelves(Monitor::Desktop);
            let first = shelves.iter().find(|shelf| shelf.id == *id);
            if let Some(first) = first.and_then(|shelf| shelf.items.first()) {
                glides.from(&desk_group_key(&first.saved.text()), plain(corner));
            }
        }
        for (reading, off) in parts {
            for half in reading.halves() {
                let key = desk_value_key(&desk_name_of(&half, 0));
                glides.from(&key, plain(corner + *off));
            }
        }
    }

    // ---- What is by the pointer --------------------------------------------

    /// What is dragged by the pointer, as it looks where it is from, and what
    /// letting go would do.
    pub(super) fn lift_layer(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let lifting = self.dragged()?;
        let (look, grab, _) = lifting.held.as_ref()?;
        let (look, corner) = (*look, lifting.at - *grab);
        let off = matches!(lifting.fate, Fate::Off(_));
        // Back where it is from there is nothing to say; what the monitor does
        // not show yet is told where it may go.
        let nowhere = matches!(lifting.fate, Fate::Stays) && !matches!(look, Look::New);
        let (what, says) = (lifting.what.clone(), lifting.says.clone());
        let name = lifting.name.clone();
        let p = self.nav.palette;
        let monitor = self.editor.subject;
        let (drawn, behind, size) = match look {
            Look::Stage(at) => {
                let picture = self.whole_monitor(monitor, window, cx);
                let cut = div()
                    .w(at.size.width)
                    .h(at.size.height)
                    .overflow_hidden()
                    .child(
                        div()
                            .absolute()
                            .left_at(-at.left())
                            .top(-at.top())
                            .child(picture),
                    );
                let behind = self.behind_monitor(monitor, cx);
                (cut.into_any_element(), behind, Some(at.size))
            }
            Look::Board(size) => {
                let face = self.board_face(monitor, &what, cx);
                let face = div().w(size.width).h(size.height).child(face);
                (
                    face.into_any_element(),
                    widgets::solid(p.flyout),
                    Some(size),
                )
            }
            Look::New => {
                let picture = self.alone(monitor, &what, window, cx);
                (picture, self.behind_monitor(monitor, cx), None)
            }
        };
        let edge = if off { p.danger } else { p.accent };
        // The name a group of the taskbar is taken by stays over it.
        let tag = match (look, &what) {
            (Look::Stage(at), Subject::Group(_)) if monitor == Monitor::Taskbar => {
                let (height, above, least) = TAG;
                let paper = if off {
                    hsla(0., 0., 1., 1.)
                } else {
                    p.on_accent
                };
                let named = f32::from(at.size.width) >= least;
                let tag = div()
                    .absolute()
                    .left_0()
                    .top(px(-above))
                    .w(at.size.width)
                    .h(px(height))
                    .px(px(3.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap(px(2.))
                    .rounded(px(4.))
                    .bg(edge)
                    .text_size(theme::font(11.))
                    .text_color(paper)
                    .child(icon("GripIcon", paper).size(px(10.)).flex_none());
                Some(tag.when(named, |tag| {
                    tag.child(div().min_w_0().truncate().child(name))
                }))
            }
            _ => None,
        };
        let view = window.viewport_size();
        let shown = div()
            .relative()
            .flex_none()
            .when_some(size, |shown, size| shown.w(size.width).h(size.height))
            .child(
                div()
                    .rounded(px(6.))
                    .overflow_hidden()
                    .bg(behind)
                    .child(drawn),
            )
            // Around it, so that it is as large as where it was.
            .child(
                div()
                    .absolute()
                    .inset(px(-1.))
                    .rounded(px(7.))
                    .border_1()
                    .border_color(edge),
            )
            .children(tag)
            .child(anchor_probe("editor-lifted", self.nav.anchors.clone()));
        // What is said keeps to the window, under it or, at the bottom, over
        // it.
        let wide = theme::text_width(&says, theme::font(12.), window, cx) + px(2. * 9. + 3.);
        let wide = wide.min(px(SAYS.1));
        let (x, y) = said_at(
            (f32::from(corner.x), f32::from(corner.y)),
            size.map_or(NEW.height, |size| f32::from(size.height)),
            f32::from(wide),
            (f32::from(view.width), f32::from(view.height)),
        );
        let says = div()
            .absolute()
            .left_at(px(x))
            .top(px(y))
            .h(px(SAID))
            .flex()
            .items_center()
            .w(wide)
            .px(px(9.))
            .rounded(px(5.))
            .bg(if off {
                p.danger
            } else {
                widgets::solid(p.flyout)
            })
            .when(!off, |says| says.border_1().border_color(p.stroke_strong))
            .text_size(theme::font(12.))
            .text_color(if off { hsla(0., 0., 1., 1.) } else { p.ink })
            .child(div().min_w_0().truncate().child(says));
        Some(
            deferred(
                anchored().position(point(px(0.), px(0.))).child(
                    div()
                        .id("editor-lift")
                        .w(view.width)
                        .h(view.height)
                        // Nothing under it is pointed at.
                        .block_mouse_except_scroll()
                        .cursor_grabbing()
                        .child(
                            div()
                                .absolute()
                                .left_at(corner.x)
                                .top(corner.y)
                                .child(shown),
                        )
                        .when(!nowhere, |lifted| lifted.child(says)),
                ),
            )
            .with_priority(gpui_kit::base::POPUP_PRIORITY - 1)
            .into_any_element(),
        )
    }

    /// What stands behind the monitor and shows through it.
    fn behind_monitor(&self, monitor: Monitor, cx: &App) -> Hsla {
        match monitor {
            Monitor::Taskbar => monitors::taskbar_ground(crate::shell::taskbar_light()),
            Monitor::Desktop => {
                let look = &self.held.settings.desktop_monitor;
                widgets::solid(monitors::desk_ground(look, &self.nav.palette, cx))
            }
        }
    }

    /// All of the monitor as it is, for a part of it to be cut from.
    fn whole_monitor(
        &mut self,
        monitor: Monitor,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        match monitor {
            Monitor::Desktop => {
                let look = self.held.settings.desktop_monitor.clone();
                self.desk_shot_of("lifted", &look, window, cx)
            }
            Monitor::Taskbar => {
                let look = self.held.settings.taskbar_monitor.clone();
                self.bar_shot_of("lifted", &look, window)
                    .unwrap_or_else(|| div().into_any_element())
            }
        }
    }

    /// The monitor with nothing but `what`, which it does not show.
    fn alone(
        &mut self,
        monitor: Monitor,
        what: &Subject,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Subject::Reading(reading) = what else {
            return div().into_any_element();
        };
        let groups = vec![MonitorGroup::new(
            reading.device_key(),
            vec![reading.clone()],
        )];
        let drawn = match monitor {
            Monitor::Desktop => {
                let mut look = self.held.settings.desktop_monitor.clone();
                look.set_groups(groups);
                if look.style == DeskStyle::Tiles {
                    look.tiles_width = NEW.width as u16;
                }
                self.desk_shot_of("lifted", &look, window, cx)
            }
            Monitor::Taskbar => {
                let mut look = self.held.settings.taskbar_monitor.clone();
                look.set_groups(groups);
                self.bar_shot_of("lifted", &look, window)
                    .unwrap_or_else(|| div().into_any_element())
            }
        };
        fitted(drawn, NEW, 0.6).into_any_element()
    }

    pub(super) fn drag_test_state(&self) -> Value {
        let Some(lifting) = self.dragged() else {
            return Value::Null;
        };
        let monitor = self.editor.subject;
        let arranged = self.arranged_now(monitor);
        let shown = lifting.fate.arranged().unwrap_or(&arranged);
        let texts = |group: &MonitorGroup| {
            let readings = group.readings.iter();
            readings.map(Reading::text).collect::<Vec<_>>()
        };
        json!({
            "name": lifting.name,
            "says": lifting.says,
            "looks": match lifting.held {
                Some((Look::Stage(_), ..)) => "stage",
                Some((Look::Board(_), ..)) => "board",
                _ => "new",
            },
            // The monitor as it would be, and as both show it now.
            "shown": shown.groups().iter().map(texts).collect::<Vec<_>>(),
            "goes": match lifting.fate {
                Fate::Stays => "nowhere",
                Fate::Goes(_) => "there",
                Fate::Off(_) => "off",
            },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{is_of, said_at};
    use crate::settings::Reading;

    #[test]
    fn what_is_said_stays_in_the_window() {
        let view = (1000., 700.);
        assert_eq!(said_at((300., 200.), 40., 90., view), (300., 246.));
        assert_eq!(said_at((960., 200.), 40., 90., view), (902., 246.));
        assert_eq!(said_at((-30., 200.), 40., 90., view), (8., 246.));
        // At the bottom it is over what is dragged.
        assert_eq!(said_at((300., 650.), 40., 90., view), (300., 620.));
    }

    #[test]
    fn a_pair_is_dragged_by_either_rate_of_it() {
        let read = |text: &str| Reading::parse(text).unwrap();
        let (pair, half) = (read("network"), read("in:network"));
        assert!(is_of(&half, &pair) && is_of(&pair, &pair));
        assert!(!is_of(&pair, &half) && !is_of(&read("disk"), &pair));
    }
}
