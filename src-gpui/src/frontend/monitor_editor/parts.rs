//! What the editor's settings are made of: cards of rows under quiet
//! headings, choices drawn as small pictures, toggles as chips, and sliders.
use super::*;
use crate::frontend::layout::anchor_probe;
use crate::frontend::mirror::physical;
use crate::frontend::widgets::{ButtonExt, Handler};
use gpui_kit::component::slider::Slider;

/// The least a row is high, and its sides' padding.
const ROW: f32 = 46.;
pub(super) const SIDE: f32 = 16.;
/// How far a slider's knob, with the ring around it, reaches past either
/// end.
const KNOB: f32 = 11.;
/// The room of a slider's value beside it.
const VALUE: f32 = 58.;
/// A chip's height.
pub(super) const CHIP: f32 = 28.;

/// What a style's choice shows of it: a drawing of strokes, not the monitor,
/// which is on the stage.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Picture {
    Tiles,
    Matrix,
    List,
    Curves,
    Gauges,
    Strip,
    Labels,
    Rows,
    Boxes,
    Capsules,
    Figures,
}

/// The size a picture's strokes are given in, and drawn at.
const PICTURE: (f32, f32) = (56., 36.);

type Stroke = Vec<(f32, f32)>;

fn dash(x: f32, y: f32, length: f32) -> Stroke {
    vec![(x, y), (x + length, y)]
}

fn boxed(x: f32, y: f32, width: f32, height: f32) -> Stroke {
    vec![
        (x, y),
        (x + width, y),
        (x + width, y + height),
        (x, y + height),
        (x, y),
    ]
}

/// A curve's zigzag from `x`, around `y`, `width` across.
fn wave(x: f32, y: f32, width: f32, height: f32) -> Stroke {
    [0.55, 0.3, 0.45, -0.1, 0.1, -0.35, 0.05, -0.15]
        .iter()
        .enumerate()
        .map(|(at, rise)| (x + width * at as f32 / 7., y + rise * height))
        .collect()
}

/// Part of a circle, from `from` to `to` in turns, clockwise from the right.
fn arc(x: f32, y: f32, radius: f32, from: f32, to: f32) -> Stroke {
    (0..=16)
        .map(|step| {
            let turn = (from + (to - from) * step as f32 / 16.) * std::f32::consts::TAU;
            (x + radius * turn.cos(), y + radius * turn.sin())
        })
        .collect()
}

impl Picture {
    fn strokes(self) -> Vec<Stroke> {
        match self {
            Self::Tiles => vec![
                boxed(2., 2., 23., 14.),
                boxed(31., 2., 23., 14.),
                boxed(2., 20., 23., 14.),
                boxed(31., 20., 23., 14.),
            ],
            Self::Matrix => [4., 13.5, 23., 32.5]
                .iter()
                .enumerate()
                .flat_map(|(row, &y)| {
                    let last = if row % 2 == 0 { 8. } else { 14. };
                    [dash(2., y, 12.), dash(22., y, 9.), dash(38., y, last)]
                })
                .collect(),
            Self::List => vec![
                boxed(2., 2., 52., 14.),
                boxed(2., 20., 52., 14.),
                dash(8., 9., 12.),
                dash(40., 9., 8.),
                dash(8., 27., 12.),
                dash(40., 27., 8.),
            ],
            Self::Curves => vec![wave(2., 9., 52., 13.), wave(2., 27., 52., 13.)],
            Self::Gauges => vec![
                arc(14., 21., 11., 0.375, 1.125),
                arc(42., 21., 11., 0.375, 1.125),
                vec![(14., 21.), (20., 14.)],
                vec![(42., 21.), (37., 13.5)],
            ],
            Self::Strip => vec![
                dash(4., 11., 11.),
                dash(22., 11., 11.),
                dash(40., 11., 11.),
                dash(2., 18., 52.),
                dash(4., 25., 11.),
                dash(22., 25., 11.),
                dash(40., 25., 11.),
            ],
            Self::Labels => vec![
                dash(2., 13., 11.),
                dash(18., 13., 9.),
                dash(33., 13., 11.),
                dash(48., 13., 6.),
                dash(2., 24., 11.),
                dash(18., 24., 9.),
                dash(33., 24., 11.),
                dash(48., 24., 6.),
            ],
            Self::Rows => vec![
                dash(2., 10., 10.),
                wave(17., 10., 22., 8.),
                dash(45., 10., 9.),
                dash(2., 26., 10.),
                wave(17., 26., 22., 8.),
                dash(45., 26., 9.),
            ],
            Self::Boxes => vec![
                boxed(2., 6., 23., 24.),
                boxed(31., 6., 23., 24.),
                wave(4., 21., 19., 12.),
                wave(33., 21., 19., 12.),
            ],
            Self::Capsules => {
                let capsule = |x: f32| {
                    let mut path = arc(x + 7., 18., 7., 0.25, 0.75);
                    path.extend(arc(x + 17., 18., 7., -0.25, 0.25));
                    path.push((x + 7., 25.));
                    path
                };
                vec![capsule(2.), capsule(30.)]
            }
            Self::Figures => vec![
                dash(4., 5., 8.),
                vec![(6., 13.), (9., 11.), (9., 29.)],
                vec![(15., 11.), (23., 11.), (18., 29.)],
                dash(33., 5., 8.),
                vec![(32., 12.), (39., 11.), (40., 17.), (32., 29.), (41., 29.)],
                vec![(46., 13.), (49., 11.), (49., 29.)],
            ],
        }
    }
}

