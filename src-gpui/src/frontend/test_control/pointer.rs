//! Test controls that stand for the pointer: moves, presses, the wheel and
//! touch, at a point or at a remembered element.
use super::*;

impl Desktop {
    /// Dispatches the pointer input a control asks for, after the desktop
    /// has been released.
    pub(super) fn control_pointer(
        &mut self,
        control: &Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if control["pointerOutside"].as_bool() == Some(true) {
            window.defer(cx, |window, cx| {
                window.dispatch_event(
                    PlatformInput::MouseMove(MouseMoveEvent {
                        position: point(px(-1.), px(-1.)),
                        ..Default::default()
                    }),
                    cx,
                );
            });
        }
        if let Some(wheel) = control.get("wheel") {
            // A mouse-wheel notch at a point (test only): {"x":…,"y":…,"lines":…},
            // or {"pages":…} as from a wheel set to scroll one screen at a time,
            // or a touchpad packet: {"pixels":…,"pixelsX":…,"phase":"started|moved|ended"}.
            let input = if wheel.get("pages").is_some() {
                ScrollEvent::page_wheel(point(0., number(wheel, "pages") as f32))
            } else if wheel.get("pixels").is_some() || wheel.get("pixelsX").is_some() {
                ScrollEvent {
                    delta: ScrollDelta::Pixels(point(
                        px(number(wheel, "pixelsX") as f32),
                        px(number(wheel, "pixels") as f32),
                    )),
                    ..Default::default()
                }
            } else {
                ScrollEvent {
                    delta: ScrollDelta::Lines(point(
                        number(wheel, "linesX") as f32,
                        number(wheel, "lines") as f32,
                    )),
                    ..Default::default()
                }
            };
            let touch_phase = match wheel["phase"].as_str() {
                Some("started") => TouchPhase::Started,
                Some("ended") => TouchPhase::Ended,
                _ => TouchPhase::Moved,
            };
            let event = ScrollEvent {
                position: point(px(number(wheel, "x") as f32), px(number(wheel, "y") as f32)),
                modifiers: Modifiers {
                    shift: boolean(wheel, "shift"),
                    ..Default::default()
                },
                touch_phase,
                ..input
            };
            window.defer(cx, move |window, cx| {
                if let Some(ms) = scrollbar::trace_ms() {
                    println!("{}", json!({"event":"wheel","ms":ms}));
                }
                window.dispatch_event(PlatformInput::Scroll(event), cx);
            });
        }
        if let Some(pinch) = control.get("pinch") {
            // A touchpad pinch at a point (test only): {"x":…,"y":…,"delta":…,"phase":…},
            // a delta of 0.1 spreading the fingers by a tenth.
            let event = PinchEvent {
                position: point(px(number(pinch, "x") as f32), px(number(pinch, "y") as f32)),
                delta: number(pinch, "delta") as f32,
                modifiers: Modifiers::default(),
                phase: match pinch["phase"].as_str() {
                    Some("started") => TouchPhase::Started,
                    Some("ended") => TouchPhase::Ended,
                    _ => TouchPhase::Moved,
                },
            };
            window.defer(cx, move |window, cx| {
                window.dispatch_event(PlatformInput::Pinch(event), cx);
            });
        }
        if self.options.fixture.is_some()
            && let Some(wheel) = control.get("menuWheel")
            && let Some(position) =
                self.scrollable_menu_center(wheel["surface"].as_str().unwrap_or("submenu"))
        {
            let event = ScrollEvent {
                position,
                delta: ScrollDelta::Lines(point(0., number(wheel, "lines") as f32)),
                modifiers: Modifiers::default(),
                touch_phase: TouchPhase::Moved,
                source: ScrollSource::Pointer,
            };
            window.defer(cx, move |window, cx| {
                window.dispatch_event(PlatformInput::Scroll(event), cx);
            });
        }
        if let Some(ms) = control["scrollTrace"].as_u64() {
            // Print every scrollbar's offset and thumb on each frame (test only).
            scrollbar::trace(ms);
            window.refresh();
        }
        if let Some(mouse) = control.get("mouse") {
            // A left-button pointer step at a point (test only): {"type":"move|down|up","x":…,"y":…}.
            let position = point(px(number(mouse, "x") as f32), px(number(mouse, "y") as f32));
            let button = if mouse["button"].as_str() == Some("right") {
                MouseButton::Right
            } else {
                MouseButton::Left
            };
            let input = match mouse["type"].as_str() {
                Some("down") => PlatformInput::MouseDown(MouseDownEvent {
                    position,
                    button,
                    click_count: 1,
                    ..Default::default()
                }),
                Some("up") => PlatformInput::MouseUp(MouseUpEvent {
                    position,
                    button,
                    click_count: 1,
                    ..Default::default()
                }),
                Some("drag") => PlatformInput::MouseMove(MouseMoveEvent {
                    position,
                    pressed_button: Some(button),
                    ..Default::default()
                }),
                _ => PlatformInput::MouseMove(MouseMoveEvent {
                    position,
                    ..Default::default()
                }),
            };
            window.defer(cx, move |window, cx| {
                window.dispatch_event(input, cx);
            });
        }
        if let Some(bounds) = control["hoverChart"]
            .as_str()
            .and_then(|id| self.chart_bounds(id))
            .or_else(|| {
                control["hoverHeader"]
                    .as_str()
                    .and_then(|id| self.table_chrome.header_bounds.borrow().get(id).copied())
            })
        {
            let fraction = |index| {
                control["hoverAt"][index]
                    .as_f64()
                    .unwrap_or(0.5)
                    .clamp(0., 1.) as f32
            };
            let position = bounds.origin
                + point(
                    bounds.size.width * fraction(0),
                    bounds.size.height * fraction(1),
                );
            // Dispatch after releasing Desktop; hover listeners may update it.
            window.defer(cx, move |window, cx| {
                window.dispatch_event(
                    PlatformInput::MouseMove(MouseMoveEvent {
                        position,
                        ..Default::default()
                    }),
                    cx,
                );
            });
        }
        // Pointer input at a remembered element (`ui.anchors`): hover its
        // middle, click it, or drag it to a fraction of another's height.
        let anchor = |name: &Value| {
            name.as_str().and_then(|name| {
                self.nav
                    .anchors
                    .borrow()
                    .get(&SharedString::from(name.to_owned()))
                    .copied()
            })
        };
        let mut pointer = Vec::new();
        let moved = |position, pressed| {
            PlatformInput::MouseMove(MouseMoveEvent {
                position,
                pressed_button: pressed,
                ..Default::default()
            })
        };
        let press = |position, down: bool| {
            if down {
                PlatformInput::MouseDown(MouseDownEvent {
                    position,
                    button: MouseButton::Left,
                    click_count: 1,
                    ..Default::default()
                })
            } else {
                PlatformInput::MouseUp(MouseUpEvent {
                    position,
                    button: MouseButton::Left,
                    click_count: 1,
                    ..Default::default()
                })
            }
        };
        if let Some(bounds) = anchor(&control["hoverAnchor"]) {
            pointer.push(moved(bounds.center(), None));
        }
        // Presses act on what they reach, as keys do: with a fixture only, where
        // commands to processes and the system are not carried out (`request`).
        let presses = self.options.fixture.is_some();
        if presses && let Some(click) = control.get("menuClick") {
            let surface = click["surface"].as_str().unwrap_or("submenu");
            let item_index = click["index"].as_u64().unwrap_or(0) as usize;
            if let Some(position) = self.scrollable_menu_item_center(surface, item_index) {
                pointer.extend([
                    moved(position, None),
                    press(position, true),
                    press(position, false),
                ]);
            }
        }
        if presses && let Some(bounds) = anchor(&control["clickAnchor"]) {
            let at = bounds.center();
            pointer.extend([moved(at, None), press(at, true), press(at, false)]);
        }
        if presses
            && let (Some(from), Some(to)) = (
                anchor(&control["dragAnchor"][0]),
                anchor(&control["dragAnchor"][1]),
            )
        {
            let fraction = control["dragAnchor"][2].as_f64().unwrap_or(0.5) as f32;
            let start = from.center();
            let end = point(to.center().x, to.top() + to.size.height * fraction);
            pointer.extend([moved(start, None), press(start, true)]);
            for step in 1..=8 {
                let t = step as f32 / 8.;
                pointer.push(moved(start + (end - start) * t, Some(MouseButton::Left)));
            }
            pointer.push(press(end, false));
        }
        // One step of a slower gesture: a hover, down, a move holding the button or
        // up, at the middle of a remembered element (or `header:<key>`, or the
        // table's `row:<index>`) moved by `dx`, `dy`. Without `at`, it is measured
        // from where the gesture began, so a drag reads the same however the
        // element moves under it.
        let touch = control.get("touch");
        let step = touch.unwrap_or(&control["pointer"]);
        let target = step["at"]
            .as_str()
            .and_then(|name| {
                if let Some(key) = name.strip_prefix("header:") {
                    self.table_chrome.header_bounds.borrow().get(key).copied()
                } else if let Some(index) = name.strip_prefix("row:") {
                    self.row_bounds(index.parse().ok()?, cx)
                } else if name == "about-scroll" {
                    Some(self.nav.about_scroll.bounds())
                } else {
                    anchor(&step["at"])
                }
            })
            .map(|bounds| {
                let fraction =
                    |axis| step["fraction"][axis].as_f64().unwrap_or(0.5).clamp(0., 1.) as f32;
                bounds.origin
                    + point(
                        bounds.size.width * fraction(0),
                        bounds.size.height * fraction(1),
                    )
            })
            .or_else(|| {
                let at = step["at"].as_array().filter(|at| at.len() == 2)?;
                Some(point(
                    px(at[0].as_f64()? as f32),
                    px(at[1].as_f64()? as f32),
                ))
            });
        if target.is_some() {
            self.nav.gesture_origin.set(target);
        }
        if step.is_object()
            && let Some(origin) = target.or(self.nav.gesture_origin.get())
        {
            let at = origin
                + point(
                    px(step["dx"].as_f64().unwrap_or(0.) as f32),
                    px(step["dy"].as_f64().unwrap_or(0.) as f32),
                );
            if touch.is_some() && presses {
                let id = TouchId(step["id"].as_u64().unwrap_or(1));
                let event = |phase| {
                    PlatformInput::Touch(TouchEvent {
                        id,
                        phase,
                        position: at,
                        ..Default::default()
                    })
                };
                match step["event"].as_str() {
                    Some("down") => pointer.push(event(TouchPhase::Started)),
                    Some("up") => pointer.push(event(TouchPhase::Ended)),
                    Some("cancel") => pointer.push(event(TouchPhase::Cancelled)),
                    Some("tap") => {
                        pointer.extend([event(TouchPhase::Started), event(TouchPhase::Ended)])
                    }
                    Some("move") => pointer.push(event(TouchPhase::Moved)),
                    _ => {}
                }
            } else if touch.is_none() {
                match step["event"].as_str() {
                    Some("hover") => pointer.push(moved(at, None)),
                    _ if !presses => {}
                    // A right press and release, as opens a context menu.
                    Some("context") => pointer.extend([
                        moved(at, None),
                        PlatformInput::MouseDown(MouseDownEvent {
                            position: at,
                            button: MouseButton::Right,
                            click_count: 1,
                            ..Default::default()
                        }),
                        PlatformInput::MouseUp(MouseUpEvent {
                            position: at,
                            button: MouseButton::Right,
                            click_count: 1,
                            ..Default::default()
                        }),
                    ]),
                    // `clicks` 2: the second press of a double-click, held.
                    Some("down") => pointer.push(PlatformInput::MouseDown(MouseDownEvent {
                        position: at,
                        button: MouseButton::Left,
                        click_count: step["clicks"].as_u64().map_or(1, |clicks| clicks as usize),
                        ..Default::default()
                    })),
                    // `clicks` 2: the release that ends a double-click.
                    Some("up") => pointer.push(PlatformInput::MouseUp(MouseUpEvent {
                        position: at,
                        button: MouseButton::Left,
                        click_count: step["clicks"].as_u64().map_or(1, |clicks| clicks as usize),
                        ..Default::default()
                    })),
                    // A second click in place, as the platform reports one.
                    Some("double") => pointer.extend([
                        moved(at, None),
                        press(at, true),
                        press(at, false),
                        PlatformInput::MouseDown(MouseDownEvent {
                            position: at,
                            button: MouseButton::Left,
                            click_count: 2,
                            ..Default::default()
                        }),
                        PlatformInput::MouseUp(MouseUpEvent {
                            position: at,
                            button: MouseButton::Left,
                            click_count: 2,
                            ..Default::default()
                        }),
                    ]),
                    _ => pointer.push(moved(at, Some(MouseButton::Left))),
                }
            }
        }
        // `modifiers` ("ctrl", "shift", "ctrl-shift" or "alt"): the keys held
        // through the step, as a Ctrl or Shift click on the process list picks
        // rows and an Alt click in the core picker a single thread.
        // They are let go after what the step's input set off has run, as a
        // key's release comes as input of its own: a table reports a click to
        // the desktop after the input that made it.
        let changed = |modifiers| {
            PlatformInput::ModifiersChanged(ModifiersChangedEvent {
                modifiers,
                capslock: Default::default(),
            })
        };
        let mut held = false;
        if touch.is_none()
            && !pointer.is_empty()
            && let Some(keys) = step["modifiers"].as_str()
        {
            let modifiers = Modifiers {
                control: keys.contains("ctrl"),
                shift: keys.contains("shift"),
                alt: keys.contains("alt"),
                ..Default::default()
            };
            for input in &mut pointer {
                match input {
                    PlatformInput::MouseDown(event) => event.modifiers = modifiers,
                    PlatformInput::MouseUp(event) => event.modifiers = modifiers,
                    PlatformInput::MouseMove(event) => event.modifiers = modifiers,
                    _ => {}
                }
            }
            pointer.insert(0, changed(modifiers));
            held = true;
        }
        if !pointer.is_empty() {
            window.defer(cx, move |window, cx| {
                for input in pointer {
                    window.dispatch_event(input, cx);
                }
                if held {
                    window.defer(cx, move |window, cx| {
                        window.dispatch_event(changed(Modifiers::default()), cx);
                    });
                }
            });
            // An idle window would hold the input until its next frame.
            window.refresh();
        }
    }
}
