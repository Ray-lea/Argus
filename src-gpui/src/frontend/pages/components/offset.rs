//! The taskbar monitor's offset on the components page, under its place:
//! how far it keeps from the tray or from the taskbar's start, as a slider,
//! a box of pixels and "Restore default". It changes the offset of the side
//! the monitor lies on (the tray's where the taskbar's start has no room),
//! each side keeping its own. The slider reaches as far as a reading still
//! shows and marks how far every reading does (`shell::taskbar_reach`); the
//! caption under it says how much room is left, or how many readings the
//! taskbar has no room for.
use super::*;
use crate::frontend::monitors::MonitorPatch;
use crate::frontend::widgets::ButtonExt;
use crate::settings::{MAX_TASKBAR_OFFSET, TaskbarMonitorPatch, TaskbarPlace};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::slider::{Slider, SliderEvent, SliderState};

/// The box of pixels, made once and kept.
const OFFSET_BOX: &str = "taskbarOffset";
/// How far the slider reaches while the monitor's room is not known (it
/// shows nowhere).
const UNKNOWN_MOST: u16 = 600;
/// The slider's widest.
const SLIDER: f32 = 420.;

/// A text of the offset's (`components.taskbar.offset.*`).
fn wording(key: &str) -> String {
    label(&format!("components.taskbar.offset.{key}"))
}

/// What the offset's row says of `side`, its taskbar `vertical`: from what
/// it keeps the monitor, and which way it moves it.
fn words(side: TaskbarPlace, vertical: bool) -> (&'static str, &'static str) {
    match (side, vertical) {
        (TaskbarPlace::Tray, false) => ("trayDesc", "roomLeft"),
        (TaskbarPlace::Tray, true) => ("trayDesc", "roomUp"),
        (TaskbarPlace::Start, false) => ("startDesc", "roomRight"),
        (TaskbarPlace::Start, true) => ("topDesc", "roomDown"),
        (TaskbarPlace::StartButton, false) => ("startButtonDesc", "roomLeft"),
        (TaskbarPlace::StartButton, true) => ("startButtonTopDesc", "roomUp"),
    }
}

/// The pixels typed in the box, at most `MAX_TASKBAR_OFFSET`; none for
/// text that is not a whole number of them.
fn typed_offset(text: &str) -> Option<u16> {
    let digits = text.trim().trim_end_matches("px").trim_end();
    let value = digits.parse::<u32>().ok()?;
    Some(value.min(u32::from(MAX_TASKBAR_OFFSET)) as u16)
}

impl Desktop {
    /// The side whose offset the row changes: the one the monitor lies on,
    /// or the one asked for while it shows nowhere.
    fn offset_side(&self) -> TaskbarPlace {
        crate::shell::taskbar_reach()
            .map_or(self.held.settings.taskbar_monitor.place, |reach| reach.side)
    }

    /// Sets the offset of the side the monitor lies on; the monitor moves at
    /// once.
    fn set_taskbar_offset(&mut self, offset: u16, window: &mut Window, cx: &mut Context<Self>) {
        let side = self.offset_side();
        let offset = offset.min(MAX_TASKBAR_OFFSET);
        if self.held.settings.taskbar_monitor.offsets.of(side) == offset {
            return;
        }
        let patch = TaskbarMonitorPatch::offset(side, offset);
        self.change_monitor(MonitorPatch::Taskbar(patch), window, cx);
    }