/// `picture` in `color`.
fn drawn(picture: Picture, color: Hsla) -> impl IntoElement {
    div().w(px(PICTURE.0)).h(px(PICTURE.1)).child(
        canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                let mut path = PathBuilder::stroke(px(1.4));
                for stroke in picture.strokes() {
                    for (at, (x, y)) in stroke.into_iter().enumerate() {
                        let to = bounds.origin + point(px(x), px(y));
                        if at == 0 {
                            path.move_to(to);
                        } else {
                            path.line_to(to);
                        }
                    }
                }
                if let Ok(path) = path.build() {
                    window.paint_path(path, color);
                }
            },
        )
        .size_full(),
    )
}

/// One of the choices drawn as pictures.
pub(super) struct Choice {
    /// Its id, which tests know it by.
    pub id: SharedString,
    pub name: String,
    pub picture: Picture,
    pub on: bool,
    pub then: Handler,
}

impl Desktop {
    /// Where tests take hold of a control.
    pub(super) fn editor_anchor(&self, name: impl Into<SharedString>) -> Option<AnyElement> {
        self.options
            .test
            .then(|| anchor_probe(name, self.nav.anchors.clone()).into_any_element())
    }

    /// `rows` in one card, a line between each two, under `heading`.
    pub(super) fn editor_card(&self, heading: Option<String>, rows: Vec<AnyElement>) -> AnyElement {
        let p = self.nav.palette;
        let rows = rows.into_iter().enumerate().map(|(index, row)| {
            div()
                .when(index > 0, |line| line.border_t_1().border_color(p.stroke))
                .child(row)
        });
        div()
            .flex()
            .flex_col()
            .children(heading.map(|text| {
                div()
                    .mb(px(8.))
                    .text_size(theme::font(12.))
                    .text_color(p.muted)
                    .child(text)
            }))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .border_1()
                    .border_color(p.stroke)
                    .rounded(px(7.))
                    .bg(p.layer)
                    .children(rows),
            )
            .into_any_element()
    }

    /// A setting in a row: its title, what more there is to say of it, and
    /// its controls at the end, which go under them where there is no room
    /// beside.
    pub(super) fn editor_row(
        &self,
        title: String,
        desc: Option<String>,
        controls: Vec<AnyElement>,
    ) -> AnyElement {
        let p = self.nav.palette;
        div()
            .min_h(px(ROW))
            .px(px(SIDE))
            .py(px(7.))
            .flex()
            .flex_wrap()
            .items_center()
            .gap_x(px(16.))
            .gap_y(px(6.))
            .child(
                div()
                    .flex_grow(1.)
                    .flex_basis(px(if desc.is_some() { 170. } else { 96. }))
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(title)
                    .children(desc.map(|desc| {
                        div()
                            .text_size(theme::font(12.))
                            .text_color(p.muted)
                            .child(desc)
                    })),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_end()
                    .gap(px(8.))
                    .children(controls),
            )
            .into_any_element()
    }

    /// The head of a page that stands in place of the settings: the way
    /// `back` to them, and its title.
    pub(super) fn page_head(
        &self,
        id: &'static str,
        title: String,
        back: fn(&mut Desktop, &mut Context<Desktop>),
        cx: &Context<Self>,
    ) -> Div {
        let name = label("components.editor.back");
        let tip = name.clone();
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(8.))
            .child(
                self.btn_small(id, "", Some("ChevronLeft"), Tone::Ghost)
                    .relative()
                    .accessibility_label(name)
                    .tooltip(move |window, cx| widgets::tooltip(tip.clone(), window, cx))
                    .children(self.editor_anchor(id))
                    .on_click(cx.listener(move |this, _, _, cx| back(this, cx))),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_weight(theme::LABEL_WEIGHT)
                    .child(title),
            )
    }

    /// A line of a card that only says something.
    pub(super) fn editor_note(&self, text: String) -> AnyElement {
        div()
            .px(px(SIDE))
            .py(px(10.))
            .text_size(theme::font(12.))
            .text_color(self.nav.palette.muted)
            .child(text)
            .into_any_element()
    }

    /// Choices side by side, each a picture over its name.
    pub(super) fn editor_choices(
        &self,
        choices: Vec<Choice>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.nav.palette;
        div()
            .p(px(14.))
            .flex()
            .flex_wrap()
            .gap(px(8.))
            .children(choices.into_iter().map(|choice| {
                let Choice {
                    id,
                    name,
                    picture,
                    on,
                    then,
                } = choice;
                let color = if on { p.ink } else { p.muted };
                Button::new(id.clone())
                    .relative()
                    .flex_1()
                    .min_w(px(82.))
                    .min_h(px(78.))
                    .px(px(4.))
                    .py(px(8.))
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(px(6.))
                    .rounded(px(6.))
                    .border_1()
                    .border_color(if on { p.accent } else { p.stroke_strong })
                    .bg(if on {
                        p.accent.opacity(0.14)
                    } else {
                        p.control_face
                    })
                    .hover(move |card| {
                        card.bg(if on {
                            p.accent.opacity(0.18)
                        } else {
                            p.control_hover
                        })
                    })
                    .active(move |card| card.bg(p.press))
                    .role(Role::RadioButton)
                    .aria_toggled(if on { Toggled::True } else { Toggled::False })
                    .accessibility_label(name.clone())
                    .child(drawn(picture, color))
                    .child(
                        div()
                            .max_w_full()
                            .text_size(theme::font(12.))
                            .line_height(theme::line_height())
                            .text_color(color)
                            .text_center()
                            .child(name),
                    )
                    .children(self.editor_anchor(id))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if !on {
                            then(this, window, cx);
                        }
                    }))
            }))
            .into_any_element()
    }

    /// Segments that each change a monitor's settings.
    pub(super) fn monitor_segments(
        &self,
        id: impl Into<SharedString>,
        choices: Vec<(String, MonitorPatch, bool)>,
        cx: &Context<Self>,
    ) -> AnyElement {
        self.segments_moved_by(
            &self.editor.motions,
            id,
            choices
                .into_iter()
                .filter_map(|(name, patch, on)| {
                    let command = match patch {
                        MonitorPatch::Desktop(patch) => UiCommand::SetDesktopMonitor(patch),
                        MonitorPatch::Taskbar(patch) => UiCommand::SetTaskbarMonitor(patch),
                        // The limits are the components page's.
                        MonitorPatch::Thresholds(_) => return None,
                    };
                    Some((name, None, FrontendAction::Invoke(command), on))
                })
                .collect(),
            cx,
        )
    }

    /// A chip that is on or off, led by `glyph`: a pair for off and on, as
    /// wide as each other so that none of the chips moves.
    pub(in crate::frontend) fn toggle_chip(
        &self,
        id: impl Into<SharedString>,
        glyph: [&'static str; 2],
        name: String,
        on: bool,
    ) -> Button {
        let p = self.nav.palette;
        let id = id.into();
        Button::new(id)
            .relative()
            .h(px(CHIP))
            .px(px(9.))
            .flex()
            .flex_none()
            .items_center()
            .gap(px(6.))
            .rounded(px(5.))
            .border_1()
            .border_color(if on { p.accent } else { p.stroke_strong })
            .bg(if on {
                p.accent.opacity(0.12)
            } else {
                p.control_face
            })
            .hover(move |chip| {
                chip.bg(if on {
                    p.accent.opacity(0.18)
                } else {
                    p.control_hover
                })
            })
            .active(move |chip| chip.bg(p.press))
            .text_size(theme::font(13.))
            .line_height(theme::line_height())
            .whitespace_nowrap()
            .text_color(if on { p.ink } else { p.muted })
            .role(Role::CheckBox)
            .aria_toggled(if on { Toggled::True } else { Toggled::False })
            .accessibility_label(name.clone())
            .child(
                icon(glyph[usize::from(on)], if on { p.accent } else { p.faint })
                    .size(px(12.))
                    .flex_none(),
            )
            .child(name)
    }

    /// A row with a slider: `id` is where tests take hold of it, `control`
    /// what stands beside it (its value, or a box to type it in), and
    /// `reset` what puts it back, where there is anything to put back. One
    /// with a description has it over the slider, both as wide as the row.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn slider_row(
        &self,
        id: &'static str,
        title: String,
        desc: Option<String>,
        slider: &Entity<SliderState>,
        fixed: bool,
        mark: Option<AnyElement>,
        value: AnyElement,
        reset: Option<Handler>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.nav.palette;
        let anchor = SharedString::from(format!("{id}-reset"));
        let tip = label("components.taskbar.offset.reset");
        let resets = reset.is_some();
        let over = desc.is_some();
        let track = div()
            .flex_1()
            .min_w(px(120.))
            .when(!over, |track| track.max_w(px(240.)))
            .px(px(KNOB))
            .child(
                div()
                    .relative()
                    .child(
                        Slider::new(slider)
                            .disabled(fixed)
                            .bg(p.accent)
                            .text_color(p.accent)
                            .accessibility_label(title.clone()),
                    )
                    .children(mark)
                    .child(anchor_probe(id, self.nav.anchors.clone())),
            );
        let back = self
            .btn_small(anchor.clone(), "", Some("ResetIcon"), Tone::Ghost)
            .relative()
            .flex_none()
            .inert_dimmed(!resets)
            .accessibility_label(format!("{title}: {tip}"))
            .tooltip(move |window, cx| widgets::tooltip(tip.clone(), window, cx))
            .child(anchor_probe(anchor, self.nav.anchors.clone()))
            .on_click(cx.listener(move |this, _, window, cx| {
                if let Some(reset) = &reset {
                    reset(this, window, cx);
                }
                cx.notify();
            }));
        // The slider reads the pointer and the arrow keys left to right
        // (GPUI Base's layout direction stays left to right), so it is
        // drawn that way in any interface.
        let track = div().flex_1().min_w(px(150.)).child(physical(track));
        let line = div().flex().items_center().gap(px(8.));
        let row = div()
            .min_h(px(ROW))
            .pl(px(SIDE))
            .pr(px(SIDE - 4.))
            .py(px(7.));
        match desc {
            Some(desc) => row
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(title)
                .child(
                    div()
                        .text_size(theme::font(12.))
                        .text_color(p.muted)
                        .child(desc),
                )
                // The knob's overhang stands out to the text's edge.
                .child(line.ml(px(-KNOB)).child(track).child(value).child(back)),
            None => row.flex().items_center().child(
                line.w_full()
                    .child(div().flex_1().min_w(px(90.)).child(title))
                    .child(track)
                    .child(value)
                    .child(back),
            ),
        }
        .into_any_element()
    }

    /// A slider's value as text.
    pub(super) fn slider_value(&self, text: String) -> AnyElement {
        div()
            .w(px(VALUE))
            .flex_none()
            .flex()
            .justify_end()
            .text_color(self.nav.palette.muted)
            .font_features(theme::tabular())
            .child(text)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{PICTURE, Picture};

    #[test]
    fn a_pictures_strokes_stay_in_its_box() {
        for picture in [
            Picture::Tiles,
            Picture::Matrix,
            Picture::List,
            Picture::Curves,
            Picture::Gauges,
            Picture::Strip,
            Picture::Labels,
            Picture::Rows,
            Picture::Boxes,
            Picture::Capsules,
            Picture::Figures,
        ] {
            let strokes = picture.strokes();
            assert!(!strokes.is_empty());
            for (x, y) in strokes.into_iter().flatten() {
                assert!((0. ..=PICTURE.0).contains(&x), "{picture:?}: x {x}");
                assert!((0. ..=PICTURE.1).contains(&y), "{picture:?}: y {y}");
            }
        }
    }
}
