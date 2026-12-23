//! Interactive HSV colour picker popover for monitor custom colours.
//! Opened from a circular colour swatch button; offers a 2D
//! saturation/value square, a hue rainbow slider, and a `#RRGGBB` box.
use super::*;
use crate::frontend::layout::anchor_probe;
use crate::frontend::monitors::MonitorPatch;
use crate::frontend::state::{ColorDrag, ColorPickerState, ColorTarget};
use crate::settings::{DesktopMonitorPatch, TaskbarMonitorPatch};
use argus_core::monitors::parse_hex_color;
use gpui_kit::gpui::{linear_color_stop, linear_gradient, point, rgb};

const POPOVER_WIDTH: f32 = 224.;
const POPOVER_HEIGHT: f32 = 226.;
const MARGIN: f32 = 8.;
const SV_WIDTH: f32 = 200.;
const SV_HEIGHT: f32 = 136.;
const HUE_HEIGHT: f32 = 14.;
pub(in crate::frontend) const HEX_INPUT_KEY: &str = "color-picker-hex";

const HUE_STOPS: [(u32, u32); 6] = [
    (0xFF0000, 0xFFFF00),
    (0xFFFF00, 0x00FF00),
    (0x00FF00, 0x00FFFF),
    (0x00FFFF, 0x0000FF),
    (0x0000FF, 0xFF00FF),
    (0xFF00FF, 0xFF0000),
];

fn anchor_id(target: ColorTarget) -> &'static str {
    match target {
        ColorTarget::DesktopValue => "color-swatch-desktop-value",
        ColorTarget::TaskbarLabel => "color-swatch-taskbar-label",
        ColorTarget::TaskbarValue => "color-swatch-taskbar-value",
        ColorTarget::TaskbarItem(slot) => slot.anchor(),
    }
}

fn rgba_from_rgb([r, g, b]: [u8; 3]) -> Hsla {
    gpui_kit::gpui::rgba((u32::from(r) << 24) | (u32::from(g) << 16) | (u32::from(b) << 8) | 0xFF)
        .into()
}

fn format_hex([r, g, b]: [u8; 3]) -> String {
    format!("#{r:02X}{g:02X}{b:02X}")
}

pub(super) fn rgb_to_hsv([r, g, b]: [u8; 3]) -> (f32, f32, f32) {
    let rf = f32::from(r) / 255.;
    let gf = f32::from(g) / 255.;
    let bf = f32::from(b) / 255.;
    let max = rf.max(gf).max(bf);
    let min = rf.min(gf).min(bf);
    let delta = max - min;
    let hue = if delta <= 1e-6 {
        0.
    } else if (max - rf).abs() <= 1e-6 {
        60. * (((gf - bf) / delta).rem_euclid(6.))
    } else if (max - gf).abs() <= 1e-6 {
        60. * ((bf - rf) / delta + 2.)
    } else {
        60. * ((rf - gf) / delta + 4.)
    };
    let sat = if max <= 1e-6 { 0. } else { delta / max };
    (hue, sat, max)
}

pub(super) fn hsv_to_rgb(hue: f32, sat: f32, val: f32) -> [u8; 3] {
    let h = hue.rem_euclid(360.);
    let s = sat.clamp(0., 1.);
    let v = val.clamp(0., 1.);
    let c = v * s;
    let x = c * (1. - ((h / 60.) % 2. - 1.).abs());
    let m = v - c;
    let (r1, g1, b1) = if h < 60. {
        (c, x, 0.)
    } else if h < 120. {
        (x, c, 0.)
    } else if h < 180. {
        (0., c, x)
    } else if h < 240. {
        (0., x, c)
    } else if h < 300. {
        (x, 0., c)
    } else {
        (c, 0., x)
    };
    [
        ((r1 + m) * 255.).round().clamp(0., 255.) as u8,
        ((g1 + m) * 255.).round().clamp(0., 255.) as u8,
        ((b1 + m) * 255.).round().clamp(0., 255.) as u8,
    ]
}

