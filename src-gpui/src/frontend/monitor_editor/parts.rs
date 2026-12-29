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
                        MonitorPatch::Desktop(patch) => UiCommand::SetDesktopMonitor(patch.into()),
                        MonitorPatch::Taskbar(patch) => UiCommand::SetTaskbarMonitor(patch.into()),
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
