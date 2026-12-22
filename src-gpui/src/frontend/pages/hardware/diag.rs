//! The interactive self-test section of the hardware center's self-check
//! panel: keyboard coverage, pointer and touchpad pads, the display colour
//! overlay, sound tones, and live sensor / wireless / port probes.
//!
//! Every reading comes from the snapshot or the device tree; only the
//! keyboard, pointer, display and sound checks wait for the person to act.
use super::*;
use argus_core::tr;
use argus_view_logic::hardware_diag::{
    self, KEY_ROWS, KeyboardTest, MouseTest, PointerButton, ProbeItem, ProbeStatus, ScreenPattern,
    SoundTone, TestKind,
};

/// Interactive self-test state kept beside the self-check panel.
#[derive(Default)]
pub(super) struct DiagState {
    pub active: Option<TestKind>,
    pub keyboard: KeyboardTest,
    pub mouse: MouseTest,
    pub touchpad: MouseTest,
    pub screen: Option<ScreenPattern>,
    pub last_sound: Option<SoundTone>,
}

fn probe_tint(status: ProbeStatus, palette: &Palette) -> Hsla {
    match status {
        ProbeStatus::Pass => palette.network,
        ProbeStatus::Warn => palette.io,
        ProbeStatus::Fail => palette.danger,
        ProbeStatus::Unavailable => palette.faint,
    }
}

fn probe_glyph(status: ProbeStatus) -> &'static str {
    match status {
        ProbeStatus::Pass => "CheckIcon",
        ProbeStatus::Warn => "WarningIcon",
        ProbeStatus::Fail => "CloseIcon",
        ProbeStatus::Unavailable => "MinusIcon",
    }
}

/// Plays a stereo test tone through the default Windows audio output using
/// `winmm!PlaySoundW` with an in-memory WAV. The buffer stays alive in a
/// static until the asynchronous playback finishes.
#[cfg(windows)]
fn play_tone(tone: SoundTone) -> bool {
    use std::sync::Mutex;
    static BUFFER: Mutex<Vec<u8>> = Mutex::new(Vec::new());
    #[link(name = "winmm")]
    unsafe extern "system" {
        fn PlaySoundW(psz_sound: *const u16, hmod: *mut core::ffi::c_void, fdw_sound: u32) -> i32;
    }
    const SND_ASYNC: u32 = 0x0001;
    const SND_NODEFAULT: u32 = 0x0002;
    const SND_MEMORY: u32 = 0x0004;
    let bytes = hardware_diag::tone_wav(tone, 880.0, 700, 44_100);
    let mut guard = match BUFFER.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    };
    *guard = bytes;
    let played = unsafe {
        PlaySoundW(
            guard.as_ptr() as *const u16,
            std::ptr::null_mut(),
            SND_ASYNC | SND_NODEFAULT | SND_MEMORY,
        )
    };
    played != 0
}

#[cfg(not(windows))]
fn play_tone(_tone: SoundTone) -> bool {
    false
}

/// A list of probe rows: status glyph, label, measured detail and outcome.
fn probe_rows(items: Vec<ProbeItem>, palette: &Palette) -> AnyElement {
    let rows: Vec<AnyElement> = items
        .into_iter()
        .map(|item| {
            let tint = probe_tint(item.status, palette);
            let glyph = probe_glyph(item.status);
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6.))
                .px(px(6.))
                .py(px(4.))
                .rounded(px(5.))
                .border_1()
                .border_color(palette.stroke.opacity(0.6))
                .bg(palette.background)
                .child(icon(glyph, tint).size(px(11.)).flex_shrink_0())
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(theme::font(10.5))
                        .text_color(palette.ink)
                        .child(label(item.label_key)),
                )
                .child(
                    div()
                        .max_w(px(120.))
                        .truncate()
                        .text_size(theme::font(10.))
                        .text_color(palette.muted)
                        .child(item.detail),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .text_size(theme::font(9.5))
                        .text_color(tint)
                        .child(label(item.status.key())),
                )
                .into_any_element()
        })
        .collect();
    div()
        .flex()
        .flex_col()
        .gap(px(3.))
        .children(rows)
        .into_any_element()
}