    /// The slider, made once and kept: moving it moves the monitor.
    fn offset_slider(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<SliderState> {
        if let Some(slider) = self.monitors.offset_slider.clone() {
            return slider;
        }
        let slider = cx.new(|_| {
            SliderState::new()
                .min(0.)
                .max(f32::from(UNKNOWN_MOST))
                .step(1.)
        });
        self.subscriptions.push(cx.subscribe_in(
            &slider,
            window,
            |this, _, event: &SliderEvent, window, cx| {
                let (SliderEvent::Change(value) | SliderEvent::Release(value)) = event;
                let offset = value.end().round().clamp(0., f32::from(u16::MAX)) as u16;
                this.set_taskbar_offset(offset, window, cx);
            },
        ));
        self.monitors.offset_slider = Some(slider.clone());
        slider
    }

    /// The box of pixels, made once and kept: Enter or leaving it sets the
    /// offset, and text that is no number gives way to the offset again.
    fn offset_box(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Entity<InputState> {
        if let Some(input) = self.overlay.inputs.get(OFFSET_BOX).cloned() {
            return input;
        }
        let input = cx.new(|cx| InputState::new(window, cx));
        self.subscriptions.push(cx.subscribe_in(
            &input,
            window,
            |this, input, event, window, cx| {
                if !matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                    return;
                }
                let text = input.read(cx).value().to_string();
                match typed_offset(&text) {
                    Some(offset) => this.set_taskbar_offset(offset, window, cx),
                    None => {
                        let side = this.offset_side();
                        let offset = this.held.settings.taskbar_monitor.offsets.of(side);
                        input.update(cx, |state, cx| {
                            state.set_value(offset.to_string(), window, cx)
                        });
                    }
                }
                cx.notify();
            },
        ));
        self.overlay.inputs.insert(OFFSET_BOX.into(), input.clone());
        input
    }

    /// The place card: the side asked for, and under it the offset of the
    /// side the monitor lies on.
    pub(super) fn taskbar_place_card(
        &mut self,
        place: AnyElement,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> SectionCard {
        let p = self.nav.palette;
        let reach = crate::shell::taskbar_reach();
        let monitor = &self.held.settings.taskbar_monitor;
        let side = reach.map_or(monitor.place, |reach| reach.side);
        let vertical = reach.is_some_and(|reach| reach.vertical);
        let offset = monitor.offsets.of(side);
        let most = reach.map_or(UNKNOWN_MOST.max(offset), |reach| reach.most.max(1));
        let (desc, room) = words(side, vertical);

        let slider = self.offset_slider(window, cx);
        slider.update(cx, |state, cx| {
            if state.max_value() != f32::from(most) {
                let held = std::mem::replace(state, SliderState::new());
                *state = held.max(f32::from(most));
                cx.notify();
            }
            let shown = f32::from(offset.min(most));
            if (state.value().end() - shown).abs() >= 0.5 {
                state.set_value(shown, window, cx);
            }
        });
        let input = self.offset_box(window, cx);
        let typing = input.read(cx).focus_handle(cx).is_focused(window);
        if !typing && input.read(cx).value() != offset.to_string() {
            input.update(cx, |state, cx| {
                state.set_value(offset.to_string(), window, cx)
            });
        }

        // How far every reading still shows, marked under the slider where
        // the slider reaches past it.
        let tick = reach
            .and_then(|reach| reach.whole)
            .filter(|whole| *whole < most)
            .map(|whole| {
                div()
                    .absolute()
                    .left(relative(f32::from(whole) / f32::from(most)))
                    .ml(px(-1.))
                    .top(px(19.))
                    .w(px(2.))
                    .h(px(6.))
                    .rounded(px(1.))
                    .bg(p.faint)
            });
        let caption = match reach {
            None => wording("unknown"),
            Some(reach) => match reach.whole.filter(|whole| offset <= *whole) {
                Some(whole) if whole == offset => wording("farthest"),
                Some(whole) => theme::counted(
                    &format!("components.taskbar.offset.{room}"),
                    u64::from(whole - offset),
                    &[],
                ),
                None => theme::counted(
                    "components.taskbar.offset.cut",
                    crate::shell::taskbar_cut().len().max(1) as u64,
                    &[],
                ),
            },
        };
        let title = wording("title");
        let field = self.text_field(
            &input,
            widgets::input(&input).suffix(
                div()
                    .flex_none()
                    .text_size(theme::font(13.))
                    .text_color(p.muted)
                    .child(wording("unit")),
            ),
            wording("pixels").into(),
            true,
            window,
            cx,
        );
        let reset = self
            .btn(
                "setting-taskbarOffset-reset",
                wording("reset"),
                None,
                Tone::Plain,
            )
            .inert(offset == 0)
            .when(self.options.test, |button| {
                button.child(crate::frontend::layout::anchor_probe(
                    "taskbarOffset-reset",
                    self.nav.anchors.clone(),
                ))
            })
            .on_click(cx.listener(|this, _, window, cx| {
                this.set_taskbar_offset(0, window, cx);
                cx.notify();
            }));
        let body = div()
            .flex()
            .flex_col()
            .pt(px(12.))
            .border_t_1()
            .border_color(p.stroke)
            .child(div().text_size(theme::font(14.)).child(title.clone()))
            .child(
                div()
                    .text_size(theme::font(12.))
                    .text_color(p.muted)
                    .child(wording(desc)),
            )
            .child(
                div()
                    .mt(px(12.))
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(12.))
                    // The slider reads the pointer and the arrow keys left to
                    // right (GPUI Base's layout direction stays left to right),
                    // so it and its tick are drawn that way in any interface.
                    .child(physical(
                        div()
                            .relative()
                            .flex_1()
                            .min_w(px(160.))
                            .max_w(px(SLIDER))
                            .child(
                                Slider::new(&slider)
                                    .bg(p.accent)
                                    .text_color(p.accent)
                                    .accessibility_label(title.clone()),
                            )
                            .children(tick),
                    ))
                    .child(div().w(px(92.)).flex_none().child(field))
                    .child(reset),
            )
            .child(
                div()
                    .mt(px(6.))
                    .max_w(px(SLIDER))
                    .text_size(theme::font(12.))
                    .text_color(p.muted)
                    .child(caption),
            );
        let place_title = label("components.taskbar.place.title");
        let place_desc = label("components.taskbar.place.desc");
        let element = self.setting_card(
            "taskbarPlace",
            self.glyph("FitWidthIcon"),
            place_title.clone(),
            Some(place_desc.clone().into_any_element()),
            None,
            vec![place],
            Some(body.into_any_element()),
        );
        SectionCard::new(element, [place_title, place_desc, title, wording(desc)])
    }
}

#[cfg(test)]
mod tests {
    use super::typed_offset;
    use crate::settings::MAX_TASKBAR_OFFSET;

    #[test]
    fn typed_pixels_are_a_whole_number_at_most_the_most() {
        assert_eq!(typed_offset(" 24 "), Some(24));
        assert_eq!(typed_offset("24px"), Some(24));
        assert_eq!(typed_offset("24 px"), Some(24));
        assert_eq!(typed_offset("99999"), Some(MAX_TASKBAR_OFFSET));
        assert_eq!(typed_offset("-3"), None);
        assert_eq!(typed_offset("1.5"), None);
        assert_eq!(typed_offset(""), None);
    }
}