impl ColorPickerState {
    fn submit_hex(&mut self, raw: &str, saved: &str, restore_invalid: bool) -> Option<String> {
        let rgb = match parse_hex_color(raw) {
            Some(rgb) => rgb,
            None if restore_invalid => parse_hex_color(saved)?,
            None => return None,
        };
        (self.hue, self.sat, self.val) = rgb_to_hsv(rgb);
        self.hex_dirty = false;
        Some(format_hex(rgb))
    }
}

impl Desktop {
    fn target_hex(&self, target: ColorTarget) -> String {
        match target {
            ColorTarget::DesktopValue => self.held.settings.desktop_monitor.value_color.clone(),
            ColorTarget::TaskbarLabel => self.held.settings.taskbar_monitor.label_color.clone(),
            ColorTarget::TaskbarValue => self.held.settings.taskbar_monitor.value_color.clone(),
            ColorTarget::TaskbarItem(slot) => self.item_color_current(slot),
        }
    }

    fn apply_target_hex(
        &mut self,
        target: ColorTarget,
        hex: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match target {
            ColorTarget::DesktopValue => {
                self.desk_look(
                    DesktopMonitorPatch {
                        value_color: Some(hex),
                        ..Default::default()
                    },
                    window,
                    cx,
                );
            }
            ColorTarget::TaskbarLabel => {
                self.change_monitor(
                    MonitorPatch::Taskbar(TaskbarMonitorPatch {
                        label_color: Some(hex.into_boxed_str()),
                        ..Default::default()
                    }),
                    window,
                    cx,
                );
            }
            ColorTarget::TaskbarValue => {
                self.change_monitor(
                    MonitorPatch::Taskbar(TaskbarMonitorPatch {
                        value_color: Some(hex.into_boxed_str()),
                        ..Default::default()
                    }),
                    window,
                    cx,
                );
            }
            ColorTarget::TaskbarItem(slot) => {
                self.save_item_color(slot.part(), Some(&hex), window, cx);
            }
        }
    }