/// One pill in the pointer test's checklist.
fn pointer_pill(text: impl Into<SharedString>, done: bool, palette: &Palette) -> AnyElement {
    let tint = if done { palette.network } else { palette.muted };
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(3.))
        .px(px(6.))
        .py(px(2.))
        .rounded_full()
        .border_1()
        .border_color(if done { tint } else { palette.stroke })
        .bg(if done {
            palette.network.opacity(0.12)
        } else {
            palette.layer
        })
        .child(
            icon(if done { "CheckIcon" } else { "MinusIcon" }, tint)
                .size(px(9.))
                .flex_shrink_0(),
        )
        .child(
            div()
                .text_size(theme::font(9.5))
                .text_color(tint)
                .child(text.into()),
        )
        .into_any_element()
}

impl Desktop {
    /// The interactive self-test section appended to the self-check panel.
    pub(super) fn hardware_diag_body(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.nav.palette;
        let is_test = self.options.test;
        let anchors = self.nav.anchors.clone();
        let active = self.hardware.selfcheck.diag.active;

        // Tiles choosing the test.
        let mut tiles: Vec<AnyElement> = Vec::new();
        for kind in TestKind::ALL {
            let is_active = active == Some(kind);
            let tile_id = SharedString::from(format!("hardware-diag-tile-{}", kind.key()));
            tiles.push(
                div()
                    .id(tile_id.clone())
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(6.))
                    .flex_grow(1.)
                    .flex_basis(px(92.))
                    .px(px(8.))
                    .py(px(6.))
                    .rounded(px(7.))
                    .border_1()
                    .border_color(if is_active { p.accent } else { p.stroke })
                    .bg(if is_active {
                        p.accent.opacity(0.12)
                    } else {
                        p.background
                    })
                    .cursor_pointer()
                    .hover(|style| style.border_color(p.accent))
                    .when(is_test, |tile| {
                        tile.child(crate::frontend::layout::anchor_probe(
                            tile_id.clone(),
                            anchors.clone(),
                        ))
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        let diag = &mut this.hardware.selfcheck.diag;
                        if diag.active == Some(kind) {
                            diag.active = None;
                            if kind == TestKind::Screen {
                                diag.screen = None;
                            }
                        } else {
                            diag.active = Some(kind);
                            if kind == TestKind::Screen {
                                diag.screen = Some(ScreenPattern::Red);
                                this.focus_for("hardware-diag-screen", cx).focus(window, cx);
                            }
                            this.hardware.selfcheck_scroll.scroll_to_bottom();
                        }
                        cx.notify();
                    }))
                    .child(
                        icon(kind.icon_name(), if is_active { p.accent } else { p.muted })
                            .size(px(13.))
                            .flex_shrink_0(),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(theme::font(11.))
                            .text_color(if is_active { p.accent } else { p.ink })
                            .child(label(kind.title_key())),
                    )
                    .child(
                        div()
                            .size(px(6.))
                            .rounded_full()
                            .flex_shrink_0()
                            .bg(if is_active {
                                p.accent
                            } else {
                                p.faint.opacity(0.45)
                            }),
                    )
                    .into_any_element(),
            );
        }
        let grid = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .gap(px(6.))
            .children(tiles);

        let mut section = div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(
                div()
                    .text_size(theme::font(10.5))
                    .font_weight(theme::LABEL_WEIGHT)
                    .text_color(p.faint)
                    .child(label("hardware.diag.title")),
            )
            .child(grid);

        if let Some(kind) = active {
            section = section.child(self.diag_card(kind, window, cx));
        }

        section.into_any_element()
    }

    /// The expanded card of the active interactive test.
    fn diag_card(
        &mut self,
        kind: TestKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.nav.palette;
        let is_test = self.options.test;
        let anchors = self.nav.anchors.clone();
        let mut card = div()
            .flex()
            .flex_col()
            .gap(px(7.))
            .p(px(9.))
            .rounded(px(9.))
            .border_1()
            .border_color(p.accent.opacity(0.45))
            .bg(p.background)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(6.))
                    .child(icon(kind.icon_name(), p.accent).size(px(13.)))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(theme::font(11.5))
                            .font_weight(theme::LABEL_WEIGHT)
                            .text_color(p.ink)
                            .child(label(kind.title_key())),
                    ),
            )
            .child(
                div()
                    .text_size(theme::font(10.))
                    .text_color(p.muted)
                    .child(label(kind.hint_key())),
            );

        match kind {
            TestKind::Keyboard => {
                card = card.child(self.diag_keyboard(window, cx));
            }
            TestKind::Mouse => {
                card = card.child(self.diag_pointer(false, cx));
            }
            TestKind::Touchpad => {
                let devices = self.held.devices.get();
                let touchpads = hardware_diag::touchpad_devices(devices);
                let detail = if touchpads.is_empty() {
                    label("hardware.diag.touchpad.none")
                } else {
                    touchpads.join(" · ")
                };
                card = card
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(5.))
                            .child(
                                icon(
                                    if touchpads.is_empty() {
                                        "InfoIcon"
                                    } else {
                                        "CheckIcon"
                                    },
                                    if touchpads.is_empty() {
                                        p.io
                                    } else {
                                        p.network
                                    },
                                )
                                .size(px(11.)),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_size(theme::font(10.))
                                    .text_color(if touchpads.is_empty() {
                                        p.io
                                    } else {
                                        p.network
                                    })
                                    .child(detail),
                            ),
                    )
                    .child(self.diag_pointer(true, cx));
            }
            TestKind::Screen => {
                let pattern = self
                    .hardware
                    .selfcheck
                    .diag
                    .screen
                    .unwrap_or(ScreenPattern::Red);
                card = card.child(
                    div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap(px(6.))
                        .child(
                            self.btn_small(
                                "hardware-diag-screen-enter",
                                label("hardware.diag.screen.next"),
                                Some("DisplayIcon"),
                                Tone::Accent,
                            )
                            .when(is_test, |button| {
                                button.child(crate::frontend::layout::anchor_probe(
                                    "hardware-diag-screen-enter",
                                    anchors.clone(),
                                ))
                            })
                            .on_click(cx.listener(
                                |this, _, window, cx| {
                                    let diag = &mut this.hardware.selfcheck.diag;
                                    diag.screen = Some(match diag.screen {
                                        Some(pattern) => pattern.next(),
                                        None => ScreenPattern::Red,
                                    });
                                    this.focus_for("hardware-diag-screen", cx).focus(window, cx);
                                    cx.notify();
                                },
                            )),
                        )
                        .child(
                            self.btn_small(
                                "hardware-diag-screen-exit-card",
                                label("hardware.diag.screen.exit"),
                                None,
                                Tone::Plain,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.hardware.selfcheck.diag.screen = None;
                                cx.notify();
                            })),
                        )
                        .child(
                            div()
                                .text_size(theme::font(10.))
                                .text_color(p.muted)
                                .child(label(pattern.label_key())),
                        ),
                );
            }
            TestKind::Sound => {
                let last = self.hardware.selfcheck.diag.last_sound;
                let mut buttons = div().flex().flex_row().flex_wrap().gap(px(6.));
                for tone in SoundTone::ALL {
                    let button_id =
                        SharedString::from(format!("hardware-diag-sound-{}", tone.key()));
                    buttons = buttons.child(
                        self.btn_small(
                            button_id.clone(),
                            label(tone.label_key()),
                            Some("SpeakerIcon"),
                            if last == Some(tone) {
                                Tone::Accent
                            } else {
                                Tone::Plain
                            },
                        )
                        .when(is_test, |button| {
                            button.child(crate::frontend::layout::anchor_probe(
                                button_id,
                                anchors.clone(),
                            ))
                        })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if play_tone(tone) {
                                this.hardware.selfcheck.diag.last_sound = Some(tone);
                            } else {
                                this.hardware.selfcheck.diag.last_sound = None;
                            }
                            cx.notify();
                        })),
                    );
                }
                card = card.child(buttons);
                if let Some(tone) = last {
                    card = card.child(
                        div()
                            .text_size(theme::font(10.))
                            .text_color(p.accent)
                            .child(tr!(
                                "hardware.diag.sound.playing",
                                tone = label(tone.label_key())
                            )),
                    );
                }
            }
            TestKind::Sensors => {
                let items = match self.snapshot.as_deref() {
                    Some(snapshot) => hardware_diag::sensor_probes(snapshot),
                    None => hardware_diag::sensor_probes(&argus_core::Snapshot::default()),
                };
                card = card.child(probe_rows(items, &p));
            }
            TestKind::Wireless => {
                let items = hardware_diag::wireless_probes(
                    self.snapshot.as_deref(),
                    self.held.devices.get(),
                );
                card = card.child(probe_rows(items, &p));
            }
            TestKind::Ports => {
                let items = hardware_diag::port_probes(self.held.devices.get());
                card = card.child(probe_rows(items, &p));
            }
        }

        card.into_any_element()
    }

    /// The keyboard diagram with live coverage.
    fn diag_keyboard(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.nav.palette;
        let is_test = self.options.test;
        let anchors = self.nav.anchors.clone();
        let focus = self.focus_for("hardware-diag-keyboard", cx);
        let focused = focus.is_focused(window);
        let (pressed, total, complete) = {
            let test = &self.hardware.selfcheck.diag.keyboard;
            (test.pressed_count(), test.total(), test.complete())
        };

        let mut rows: Vec<AnyElement> = Vec::new();
        for row in KEY_ROWS {
            let mut keys: Vec<AnyElement> = Vec::new();
            for spec in row.iter() {
                let down = self.hardware.selfcheck.diag.keyboard.is_pressed(spec.id);
                keys.push(
                    div()
                        .flex()
                        .items_center()
                        .justify_center()
                        .flex_grow(spec.units)
                        .flex_basis(px(0.))
                        .h(px(if row.len() > 13 { 15. } else { 19. }))
                        .rounded(px(3.))
                        .border_1()
                        .border_color(if down { p.accent } else { p.stroke })
                        .bg(if down { p.accent } else { p.layer })
                        .text_size(theme::font(7.5))
                        .text_color(if down { p.background } else { p.muted })
                        .child(spec.label)
                        .into_any_element(),
                );
            }
            rows.push(
                div()
                    .flex()
                    .flex_row()
                    .w_full()
                    .gap(px(2.))
                    .children(keys)
                    .into_any_element(),
            );
        }

        div()
            .flex()
            .flex_col()
            .gap(px(5.))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(6.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(theme::font(10.))
                            .text_color(if complete { p.network } else { p.muted })
                            .child(if complete {
                                label("hardware.diag.keyboard.done").into_any_element()
                            } else {
                                tr!(
                                    "hardware.diag.keyboard.progress",
                                    done = pressed,
                                    total = total
                                )
                                .into_any_element()
                            }),
                    )
                    .child(
                        self.btn_small(
                            "hardware-diag-keyboard-reset",
                            label("hardware.diag.reset"),
                            Some("ResetIcon"),
                            Tone::Plain,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.hardware.selfcheck.diag.keyboard.reset();
                            cx.notify();
                        })),
                    ),
            )
            .child(
                div()
                    .id("hardware-diag-keyboard-pad")
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .p(px(5.))
                    .rounded(px(6.))
                    .border_1()
                    .border_color(if focused { p.accent } else { p.stroke })
                    .bg(p.background)
                    .track_focus(&focus)
                    .when(is_test, |pad| {
                        pad.child(crate::frontend::layout::anchor_probe(
                            "hardware-diag-keyboard-pad",
                            anchors.clone(),
                        ))
                    })
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, window, cx| {
                            this.focus_for("hardware-diag-keyboard", cx)
                                .focus(window, cx);
                            cx.notify();
                        }),
                    )
                    .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                        if this.hardware.selfcheck.diag.active != Some(TestKind::Keyboard) {
                            return;
                        }
                        let changed = hardware_diag::normalize_key(&event.keystroke.key)
                            .is_some_and(|id| this.hardware.selfcheck.diag.keyboard.press(id));
                        cx.stop_propagation();
                        if changed {
                            cx.notify();
                        }
                    }))
                    .on_modifiers_changed(cx.listener(
                        |this, event: &ModifiersChangedEvent, _, cx| {
                            if this.hardware.selfcheck.diag.active != Some(TestKind::Keyboard) {
                                return;
                            }
                            let m = event.modifiers;
                            let test = &mut this.hardware.selfcheck.diag.keyboard;
                            let mut changed = false;
                            for (id, down) in [
                                ("shift", m.shift),
                                ("ctrl", m.control),
                                ("alt", m.alt),
                                ("win", m.platform),
                                ("fn", m.function),
                            ] {
                                if down {
                                    changed |= test.press(id);
                                }
                            }
                            if event.capslock.on {
                                changed |= test.press("capslock");
                            }
                            if changed {
                                cx.notify();
                            }
                        },
                    ))
                    .children(rows),
            )
            .child(
                div()
                    .text_size(theme::font(9.5))
                    .text_color(if focused { p.muted } else { p.accent })
                    .child(label("hardware.diag.keyboard.focus")),
            )
            .into_any_element()
    }

    /// The pointer pad used by the mouse and touchpad tests.
    fn diag_pointer(&mut self, touchpad: bool, cx: &mut Context<Self>) -> AnyElement {
        let p = self.nav.palette;
        let test = if touchpad {
            &self.hardware.selfcheck.diag.touchpad
        } else {
            &self.hardware.selfcheck.diag.mouse
        };
        let moved = test.moved;
        let left = test.left;
        let right = test.right;
        let middle = test.middle;
        let wheel = test.wheel;
        let complete = test.complete();
        let reset_id = if touchpad {
            "hardware-diag-touchpad-reset"
        } else {
            "hardware-diag-mouse-reset"
        };
        let pad_id = if touchpad {
            "hardware-diag-touchpad-pad"
        } else {
            "hardware-diag-mouse-pad"
        };
        let mut pills = div().flex().flex_row().flex_wrap().gap(px(4.));
        pills = pills
            .child(pointer_pill(
                format!("{} {moved}", label("hardware.diag.mouse.move")),
                moved,
                &p,
            ))
            .child(pointer_pill(
                format!("{} {left}", label("hardware.diag.mouse.left")),
                left > 0,
                &p,
            ))
            .child(pointer_pill(
                format!("{} {right}", label("hardware.diag.mouse.right")),
                right > 0,
                &p,
            ))
            .child(pointer_pill(
                format!("{} {middle}", label("hardware.diag.mouse.middle")),
                middle > 0,
                &p,
            ))
            .child(pointer_pill(
                format!("{} {wheel}", label("hardware.diag.mouse.wheel")),
                wheel > 0,
                &p,
            ));

        let mut pad = div()
            .id(pad_id)
            .flex()
            .flex_col()
            .justify_center()
            .items_center()
            .gap(px(6.))
            .w_full()
            .h(px(104.))
            .p(px(8.))
            .rounded(px(8.))
            .border_1()
            .border_color(if complete { p.network } else { p.stroke })
            .bg(p.background)
            .on_mouse_move(cx.listener(move |this, _: &MouseMoveEvent, _, cx| {
                let target = if touchpad {
                    &mut this.hardware.selfcheck.diag.touchpad
                } else {
                    &mut this.hardware.selfcheck.diag.mouse
                };
                if !target.moved {
                    target.record_move();
                    cx.notify();
                }
            }))
            .on_scroll(cx.listener(move |this, event: &ScrollEvent, _, cx| {
                let lines = match event.delta {
                    ScrollDelta::Lines(delta) => delta.y,
                    ScrollDelta::Pixels(delta) => f32::from(delta.y),
                    ScrollDelta::Pages(delta) => delta.y,
                };
                let target = if touchpad {
                    &mut this.hardware.selfcheck.diag.touchpad
                } else {
                    &mut this.hardware.selfcheck.diag.mouse
                };
                let before = target.wheel;
                target.record_wheel(lines);
                cx.stop_propagation();
                if target.wheel != before {
                    cx.notify();
                }
            }))
            .child(pills)
            .child(
                div()
                    .text_size(theme::font(10.))
                    .text_color(if complete { p.network } else { p.muted })
                    .child(if complete {
                        label("hardware.diag.mouse.done")
                    } else {
                        label("hardware.diag.mouse.idle")
                    }),
            );
        for button in [MouseButton::Left, MouseButton::Right, MouseButton::Middle] {
            let pointer_button = match button {
                MouseButton::Left => PointerButton::Left,
                MouseButton::Right => PointerButton::Right,
                _ => PointerButton::Middle,
            };
            pad = pad.on_mouse_down(
                button,
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    let target = if touchpad {
                        &mut this.hardware.selfcheck.diag.touchpad
                    } else {
                        &mut this.hardware.selfcheck.diag.mouse
                    };
                    target.record_button(pointer_button, event.click_count.min(2) as u8);
                    cx.stop_propagation();
                    cx.notify();
                }),
            );
        }

        div()
            .flex()
            .flex_col()
            .gap(px(5.))
            .child(pad)
            .child(
                div().flex().flex_row().justify_end().child(
                    self.btn_small(
                        reset_id,
                        label("hardware.diag.reset"),
                        Some("ResetIcon"),
                        Tone::Plain,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if touchpad {
                            this.hardware.selfcheck.diag.touchpad.reset();
                        } else {
                            this.hardware.selfcheck.diag.mouse.reset();
                        }
                        cx.notify();
                    })),
                ),
            )
            .into_any_element()
    }

    /// The full-page display test overlay, painted above the hardware page
    /// while a pattern is active. Left click advances, right click or Esc
    /// leaves.
    pub(super) fn hardware_screen_overlay(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let pattern = self.hardware.selfcheck.diag.screen?;
        let focus = self.focus_for("hardware-diag-screen", cx);

        let backdrop = match pattern.rgb() {
            Some(color) => div()
                .size_full()
                .bg(rgb(packed_rgb(color)))
                .into_any_element(),
            None => {
                let bands: Vec<AnyElement> = (0..24)
                    .map(|index| {
                        let t = index as f32 / 23.;
                        div()
                            .flex_1()
                            .h_full()
                            .bg(hsla(t * 0.83, 0.78, 0.55, 1.))
                            .into_any_element()
                    })
                    .collect();
                div()
                    .size_full()
                    .flex()
                    .flex_row()
                    .children(bands)
                    .into_any_element()
            }
        };

        let toolbar = div()
            .absolute()
            .top(px(16.))
            .left_0()
            .right_0()
            .flex()
            .flex_row()
            .justify_center()
            .items_center()
            .gap(px(8.))
            .child(
                div()
                    .px(px(12.))
                    .py(px(5.))
                    .rounded_full()
                    .bg(hsla(0., 0., 0., 0.55))
                    .text_size(theme::font(12.))
                    .text_color(hsla(0., 0., 1., 1.))
                    .child(label(pattern.label_key())),
            )
            .child(
                self.btn_small(
                    "hardware-diag-screen-next",
                    label("hardware.diag.screen.next"),
                    Some("ArrowRightIcon"),
                    Tone::Plain,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    let diag = &mut this.hardware.selfcheck.diag;
                    if let Some(current) = diag.screen {
                        diag.screen = Some(current.next());
                    }
                    cx.notify();
                })),
            )
            .child(
                self.btn_small(
                    "hardware-diag-screen-exit",
                    label("hardware.diag.screen.exit"),
                    Some("CloseIcon"),
                    Tone::Plain,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.hardware.selfcheck.diag.screen = None;
                    cx.notify();
                })),
            );

        // The backdrop takes the clicks: left advances the pattern, right
        // leaves. The toolbar sits above it as a sibling so its buttons keep
        // their own clicks.
        let stage = div()
            .size_full()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    this.focus_for("hardware-diag-screen", cx).focus(window, cx);
                    let diag = &mut this.hardware.selfcheck.diag;
                    if let Some(current) = diag.screen {
                        diag.screen = Some(current.next());
                    }
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, _, _, cx| {
                    this.hardware.selfcheck.diag.screen = None;
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
            .child(backdrop);

        Some(
            div()
                .id("hardware-diag-screen-overlay")
                .absolute()
                .inset_0()
                .overflow_hidden()
                .track_focus(&focus)
                .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                    let diag = &mut this.hardware.selfcheck.diag;
                    let Some(current) = diag.screen else {
                        return;
                    };
                    match event.keystroke.key.to_ascii_lowercase().as_str() {
                        "escape" => diag.screen = None,
                        "space" | "enter" | "right" => diag.screen = Some(current.next()),
                        "left" => diag.screen = Some(current.previous()),
                        _ => {}
                    }
                    cx.stop_propagation();
                    cx.notify();
                }))
                .child(stage)
                .child(toolbar)
                .into_any_element(),
        )
    }
}
