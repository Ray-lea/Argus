//! The stage of the monitors' editor: the monitor as it is set, at the size
//! it has, over a stand-in for the desktop. A panel stands in a column beside
//! the settings, a strip or the taskbar in a band over them; neither the
//! column nor the band changes with what they show, and a monitor larger than
//! its place scrolls in it.
//!
//! What it shows is taken hold of here: a click on a reading or a group opens
//! its card (`card`) and outlines it, both are dragged elsewhere (`arrange`)
//! or moved with the arrow keys and taken off with Delete, and the gaps
//! between groups and the tiles' right edge can be dragged. The outlines lie
//! where the monitor was last laid out: it is drawn by code that knows
//! nothing of them.
use super::arrange::{Laid, Shelf, Subject};
use super::spacing::gap_widths;
use super::*;
use crate::frontend::layout::anchor_probe;
use crate::frontend::mirror::{PlacedAt as _, logical_x};
use crate::settings::{DeskStyle, Gap, Separator, TILES_WIDTH, TaskbarPlace};
use argus_view_logic::monitor_seams::{pull, seams, spread};
use gpui_kit::gpui::{linear_color_stop, linear_gradient, pattern_slash};

/// How high the band is over the settings, for a strip and for the taskbar;
/// of the latter the taskbar takes the lower part.
const STRIP_BAND: f32 = 152.;
const BAR_BAND: f32 = 108.;
pub(in crate::frontend) const TASKBAR: f32 = 48.;
/// The room around the monitor.
const ROOM: f32 = 28.;
/// Below it, for what the stage says and its backdrops.
const FOOT: f32 = 56.;
/// How far a drag of the tiles' edge goes at a time.
const STEP: f32 = 4.;
/// The most of an offset the stage shows: it is narrower than a taskbar.
const MOST_OFFSET: f32 = 160.;
/// Of the taskbar on the stage: the room at its ends and between its parts,
/// a program's button, and the tray with the clock.
const BAR_GAP: f32 = 14.;
const APP: f32 = 24.;
const TRAY: f32 = 90.;
/// The most programs it stands in for.
const MOST_APPS: f32 = 5.;
/// The least room a gap is taken hold of by, and the handle in it.
const HOLD: f32 = 12.;
const HANDLE: (f32, f32) = (4., 18.);
/// The monitor on the stage, as a group: its gaps' handles show under the
/// pointer.
const HOVERED: &str = "editor-monitor";
/// How far the pointer goes for each pixel the desktop's gaps widen: its
/// monitor stays in the middle of the stage.
const DESK_PULL: f32 = 2.;

/// Where something the monitor on the stage shows is, from its top left
/// corner: a group of the desktop's by its first reading, or a value.
pub(super) type Spots = Vec<(String, Bounds<Pixels>)>;

/// The name of a taskbar's group over it: how high it is, how far above the
/// taskbar its top is, and the least width its name has room in.
const TAG: (f32, f32, f32) = (18., 24., 48.);
/// ＋ after the taskbar's names, and under or beside the desktop's monitor.
const PLUS: f32 = 22.;
/// Before a line of the desktop's lists, where its group is taken hold of.
const BESIDE: f32 = 11.;

/// Whether `a` and `b` are the same places, but for what rounding makes of
/// them.
fn same_spots(a: &Spots, b: &Spots) -> bool {
    let near = |a: Pixels, b: Pixels| (a - b).abs() < px(0.5);
    a.len() == b.len()
        && a.iter().zip(b).all(|((reading, a), (other, b))| {
            reading == other
                && near(a.left(), b.left())
                && near(a.top(), b.top())
                && near(a.size.width, b.size.width)
                && near(a.size.height, b.size.height)
        })
}

/// A gap between two devices that can be dragged.
struct Grip {
    /// Left, top, right and bottom, as the spots.
    rect: [f32; 4],
    across: bool,
    /// How far the pointer goes for each pixel it widens.
    pull: f32,
}

/// The gaps being dragged: from where, and how wide they were.
pub(super) struct Spreading {
    monitor: Monitor,
    from: Point<Pixels>,
    width: u8,
    across: bool,
    pull: f32,
}

/// What is behind the monitor on the stage: a dark, a pale and a white
/// desktop, on which a background that lets through can be judged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::frontend) enum Backdrop {
    Night,
    Day,
    White,
}

impl Backdrop {
    const ALL: [Self; 3] = [Self::Night, Self::Day, Self::White];

