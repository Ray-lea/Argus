//! The stage of the monitors' editor: the monitor as it is set, at the size
//! it has, over a stand-in for the desktop. A panel stands in a column beside
//! the settings, a strip or the taskbar in a band over them; neither the
//! column nor the band changes with what they show, and a monitor larger than
//! its place scrolls in it.
//!
//! A click on a device opens its settings, whose outline then marks it; the
//! tiles' right edge can be dragged.
use super::*;
use crate::frontend::layout::anchor_probe;
use crate::frontend::mirror::logical_x;
use crate::settings::{DeskStyle, TILES_WIDTH, TaskbarPlace};
use gpui_kit::gpui::{BorderStyle, linear_color_stop, linear_gradient, quad};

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
        let (width, spots) = (picture.width, picture.spots);
        let marked = self
            .editor
            .device
            .as_ref()
            .filter(|_| self.editor.tab == Tab::Content)
            .map(|device| self.device_readings(Monitor::Desktop, device))
            .unwrap_or_default();
        let outline = {
            let spots = spots.clone();
            let accent = p.accent;
            // Painted after the monitor, which has noted by then where each
            // device is.
            canvas(
                |_, _, _| {},
                move |_, _, window, _| {
                    for (reading, bounds) in spots.borrow().iter() {
                        if marked.contains(reading) {
                            window.paint_quad(quad(
                                *bounds,
                                px(7.),
                                accent.opacity(0.1),
                                px(1.5),
                                accent,
                                BorderStyle::Solid,
                            ));
                        }
                    }
                },
            )
            .absolute()
            .inset_0()
        };
        let owner = cx.entity().downgrade();
        let settled = canvas(
            // The strip says how large it got once it is laid out: its box
            // follows in the next frame.
            move |_, window, cx| {
                if strip && extent.get() != was {
                    let owner = owner.clone();
                    window.defer(cx, move |_, cx| {
                        let _ = owner.update(cx, |this, cx| this.notify_editor(cx));
                    });
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .size_0();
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
            .relative()
            .flex_none()
            .w(px(width))
            .child(picture.element)
            .child(outline)
            .child(settled)
            .child(anchor_probe("editor-monitor", self.nav.anchors.clone()))
            .children(handle)
            .cursor_pointer()
            .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                let at = event.position();
                let hit = spots
                    .borrow()
                    .iter()
                    .find(|(_, bounds)| bounds.contains(&at))
                    .map(|(reading, _)| reading.clone());
                if let Some(reading) = hit {
                    this.open_device_of(Monitor::Desktop, &reading, cx);
                }
            }));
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
                div()
                    .absolute()
                    .left(px(12.))
                    .bottom(px(12.))
                    .child(pill(says)),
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

    /// The taskbar's monitor on the stage, on a taskbar of its display.
    pub(super) fn bar_stage(&mut self, window: &mut Window) -> AnyElement {
        let monitor = &self.held.settings.taskbar_monitor;
        let choices = super::super::pages::components::display_choices(&monitor.display, false);
        let display = choices
            .into_iter()
            .find(|(key, _)| *key == monitor.display)
            .map(|(_, name)| name)
            .unwrap_or_default();
        let mut image = std::mem::take(&mut self.editor.bar);
        let shown = self.bar_picture(&mut image, window);
        self.editor.bar = image;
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
                    .absolute()
                    .left_0()
                    .right_0()
                    .bottom_0()
                    .child(self.taskbar_band(shown, 5)),
            )
            .child(div().absolute().left(px(12.)).top(px(12.)).child(pill(tr!(
                "components.editor.stage.taskbar",
                display = display
            ))))
            .child(anchor_probe("editor-stage", self.nav.anchors.clone()))
            .into_any_element()
    }

    /// A taskbar with `picture` of the monitor where it lies: beside the
    /// tray or at the start, as far off as its offset keeps it. The buttons
    /// of `apps` programs, the tray and the clock stand for themselves.
    pub(in crate::frontend) fn taskbar_band(
        &self,
        picture: Option<AnyElement>,
        apps: usize,
    ) -> Div {
        let light = crate::shell::taskbar_light();
        let monitor = &self.held.settings.taskbar_monitor;
        let reach = crate::shell::taskbar_reach();
        let side = reach.map_or_else(|| crate::shell::taskbar_place(monitor), |reach| reach.side);
        let offset = f32::from(monitor.offsets.of(side)).min(MOST_OFFSET);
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
                .gap(px(14.))
                .children((0..apps).map(|_| block(24., 24.).rounded(px(5.))))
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
        // Wider than the room it is given, the monitor is cut at its end on
        // purpose: the taskbar has more of it.
        let picture = picture.map(|picture| {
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
            .px(px(14.))
            .flex()
            .items_center()
            .gap(px(14.))
            .overflow_hidden()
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
