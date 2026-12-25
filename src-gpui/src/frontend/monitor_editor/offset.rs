//! The taskbar monitor's offset, in its editor: how far it keeps from the
//! tray or from the taskbar's start, as a slider and a box of pixels. It
//! changes the offset of the side the monitor lies on (the tray's where the
//! taskbar's start has no room), each side keeping its own. The slider
//! reaches as far as a reading still shows and marks how far every reading
//! does (`shell::taskbar_reach`); its row says how much room is left, or how
//! many readings the taskbar has no room for.
use super::*;
use crate::frontend::widgets::Handler;
use crate::settings::{MAX_TASKBAR_OFFSET, TaskbarPlace};
use gpui_kit::component::slider::SliderEvent;

/// The box of pixels, made once while the editor is open.
const OFFSET_BOX: &str = "taskbarOffset";
/// How far the slider reaches while the monitor's room is not known (it
/// shows nowhere).
const UNKNOWN_MOST: u16 = 600;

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
        crate::shell::taskbar_reach().map_or_else(
            || crate::shell::taskbar_place(&self.held.settings.taskbar_monitor),
            |reach| reach.side,
        )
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

    /// The slider, made once while the editor is open: moving it moves the
    /// monitor.
    fn offset_slider(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<SliderState> {
        if let Some(slider) = self.editor.offset.clone() {
            return slider;
        }
        let slider = cx.new(|_| {
            SliderState::new()
                .min(0.)
                .max(f32::from(UNKNOWN_MOST))
                .step(1.)
        });
        self.editor.subscriptions.push(cx.subscribe_in(
            &slider,
            window,
            |this, _, event: &SliderEvent, window, cx| {
                let (SliderEvent::Change(value) | SliderEvent::Release(value)) = event;
                let offset = value.end().round().clamp(0., f32::from(u16::MAX)) as u16;
                this.set_taskbar_offset(offset, window, cx);
            },
        ));
        self.editor.offset = Some(slider.clone());
        slider
    }

    /// The box of pixels, likewise: Enter or leaving it sets the offset, and
    /// text that is no number gives way to the offset again.
    fn offset_box(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Entity<InputState> {
        if let Some(input) = self.editor.inputs.get(OFFSET_BOX).cloned() {
            return input;
        }
        let input = cx.new(|cx| InputState::new(window, cx));
        self.editor.subscriptions.push(cx.subscribe_in(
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
        self.editor.inputs.insert(OFFSET_BOX, input.clone());
        input
    }

    /// The row of the offset of the side the monitor lies on.
    pub(super) fn offset_row(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.nav.palette;
        let reach = crate::shell::taskbar_reach();
        let monitor = &self.held.settings.taskbar_monitor;
        let side = reach.map_or_else(|| crate::shell::taskbar_place(monitor), |reach| reach.side);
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
                    .into_any_element()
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
        let reset: Option<Handler> = (offset != 0).then(|| {
            Rc::new(
                |this: &mut Desktop, window: &mut Window, cx: &mut Context<Desktop>| {
                    this.set_taskbar_offset(0, window, cx);
                },
            ) as Handler
        });
        self.slider_row(
            "taskbarOffset",
            wording("title"),
            Some(format!("{}\n{caption}", wording(desc))),
            &slider,
            false,
            tick,
            div().w(px(88.)).flex_none().child(field).into_any_element(),
            reset,
            cx,
        )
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