    fn hex_input(
        &mut self,
        current: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<InputState> {
        if let Some(input) = self.overlay.inputs.get(HEX_INPUT_KEY).cloned() {
            return input;
        }
        let initial = current.to_owned();
        let input = cx.new(|cx| {
            let mut state = InputState::new(window, cx);
            state.set_value(initial, window, cx);
            state
        });
        self.subscriptions.push(cx.subscribe_in(
            &input,
            window,
            |this, state, event, window, cx| match event {
                InputEvent::Change => {
                    if let Some(picker) = this.overlay.color_picker.as_mut() {
                        picker.hex_dirty = true;
                    }
                }
                InputEvent::PressEnter { .. } => {
                    this.apply_hex_input(state, false, true, window, cx);
                }
                InputEvent::Blur => {
                    this.apply_hex_input(state, true, false, window, cx);
                }
                _ => {}
            },
        ));
        let picker_window = window.window_handle();
        let desktop = cx.weak_entity();
        let hex_input = input.downgrade();
        self.subscriptions
            .push(cx.intercept_keystrokes(move |event, window, cx| {
                let key = &event.keystroke;
                if window.window_handle() == picker_window
                    && key.key == "tab"
                    && !key.modifiers.control
                    && !key.modifiers.alt
                    && !key.modifiers.platform
                    && let Some(input) = hex_input.upgrade()
                    && input.read(cx).focus_handle(cx).is_focused(window)
                {
                    let _ = desktop.update(cx, |this, cx| {
                        this.apply_hex_input(&input, true, true, window, cx);
                    });
                }
            }));
        self.overlay
            .inputs
            .insert(HEX_INPUT_KEY.to_owned(), input.clone());
        input
    }

    fn apply_hex_input(
        &mut self,
        input: &Entity<InputState>,
        restore_invalid: bool,
        explicit: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(mut picker) = self.overlay.color_picker else {
            return;
        };
        // Blur and dismissal only submit a new edit. Enter and Tab may
        // explicitly retry a previously submitted color after a save fails.
        if !explicit && !picker.hex_dirty {
            return;
        }
        let raw = input.read(cx).value().to_string();
        let saved = self.target_hex(picker.target);
        let Some(normalized) = picker.submit_hex(&raw, &saved, restore_invalid) else {
            return;
        };
        self.overlay.color_picker = Some(picker);
        if raw != normalized {
            input.update(cx, |state, cx| {
                state.set_value(normalized.clone(), window, cx)
            });
        }
        if normalized != saved {
            self.apply_target_hex(picker.target, normalized, window, cx);
        }
        cx.notify();
    }

    pub(in crate::frontend) fn update_from_pointer(
        &mut self,
        drag: ColorDrag,
        position: gpui_kit::gpui::Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let probe_key = match drag {
            ColorDrag::Sv => "color-picker-sv",
            ColorDrag::Hue => "color-picker-hue",
        };
        let Some(bounds) = self.nav.anchors.borrow().get(probe_key).copied() else {
            return;
        };
        let width = f32::from(bounds.size.width).max(1.);
        let height = f32::from(bounds.size.height).max(1.);
        let rx = ((f32::from(position.x) - f32::from(bounds.left())) / width).clamp(0., 1.);
        let ry = ((f32::from(position.y) - f32::from(bounds.top())) / height).clamp(0., 1.);
        let Some(open) = self.overlay.color_picker.as_mut() else {
            return;
        };
        match drag {
            ColorDrag::Sv => {
                open.sat = rx;
                open.val = 1. - ry;
            }
            ColorDrag::Hue => {
                open.hue = (rx * 360.).min(359.99);
            }
        }
        let hex = format_hex(hsv_to_rgb(open.hue, open.sat, open.val));
        if let Some(input) = self.overlay.inputs.get(HEX_INPUT_KEY).cloned() {
            input.update(cx, |s, cx| s.set_value(hex, window, cx));
        }
        cx.notify();
    }

    pub(in crate::frontend) fn commit_picker_drag(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(open) = self.overlay.color_picker.as_mut() else {
            return;
        };
        if open.drag.take().is_none() {
            return;
        }
        let target = open.target;
        let hex = format_hex(hsv_to_rgb(open.hue, open.sat, open.val));
        open.hex_dirty = false;
        self.apply_target_hex(target, hex, window, cx);
        cx.notify();
    }

    pub(in crate::frontend) fn close_color_picker(
        &mut self,
        submit_input: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if submit_input && let Some(input) = self.overlay.inputs.get(HEX_INPUT_KEY).cloned() {
            self.apply_hex_input(&input, false, false, window, cx);
        }
        if let Some(picker) = self.overlay.color_picker.take() {
            // On navigation the page releases the hidden input's focus.
            if self.nav.page == Page::Components {
                self.focus_for(anchor_id(picker.target), cx)
                    .focus(window, cx);
            }
            cx.notify();
        }
    }

    /// Opens the picker for `target` from `current`, focusing the colour code
    /// box as the page's own swatches do.
    pub(super) fn open_color_picker(
        &mut self,
        target: ColorTarget,
        current: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (hue, sat, val) = parse_hex_color(&current)
            .map(rgb_to_hsv)
            .unwrap_or((145., 0.8, 0.62));
        self.overlay.color_picker = Some(ColorPickerState {
            target,
            hue,
            sat,
            val,
            drag: None,
            hex_dirty: false,
        });
        let input = self.hex_input(&current, window, cx);
        input.update(cx, |state, cx| {
            state.set_value(current, window, cx);
            state.focus(window, cx);
        });
        cx.notify();
    }

    pub(super) fn color_swatch_button(
        &self,
        target: ColorTarget,
        aria: String,
        current: &str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.nav.palette;
        let active = self
            .overlay
            .color_picker
            .is_some_and(|open| open.target == target);
        let swatch_bg = parse_hex_color(current)
            .map(rgba_from_rgb)
            .unwrap_or(p.control_face);
        let id = anchor_id(target);
        gpui_kit::base::Button::new(id)
            .track_focus(&self.focus_for(id, cx))
            .relative()
            .size(px(24.))
            .flex_none()
            .rounded_full()
            .border_2()
            .border_color(if active { p.accent } else { p.stroke_strong })
            .bg(swatch_bg)
            .cursor_pointer()
            .accessibility_label(aria)
            .hover(move |style| style.border_color(p.accent))
            .child(anchor_probe(id, self.nav.anchors.clone()))
            .on_click(cx.listener(move |this, _, window, cx| {
                if this
                    .overlay
                    .color_picker
                    .is_some_and(|open| open.target == target)
                {
                    this.close_color_picker(true, window, cx);
                    return;
                }
                let current = this.target_hex(target);
                this.open_color_picker(target, current, window, cx);
            }))
            .into_any_element()
    }

    pub(super) fn color_picker_layer(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let picker = self.overlay.color_picker?;
        let p = self.nav.palette;
        let current = if picker.drag.is_some() {
            format_hex(hsv_to_rgb(picker.hue, picker.sat, picker.val))
        } else {
            self.target_hex(picker.target).to_owned()
        };
        let viewport = window.viewport_size();
        let at = self
            .nav
            .anchors
            .borrow()
            .get(anchor_id(picker.target))
            .copied()
            .unwrap_or_default();
        let width = px(POPOVER_WIDTH).min(viewport.width - px(2. * MARGIN));
        let left = (at.right() - width)
            .min(viewport.width - width - px(MARGIN))
            .max(px(MARGIN));
        let (top, bottom) = if at.bottom() + px(6. + POPOVER_HEIGHT + MARGIN) <= viewport.height {
            (Some(at.bottom() + px(6.)), None)
        } else if at.top() >= px(6. + POPOVER_HEIGHT + MARGIN) {
            (None, Some(viewport.height - at.top() + px(6.)))
        } else {
            (Some(px(MARGIN)), None)
        };

        let pure_hue = rgba_from_rgb(hsv_to_rgb(picker.hue, 1., 1.));
        let current_bg = parse_hex_color(&current)
            .map(rgba_from_rgb)
            .unwrap_or(pure_hue);
        let sv_cursor_x = (picker.sat * SV_WIDTH - 6.).clamp(0., SV_WIDTH - 12.);
        let sv_cursor_y = ((1. - picker.val) * SV_HEIGHT - 6.).clamp(0., SV_HEIGHT - 12.);
        let hue_cursor_x = ((picker.hue / 360.) * SV_WIDTH - 7.).clamp(0., SV_WIDTH - 14.);

        let sv_box = div()
            .id("color-picker-sv-box")
            .relative()
            .w(px(SV_WIDTH))
            .h(px(SV_HEIGHT))
            .rounded(px(6.))
            .overflow_hidden()
            .border_1()
            .border_color(p.stroke_strong)
            .bg(pure_hue)
            .cursor_crosshair()
            .child(anchor_probe("color-picker-sv", self.nav.anchors.clone()))
            .child(div().absolute().inset_0().bg(linear_gradient(
                90.,
                linear_color_stop(rgb(0xFFFFFF), 0.),
                linear_color_stop(rgba(0xFFFFFF00), 1.),
            )))
            .child(div().absolute().inset_0().bg(linear_gradient(
                180.,
                linear_color_stop(rgba(0x00000000), 0.),
                linear_color_stop(rgb(0x000000), 1.),
            )))
            .child(
                div()
                    .absolute()
                    .left(px(sv_cursor_x))
                    .top(px(sv_cursor_y))
                    .size(px(12.))
                    .rounded_full()
                    .border_2()
                    .border_color(rgb(0xFFFFFF))
                    .bg(rgba(0x00000040)),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    if let Some(open) = this.overlay.color_picker.as_mut() {
                        open.drag = Some(ColorDrag::Sv);
                    }
                    this.update_from_pointer(ColorDrag::Sv, event.position, window, cx);
                    cx.stop_propagation();
                }),
            );