    fn key(self) -> &'static str {
        match self {
            Self::Night => "night",
            Self::Day => "day",
            Self::White => "white",
        }
    }

    /// The sky's colours from the top down, then the far and the near hill:
    /// a desktop's, the same in either theme.
    fn colors(self) -> [Hsla; 4] {
        let rgb = |value: u32| Hsla::from(gpui_kit::gpui::rgb(value));
        match self {
            Self::Night => [rgb(0x1D2939), rgb(0x24344A), rgb(0x2C3D54), rgb(0x182232)],
            Self::Day => [rgb(0xD5E1ED), rgb(0xC3D3E3), rgb(0xB1C4D8), rgb(0xDDE7F0)],
            Self::White => [rgb(0xFFFFFF), rgb(0xFFFFFF), rgb(0xF4F5F7), rgb(0xEDEFF2)],
        }
    }
}

/// The desktop behind a monitor: a sky and two hills, filling what holds it,
/// its right corners as round as `corner`.
pub(in crate::frontend) fn backdrop(kind: Backdrop, corner: Pixels) -> impl IntoElement {
    let [top, bottom, far, near] = kind.colors();
    // Heights from the top, in parts of the box, at even steps across it.
    const FAR: [f32; 6] = [0.62, 0.44, 0.58, 0.36, 0.5, 0.42];
    const NEAR: [f32; 6] = [0.86, 0.78, 0.7, 0.8, 0.88, 0.76];
    div()
        .absolute()
        .inset_0()
        .rounded_r(corner)
        .bg(linear_gradient(
            180.,
            linear_color_stop(top, 0.),
            linear_color_stop(bottom, 1.),
        ))
        .child(
            canvas(
                |_, _, _| {},
                move |bounds, _, window, _| {
                    for (ridge, color) in [(FAR, far), (NEAR, near)] {
                        let mut path = PathBuilder::fill();
                        path.move_to(bounds.bottom_left());
                        for (at, height) in ridge.iter().enumerate() {
                            let across = at as f32 / (ridge.len() - 1) as f32;
                            path.line_to(
                                bounds.origin
                                    + point(
                                        bounds.size.width * across,
                                        bounds.size.height * *height,
                                    ),
                            );
                        }
                        let end = bounds.bottom_right();
                        path.line_to(end - point(px(0.), corner));
                        path.curve_to(end - point(corner, px(0.)), end);
                        path.close();
                        if let Ok(path) = path.build() {
                            window.paint_path(path, color);
                        }
                    }
                },
            )
            .size_full(),
        )
}

/// The tiles' edge being dragged: from where, and how wide they were.
pub(super) struct Stretching {
    from: Pixels,
    width: u16,
}

/// How wide the tiles get once the pointer has gone `by` from where it took
/// their edge at `width`: they stay in the middle of the stage, so that each
/// side moves half as far as they grow.
fn stretched(width: u16, by: f32) -> u16 {
    let wanted = f32::from(width) + 2. * by;
    let stepped = (wanted / STEP).round() * STEP;
    stepped.clamp(
        f32::from(*TILES_WIDTH.start()),
        f32::from(*TILES_WIDTH.end()),
    ) as u16
}

/// What the stage says, on a dark pill that reads on every backdrop.
fn pill(text: String) -> Div {
    div()
        .px(px(9.))
        .py(px(3.))
        .rounded(px(5.))
        .bg(hsla(0., 0., 0.05, 0.78))
        .text_size(theme::font(12.))
        .text_color(hsla(0., 0., 1., 0.94))
        .child(text)
}

impl Desktop {
    /// What is behind the monitor on the stage and on its card.
    pub(in crate::frontend) fn stage_backdrop(&self) -> Backdrop {
        self.editor.backdrop.unwrap_or(if self.nav.palette.dark {
            Backdrop::Night
        } else {
            Backdrop::Day
        })
    }