        let mut hue_bar = div()
            .id("color-picker-hue-bar")
            .relative()
            .w(px(SV_WIDTH))
            .h(px(HUE_HEIGHT))
            .rounded_full()
            .overflow_hidden()
            .border_1()
            .border_color(p.stroke)
            .flex()
            .cursor_pointer()
            .child(anchor_probe("color-picker-hue", self.nav.anchors.clone()));
        for (start, end) in HUE_STOPS {
            hue_bar = hue_bar.child(div().flex_1().h_full().bg(linear_gradient(
                90.,
                linear_color_stop(rgb(start), 0.),
                linear_color_stop(rgb(end), 1.),
            )));
        }
        let hue_bar = hue_bar
            .child(
                div()
                    .absolute()
                    .left(px(hue_cursor_x))
                    .top(px(0.))
                    .size(px(HUE_HEIGHT))
                    .rounded_full()
                    .border_2()
                    .border_color(rgb(0xFFFFFF))
                    .bg(pure_hue),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    if let Some(open) = this.overlay.color_picker.as_mut() {
                        open.drag = Some(ColorDrag::Hue);
                    }
                    this.update_from_pointer(ColorDrag::Hue, event.position, window, cx);
                    cx.stop_propagation();
                }),
            );

        let input = self.hex_input(&current, window, cx);
        let hex_row = div()
            .w(px(SV_WIDTH))
            .flex()
            .items_center()
            .gap(px(8.))
            .child(
                div()
                    .size(px(24.))
                    .flex_none()
                    .rounded_full()
                    .border_1()
                    .border_color(p.stroke_strong)
                    .bg(current_bg),
            )
            .child(div().flex_1().child(self.text_field(
                &input,
                widgets::input(&input),
                "#RRGGBB".into(),
                true,
                window,
                cx,
            )));

        let panel = div()
            .id("color-picker-popover")
            .absolute()
            .left_at(left)
            .when_some(top, |d, top| d.top(top))
            .when_some(bottom, |d, bottom| d.bottom(bottom))
            .w(width)
            .p(px(12.))
            .flex()
            .flex_col()
            .gap(px(10.))
            .border_1()
            .border_color(p.stroke_strong)
            .rounded(px(8.))
            .bg(widgets::solid(p.flyout))
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
            .on_scroll(|_, _, cx| cx.stop_propagation())
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" {
                    this.close_color_picker(false, window, cx);
                    cx.stop_propagation();
                }
            }))
            .child(physical(sv_box))
            .child(physical(hue_bar))
            .child(hex_row);

        Some(
            deferred(
                anchored().position(point(px(0.), px(0.))).child(
                    div()
                        .id("color-picker-layer")
                        .w(viewport.width)
                        .h(viewport.height)
                        .occlude()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, window, cx| {
                                this.close_color_picker(true, window, cx);
                                cx.stop_propagation();
                            }),
                        )
                        .on_mouse_down(
                            MouseButton::Right,
                            cx.listener(|this, _, window, cx| {
                                this.close_color_picker(true, window, cx);
                                cx.stop_propagation();
                            }),
                        )
                        .on_scroll(|_, _, cx| cx.stop_propagation())
                        .child(panel),
                ),
            )
            // The reading's picker opens over its settings box, which sits
            // just below the page's own popup layer.
            .with_priority(if matches!(picker.target, ColorTarget::TaskbarItem(_)) {
                gpui_kit::base::POPUP_PRIORITY
            } else {
                gpui_kit::base::POPUP_PRIORITY - 1
            })
            .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{ColorPickerState, ColorTarget, hsv_to_rgb};

    #[test]
    fn submitting_or_restoring_the_saved_color_resets_stale_picker_coordinates() {
        for (raw, restore_invalid) in [("#00ff00", false), ("invalid", true)] {
            let mut picker = ColorPickerState {
                target: ColorTarget::TaskbarLabel,
                hue: 0.,
                sat: 1.,
                val: 1.,
                drag: None,
                hex_dirty: true,
            };
            let saved = "#00FF00";
            let submitted = picker.submit_hex(raw, saved, restore_invalid);
            assert_eq!(submitted.as_deref(), Some(saved));
            assert_eq!(hsv_to_rgb(picker.hue, picker.sat, picker.val), [0, 255, 0]);
            assert!(!picker.hex_dirty);
        }
    }
}