    /// The desktop's monitor on the stage.
    pub(super) fn desk_stage(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.nav.palette;
        let monitor = self.held.settings.desktop_monitor.clone();
        let strip = monitor.layout == DeskLayout::Strip;
        let stretches = !strip && monitor.style == DeskStyle::Tiles;
        let extent = self.editor.strip.clone();
        let was = extent.get();
        let picture = self.desk_picture(&monitor, extent.clone(), window, cx);
        let (width, spots, values) = (picture.width, picture.spots, picture.values);
        let grips = self.desk_grips(&monitor, &self.editor.spots.borrow());
        let shelves = self.shelves(Monitor::Desktop);
        let laid = self.laid(Monitor::Desktop, &shelves);
        // The lines of a list are taken hold of beside them.
        let beside = !strip && monitor.style != DeskStyle::Tiles;
        let mut handles = self.stage_groups(&shelves, &laid, beside, cx);
        handles.extend(self.stage_values(Monitor::Desktop, laid, cx));
        handles.extend(self.stage_seams(Monitor::Desktop, grips, cx));
        if !self.unshown(Monitor::Desktop).is_empty() {
            let plus = self.plus(cx).size(px(PLUS));
            let plus = if strip {
                let left = px(width + (ROOM - PLUS) / 2.);
                plus.left_at(left).top_0().bottom_0().my_auto()
            } else {
                plus.left_at(px((width - PLUS) / 2.)).bottom(px(-PLUS - 6.))
            };
            handles.push(plus.into_any_element());
        }
        let kept = [self.editor.spots.clone(), self.editor.values.clone()];
        let owner = cx.entity().downgrade();
        let settled = canvas(
            // Laid out, the monitor says where its devices are, and the strip
            // how large it got: what lies over them follows in the next
            // frame.
            move |bounds, window, cx| {
                let mut moved = false;
                for (kept, laid) in kept.iter().zip([&spots, &values]) {
                    let now = laid
                        .borrow()
                        .iter()
                        .map(|(reading, at)| {
                            let from = at.origin - bounds.origin;
                            (reading.clone(), Bounds::new(from, at.size))
                        })
                        .collect::<Spots>();
                    if !same_spots(&kept.borrow(), &now) {
                        kept.replace(now);
                        moved = true;
                    }
                }
                if moved || (strip && extent.get() != was) {
                    let owner = owner.clone();
                    window.defer(cx, move |_, cx| {
                        let _ = owner.update(cx, |this, cx| this.notify_editor(cx));
                    });
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0();
        let handle = stretches.then(|| {
            div()
                .id("editor-stretch")
                .absolute()
                .top_0()
                .bottom_0()
                .right(px(-16.))
                .w(px(20.))
                .flex()
                .items_center()
                .justify_center()
                .cursor_ew_resize()
                .child(
                    div()
                        .w(px(6.))
                        .h(px(34.))
                        .rounded(px(3.))
                        .border_1()
                        .border_color(hsla(0., 0., 0., 0.35))
                        .bg(p.accent),
                )
                .children(self.editor_anchor("editor-stretch"))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, event: &MouseDownEvent, _, cx| {
                        this.editor.stretching = Some(Stretching {
                            from: event.position.x,
                            width: this.held.settings.desktop_monitor.tiles_width,
                        });
                        this.notify_editor(cx);
                        cx.stop_propagation();
                    }),
                )
        });
        let monitor_box = div()
            .id("editor-monitor")
            .group(HOVERED)
            .relative()
            .flex_none()
            .w(px(width))
            .child(picture.element)
            .child(settled)
            .child(anchor_probe("editor-monitor", self.nav.anchors.clone()))
            .children(handles)
            .children(handle);
        let scroll = self.editor.stage_scroll.clone();
        let foot = if strip { ROOM } else { FOOT };
        let shown = div()
            .id("editor-stage-scroll")
            .absolute()
            .inset_0()
            .overflow_scroll()
            .track_scroll(&scroll)
            .child(
                div()
                    // As wide as the monitor and the room around it at least,
                    // so that a wider one scrolls.
                    .min_w(px(width + 2. * ROOM))
                    .w_full()
                    .min_h_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .pt(px(if strip { 12. } else { ROOM }))
                    .pb(px(foot))
                    .child(monitor_box),
            );
        let zoom = monitor.zoom;
        let says = if zoom != 100 {
            tr!("components.editor.stage.zoomed", zoom = zoom)
        } else if stretches {
            tr!("components.editor.stage.width", width = monitor.tiles_width)
        } else {
            label("components.editor.stage.actual")
        };
        let dark = p.dark;
        div()
            .relative()
            .overflow_hidden()
            .when(strip, |stage| {
                stage.h(px(STRIP_BAND)).border_b_1().border_color(p.stroke)
            })
            .when(!strip, |stage| {
                stage.size_full().border_r_1().border_color(p.stroke)
            })
            .child(backdrop(self.stage_backdrop(), px(0.)))
            .child(shown)
            .child(scrollbar::scrollbar("editor-stage-across", &scroll, dark).horizontal())
            .child(scrollbar::scrollbar("editor-stage-down", &scroll, dark))
            .child(
                self.stage_says(says, cx)
                    .absolute()
                    .left(px(12.))
                    .bottom(px(12.))
                    // Clear of the backdrops beside it.
                    .right(px(110.)),
            )
            .child(self.backdrop_choices(cx))
            .child(anchor_probe("editor-stage", self.nav.anchors.clone()))
            .into_any_element()
    }

    /// The backdrops, a round swatch each.
    fn backdrop_choices(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.nav.palette;
        let now = self.stage_backdrop();
        div()
            .absolute()
            .right(px(12.))
            .bottom(px(10.))
            .flex()
            .gap(px(6.))
            .children(Backdrop::ALL.map(|kind| {
                let on = kind == now;
                let id = SharedString::from(format!("editor-backdrop-{}", kind.key()));
                let name = label(&format!("components.editor.stage.{}", kind.key()));
                let tip = name.clone();
                Button::new(id.clone())
                    .relative()
                    .size(px(24.))
                    .rounded_full()
                    .border_2()
                    .border_color(if on { p.accent } else { hsla(0., 0., 0.5, 0.5) })
                    .bg(kind.colors()[0])
                    .role(Role::RadioButton)
                    .aria_toggled(if on { Toggled::True } else { Toggled::False })
                    .accessibility_label(name)
                    .tooltip(move |window, cx| widgets::tooltip(tip.clone(), window, cx))
                    .children(self.editor_anchor(id))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.editor.backdrop = Some(kind);
                        this.notify_editor(cx);
                    }))
            }))
    }

    /// The tiles' edge follows the pointer.
    pub(super) fn follow_stretch(
        &mut self,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(stretching) = &self.editor.stretching else {
            return;
        };
        let by = logical_x(at.x - stretching.from);
        let width = stretched(stretching.width, by);
        self.set_slide(look::Slide::Width, width, window, cx);
    }

    /// The gaps between devices follow the pointer.
    pub(super) fn follow_spread(
        &mut self,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(spreading) = &self.editor.spreading else {
            return;
        };
        let monitor = spreading.monitor;
        let gone = at - spreading.from;
        let by = match monitor {
            _ if !spreading.across => f32::from(gone.y),
            Monitor::Desktop => logical_x(gone.x),
            // The taskbar's picture is not mirrored.
            Monitor::Taskbar => f32::from(gone.x),
        };
        let slide = look::Slide::Gap(monitor, Gap::Groups);
        let (least, most, _) = slide.range();
        let width = spread(
            spreading.width,
            by,
            spreading.pull,
            least as u8..=most as u8,
        );
        self.set_slide(slide, u16::from(width), window, cx);
    }

    /// The gaps of the desktop's monitor that can be dragged, its devices
    /// lying at `spots`.
    fn desk_grips(&self, monitor: &crate::settings::DesktopMonitor, spots: &Spots) -> Vec<Grip> {
        let settings = &self.held.settings.settings;
        let Some((width, _)) = gap_widths(settings, Monitor::Desktop, Gap::Groups) else {
            return Vec::new();
        };
        let places = spots
            .iter()
            .map(|(_, at)| [at.left(), at.top(), at.right(), at.bottom()].map(f32::from))
            .collect::<Vec<_>>();
        // The matrix's lines stand under each other without one.
        let stacked = monitor.style != DeskStyle::Matrix && monitor.layout == DeskLayout::Panel;
        seams(&places, stacked, f32::from(width) + 2.)
            .into_iter()
            .map(|seam| Grip {
                rect: seam.rect,
                across: seam.across,
                pull: DESK_PULL,
            })
            .collect()
    }

    /// Whether the monitor on the stage has gaps that can be dragged.
    pub(super) fn has_seams(&self) -> bool {
        match self.editor.subject {
            Monitor::Desktop => {
                let monitor = &self.held.settings.desktop_monitor;
                let spots = self.editor.spots.borrow();
                !self.desk_grips(monitor, &spots).is_empty()
            }
            Monitor::Taskbar => !self.editor.bar.seams.is_empty(),
        }
    }

    /// How `button` over something on the stage looks: `on` while its card is
    /// open, `dragged` while it is dragged elsewhere.
    fn stage_spot(&self, button: Button, at: Bounds<Pixels>, on: bool, dragged: bool) -> Button {
        let p = self.nav.palette;
        let (edge, tint) = match (dragged, on) {
            (true, _) => (0.9, hsla(0., 0., 0.5, 0.45)),
            (_, true) => (1., p.accent.opacity(0.14)),
            _ => (0., p.accent.opacity(0.)),
        };
        button
            .absolute()
            .left_at(at.left())
            .top(at.top())
            .w(at.size.width)
            .h(at.size.height)
            .border_1()
            .when(dragged, |spot| spot.border_dashed())
            .border_color(p.accent.opacity(edge))
            .bg(tint)
            .cursor_grab()
            .when(!dragged, |spot| {
                spot.hover(move |spot| {
                    spot.border_color(p.accent.opacity(if on { 1. } else { 0.7 }))
                        .bg(p.accent.opacity(if on { 0.18 } else { 0.1 }))
                })
            })
            .focus_visible(move |spot| spot.border_2().border_color(p.accent))
            .aria_expanded(on)
    }

    /// Whether the card open is of `what`, and whether that is dragged.
    fn stage_marks(&self, what: &Subject) -> (bool, bool) {
        let card = self.editor.card.as_ref();
        (
            card.is_some_and(|card| card.is_of(what)),
            self.dragged().is_some_and(|lifting| lifting.what == *what),
        )
    }

    /// A button over each group of the desktop's monitor, under those of its
    /// values: it takes hold of the group by three dots at its top or, where
    /// the groups are lines (`beside`), before it.
    fn stage_groups(
        &self,
        shelves: &[Shelf],
        laid: &[Laid],
        beside: bool,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let p = self.nav.palette;
        let mirrored = gpui_kit::gpui::is_right_to_left_interface();
        let groups = laid.iter().map(|laid| {
            let shelf = &shelves[laid.index];
            let what = Subject::Group(shelf.id.clone());
            let (on, dragged) = self.stage_marks(&what);
            let anchor = SharedString::from(format!("stage-group-{}", shelf.id));
            let mut at = laid.at;
            if beside {
                at.size.width += px(BESIDE);
                if !mirrored {
                    at.origin.x -= px(BESIDE);
                }
            }
            let dot = || div().size(px(3.)).rounded_full().bg(p.accent);
            let dots = div()
                .absolute()
                .flex()
                .gap(px(3.))
                .map(|dots| {
                    if beside {
                        dots.flex_col().left(px(4.)).top_0().bottom_0()
                    } else {
                        dots.top(px(2.)).left_0().right_0()
                    }
                })
                .justify_center()
                .when(!on && !dragged, |dots| {
                    dots.opacity(0.)
                        .group_hover(HOVERED, |dots| dots.opacity(1.))
                })
                .children([dot(), dot(), dot()])
                .child(anchor_probe(
                    SharedString::from(format!("stage-grip-{}", shelf.id)),
                    self.nav.anchors.clone(),
                ));
            let button = Button::new(anchor.clone()).rounded(px(7.));
            let button = self.stage_spot(button, at, on, dragged).child(dots);
            let name = self.titled(Monitor::Desktop, shelf);
            self.holds(button, what.clone(), what, name, anchor, cx)
                .into_any_element()
        });
        groups.collect()
    }

    /// The name of each group of the taskbar's monitor over it, by which it
    /// is taken hold of, and ＋ after them.
    fn stage_tags(
        &self,
        shelves: &[Shelf],
        laid: &[Laid],
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let p = self.nav.palette;
        let (height, above, least) = TAG;
        let paper = hsla(0., 0., 1., 0.94);
        let mut tags = Vec::new();
        let mut last = 0_f32;
        for (at, group) in laid.iter().enumerate() {
            let shelf = &shelves[group.index];
            let [left, right] = [group.at.left(), group.at.right()].map(f32::from);
            // Each name keeps to its half of the gap beside it.
            let before = at.checked_sub(1).map(|at| f32::from(laid[at].at.right()));
            let after = laid.get(at + 1).map(|next| f32::from(next.at.left()));
            let from = before.map_or(left - PLUS / 2., |before| (before + left) / 2. + 1.);
            let to = after.map_or(right + PLUS / 2., |after| (after + right) / 2. - 1.);
            last = to;
            let what = Subject::Group(shelf.id.clone());
            let (on, dragged) = self.stage_marks(&what);
            let anchor = SharedString::from(format!("stage-group-{}", shelf.id));
            let name = self.titled(Monitor::Taskbar, shelf);
            let named = to - from >= least;
            let tip = name.clone();
            let tag = Button::new(anchor.clone())
                .absolute()
                .left(px(from))
                .top(px(-above))
                .w(px(to - from))
                .h(px(height))
                .px(px(3.))
                .gap(px(2.))
                .rounded(px(4.))
                .bg(if on {
                    p.accent
                } else {
                    hsla(0., 0., 0.05, 0.6)
                })
                .hover(move |tag| {
                    tag.bg(if on {
                        p.accent
                    } else {
                        hsla(0., 0., 0.05, 0.85)
                    })
                })
                .when(dragged, |tag| tag.opacity(0.5))
                .focus_visible(move |tag| tag.border_1().border_color(paper))
                .aria_expanded(on)
                .cursor_grab()
                .text_size(theme::font(11.))
                .text_color(paper)
                .child(
                    icon("GripIcon", paper.opacity(0.6))
                        .size(px(10.))
                        .flex_none(),
                )
                .when(named, |tag| {
                    tag.child(div().min_w_0().truncate().child(name.clone()))
                })
                .when(!named, |tag| {
                    tag.tooltip(move |window, cx| widgets::tooltip(tip.clone(), window, cx))
                });
            let tag = self.holds(tag, what.clone(), what, name, anchor, cx);
            tags.push(tag.into_any_element());
            // What the name is of.
            tags.push(
                div()
                    .absolute()
                    .left(px(left))
                    .top(px(height - above + 2.))
                    .w(px(right - left))
                    .h(px(2.))
                    .rounded(px(1.))
                    .bg(shelf.color(p))
                    .into_any_element(),
            );
        }
        if !self.unshown(Monitor::Taskbar).is_empty() {
            let plus = self.plus(cx).left(px(last + 4.)).top(px(-above));
            tags.push(plus.w(px(PLUS)).h(px(height)).into_any_element());
        }
        tags
    }

    /// A button over each value on the stage.
    fn stage_values(
        &self,
        monitor: Monitor,
        laid: Vec<Laid>,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let units = laid.into_iter().flat_map(|laid| laid.units);
        let spots = units.map(|unit| {
            let opens = Subject::Reading(unit.saved.clone());
            let (on, _) = self.stage_marks(&opens);
            let dragged = self.drags(&unit.reading);
            let anchor = SharedString::from(format!("stage-{}", unit.reading.text()));
            // The desktop's values are as small as their text: the frame
            // stands a little off it.
            let at = match monitor {
                Monitor::Desktop => unit.at.extend(Edges {
                    left: px(4.),
                    right: px(4.),
                    top: px(1.),
                    bottom: px(1.),
                }),
                Monitor::Taskbar => unit.at,
            };
            let button = Button::new(anchor.clone()).rounded(px(5.));
            let button = self.stage_spot(button, at, on, dragged);
            let name = self.full_name(&unit.reading);
            let what = Subject::Reading(unit.reading);
            self.holds(button, what, opens, name, anchor, cx)
                .into_any_element()
        });
        spots.collect()
    }

    /// A handle in each gap of `grips`.
    fn stage_seams(
        &self,
        monitor: Monitor,
        grips: Vec<Grip>,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let grips = grips.into_iter().enumerate();
        grips
            .map(|(index, grip)| self.seam_handle(monitor, index, grip, cx))
            .collect()
    }

    /// The handle of the gap `grip`: dragged, it widens all of them.
    fn seam_handle(
        &self,
        monitor: Monitor,
        index: usize,
        grip: Grip,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.nav.palette;
        let Grip {
            rect: [left, top, right, bottom],
            across,
            pull,
        } = grip;
        let dragged = self.editor.spreading.is_some();
        let (width, height) = (right - left, bottom - top);
        // A narrow gap is taken hold of beside it as well.
        let around = |room: f32| ((HOLD - room) / 2.).max(0.);
        let (aside, over) = if across {
            (around(width), 0.)
        } else {
            (0., around(height))
        };
        let id = SharedString::from(format!("editor-seam-{index}"));
        let group = id.clone();
        let (long, wide) = if across {
            (HANDLE.1.min(height), HANDLE.0)
        } else {
            (HANDLE.0, HANDLE.1.min(width))
        };
        // In a narrow gap a handle would pass for a part of the text beside
        // it, and what stands between the taskbar's devices is there already.
        let quiet = monitor == Monitor::Desktop
            || width < 2. * HANDLE.0
            || self.held.settings.taskbar_monitor.separator != Separator::None;
        let color = match monitor {
            Monitor::Desktop => p.accent.opacity(0.75),
            Monitor::Taskbar if crate::shell::taskbar_light() => hsla(0., 0., 0., 0.34),
            Monitor::Taskbar => hsla(0., 0., 1., 0.38),
        };
        let handle = div()
            .w(px(wide))
            .h(px(long))
            .rounded(px(2.))
            .bg(if dragged { p.accent } else { color })
            .group_hover(group.clone(), move |handle| handle.bg(p.accent));
        div()
            .id(id.clone())
            .group(group)
            .absolute()
            .left_at(px(left - aside))
            .top(px(top - over))
            .w(px(width + 2. * aside))
            .h(px(height + 2. * over))
            .flex()
            .items_center()
            .justify_center()
            .occlude()
            .map(|seam| {
                if across {
                    seam.cursor_ew_resize()
                } else {
                    seam.cursor_ns_resize()
                }
            })
            .when(dragged, |seam| {
                seam.child(
                    div()
                        .absolute()
                        .left(px(aside))
                        .top(px(over))
                        .w(px(width))
                        .h(px(height))
                        .bg(pattern_slash(p.accent.opacity(0.7), 1., 4.)),
                )
            })
            .child(
                div()
                    .when(quiet && !dragged, |handle| {
                        handle
                            .opacity(0.)
                            .group_hover(HOVERED, |handle| handle.opacity(1.))
                    })
                    .child(handle),
            )
            .child(anchor_probe(id, self.nav.anchors.clone()))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    let settings = &this.held.settings.settings;
                    let Some((width, _)) = gap_widths(settings, monitor, Gap::Groups) else {
                        return;
                    };
                    this.editor.spreading = Some(Spreading {
                        monitor,
                        from: event.position,
                        width,
                        across,
                        pull,
                    });
                    this.editor.said = None;
                    this.follow_hint(tour::Hint::Gap);
                    this.notify_editor(cx);
                    cx.stop_propagation();
                }),
            )
            .into_any_element()
    }

    /// What the stage says: how wide the gaps are while one is dragged, what
    /// was just done and the way back from it, or what it shows (`says`) and
    /// that it can be clicked.
    fn stage_says(&self, says: String, cx: &mut Context<Self>) -> Div {
        let line = div().flex().flex_wrap().gap(px(6.));
        if let Some(spreading) = &self.editor.spreading {
            let settings = &self.held.settings.settings;
            let width = gap_widths(settings, spreading.monitor, Gap::Groups)
                .map_or(spreading.width, |(width, _)| width);
            return line.child(pill(tr!("components.editor.stage.gap", width = width)));
        }
        if let Some(said) = &self.editor.said {
            let undo = Button::new("editor-said-undo")
                .relative()
                .h(px(20.))
                .px(px(7.))
                .rounded(px(4.))
                .bg(hsla(0., 0., 1., 0.18))
                .hover(|undo| undo.bg(hsla(0., 0., 1., 0.3)))
                .text_color(hsla(0., 0., 1., 1.))
                .text_size(theme::font(12.))
                .child(label("components.editor.undo"))
                .children(self.editor_anchor("editor-said-undo"))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.step_monitor(true, window, cx);
                }));
            return line.child(
                pill(said.clone())
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .pr(px(4.))
                    .child(undo),
            );
        }
        let shows = !self.monitor_readings(self.editor.subject).0.is_empty();
        line.child(pill(says)).when(shows, |line| {
            line.child(pill(label("components.editor.stage.click")))
        })
    }

    /// The taskbar's monitor on the stage, on a taskbar of its display.
    pub(super) fn bar_stage(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let monitor = &self.held.settings.taskbar_monitor;
        let chosen = monitor.selected_displays();
        let choices = super::super::pages::components::display_choices(&chosen, false);
        let mut display = choices
            .into_iter()
            .find(|(key, _)| *key == monitor.display)
            .map(|(_, name)| name)
            .unwrap_or_default();
        if chosen.len() > 1 {
            display.push_str(&format!(" +{}", chosen.len() - 1));
        }
        let mut image = std::mem::take(&mut self.editor.bar);
        let picture = self.bar_picture(&mut image, window);
        let scale = window.scale_factor();
        let down = |rect: &[i32; 4]| rect.map(|at| at as f32 / scale);
        let values = image
            .values
            .iter()
            .map(|(reading, rect)| {
                let [left, top, right, bottom] = down(rect);
                let from = point(px(left), px(top));
                let size = size(px(right - left), px(bottom - top));
                (reading.clone(), Bounds::new(from, size))
            })
            .collect::<Spots>();
        let width = values
            .iter()
            .map(|(_, at)| f32::from(at.right()))
            .fold(0., f32::max);
        let grips = self.bar_grips(image.seams.iter().map(down).collect());
        self.editor.bar = image;
        self.editor.values.replace(values);
        let shelves = self.shelves(Monitor::Taskbar);
        let laid = self.laid(Monitor::Taskbar, &shelves);
        let mut handles = self.stage_tags(&shelves, &laid, cx);
        handles.extend(self.stage_values(Monitor::Taskbar, laid, cx));
        handles.extend(self.stage_seams(Monitor::Taskbar, grips, cx));
        let shown = picture.map(|picture| {
            div()
                .relative()
                .flex_none()
                .group(HOVERED)
                .child(picture)
                .child(anchor_probe("editor-monitor", self.nav.anchors.clone()))
                .children(handles)
                .into_any_element()
        });
        // Fewer programs leave a wide monitor room; with none left the
        // taskbar scrolls.
        let offset = f32::from(self.bar_offset()).min(MOST_OFFSET);
        let least = width + offset + TRAY + PLUS + 4. * BAR_GAP;
        let room = f32::from(window.viewport_size().width) - least;
        let apps = (room / (APP + BAR_GAP)).floor().clamp(0., MOST_APPS) as usize;
        let scroll = self.editor.stage_scroll.clone();
        let dark = self.nav.palette.dark;
        let says = tr!("components.editor.stage.taskbar", display = display);
        div()
            .relative()
            .h(px(BAR_BAND))
            .overflow_hidden()
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .right_0()
                    .h(px(BAR_BAND - TASKBAR))
                    .overflow_hidden()
                    .child(backdrop(self.stage_backdrop(), px(0.))),
            )
            .child(
                div()
                    .id("editor-stage-scroll")
                    .absolute()
                    .inset_0()
                    .overflow_x_scroll()
                    .track_scroll(&scroll)
                    // As high as the stage, for the names over the taskbar.
                    .child(
                        div()
                            .h(px(BAR_BAND))
                            .min_w(px(least))
                            .flex()
                            .flex_col()
                            .justify_end()
                            .child(self.taskbar_band(shown, apps, false)),
                    ),
            )
            .child(scrollbar::scrollbar("editor-stage-across", &scroll, dark).horizontal())
            .child(
                self.stage_says(says, cx)
                    .absolute()
                    .left(px(12.))
                    .right(px(110.))
                    .top(px(8.)),
            )
            .child(anchor_probe("editor-stage", self.nav.anchors.clone()))
            .into_any_element()
    }

    /// The offset the taskbar's monitor has on the side it lies on.
    fn bar_offset(&self) -> u16 {
        let monitor = &self.held.settings.taskbar_monitor;
        monitor.offsets.of(self.bar_side())
    }

    /// The side of the taskbar its monitor lies on.
    fn bar_side(&self) -> TaskbarPlace {
        crate::shell::taskbar_reach().map_or_else(
            || crate::shell::taskbar_place(&self.held.settings.taskbar_monitor),
            |reach| reach.side,
        )
    }

    /// The gaps of the taskbar's monitor that can be dragged, which lie at
    /// `seams`.
    fn bar_grips(&self, seams: Vec<[f32; 4]>) -> Vec<Grip> {
        let settings = &self.held.settings.settings;
        let width = gap_widths(settings, Monitor::Taskbar, Gap::Groups);
        let width = width.map_or(0., |(width, _)| f32::from(width));
        let keeps_end = self.bar_side() == TaskbarPlace::Tray;
        let count = seams.len();
        seams
            .into_iter()
            .enumerate()
            .map(|(index, rect)| {
                // Larger text has larger gaps; what stands in a narrow one
                // widens it as well.
                let scale = if width >= 8. {
                    ((rect[2] - rect[0]) / width).clamp(0.8, 1.5)
                } else {
                    1.
                };
                Grip {
                    rect,
                    across: true,
                    pull: pull(index, count, keeps_end, scale),
                }
            })
            .collect()
    }

    /// A taskbar with `picture` of the monitor where it lies: beside the
    /// tray or at the start, as far off as its offset keeps it, and `cut`
    /// where it is wider than its room. The buttons of `apps` programs, the
    /// tray and the clock stand for themselves.
    pub(in crate::frontend) fn taskbar_band(
        &self,
        picture: Option<AnyElement>,
        apps: usize,
        cut: bool,
    ) -> Div {
        let light = crate::shell::taskbar_light();
        let side = self.bar_side();
        let offset = f32::from(self.bar_offset()).min(MOST_OFFSET);
        let stand_in = if light {
            hsla(0., 0., 0., 0.16)
        } else {
            hsla(0., 0., 1., 0.17)
        };
        let block = |width: f32, height: f32| {
            div()
                .flex_none()
                .w(px(width))
                .h(px(height))
                .rounded(px(2.))
                .bg(stand_in)
        };
        let apps = (apps > 0).then(|| {
            div()
                .flex()
                .flex_none()
                .gap(px(BAR_GAP))
                .children((0..apps).map(|_| block(APP, APP).rounded(px(5.))))
        });
        let tray = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(12.))
            .child(block(9., 9.))
            .child(block(9., 9.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_end()
                    .gap(px(6.))
                    .child(block(28., 6.))
                    .child(block(48., 6.)),
            );
        let picture = picture.map(|picture| {
            if !cut {
                return div().flex_none().child(picture);
            }
            // Cut at its end on purpose: the taskbar has more of it.
            div()
                .min_w_0()
                .overflow_hidden()
                .child(crate::frontend::crop::partly_shown(
                    picture,
                    point(true, false),
                ))
        });
        let band = div()
            .h(px(TASKBAR))
            .w_full()
            .px(px(BAR_GAP))
            .flex()
            .items_center()
            .gap(px(BAR_GAP))
            .when(cut, |band| band.overflow_hidden())
            .bg(monitors::taskbar_ground(light));
        match side {
            TaskbarPlace::Tray => band
                .children(apps)
                .child(div().flex_1().min_w_0())
                .children(picture.map(|picture| picture.mr(px(offset))))
                .child(tray),
            TaskbarPlace::Start => band
                .children(picture.map(|picture| picture.ml(px(offset))))
                .children(apps)
                .child(div().flex_1().min_w_0())
                .child(tray),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::stretched;
    use crate::settings::TILES_WIDTH;

    #[test]
    fn the_tiles_edge_keeps_to_the_pointer_within_their_limits() {
        assert_eq!(stretched(336, 0.), 336);
        assert_eq!(stretched(336, 10.), 356);
        assert_eq!(stretched(336, -9.), 320);
        assert_eq!(stretched(336, 5000.), *TILES_WIDTH.end());
        assert_eq!(stretched(336, -5000.), *TILES_WIDTH.start());
    }
}
