//! Test-only control: `--test` instances read JSON lines that switch pages,
//! drive the pointer and keyboard through the normal dispatch path, and print
//! what the interface laid out. Never reachable outside test mode.
use super::*;
mod memory;
impl Desktop {
    /// Routes JSON test-control preference commands onto typed `FrontendAction`
    /// variants when they represent UI actions rather than saved preferences.
    fn dispatch_test_preference(
        &mut self,
        key: &str,
        value: Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let action = match key {
            "fitProcessColumn" => {
                let Some(col) = value.as_str() else { return };
                FrontendAction::FitProcessColumn(col.to_owned())
            }
            "processColumnsReset" => FrontendAction::ProcessColumnsReset,
            "processSort" => {
                let Some(col) = value["key"].as_str() else {
                    return;
                };
                FrontendAction::ProcessSort {
                    key: col.to_owned(),
                    desc: value["desc"].as_bool().unwrap_or(false),
                }
            }
            "toggleProcessColumn" => {
                let Some(col) = value.as_str() else { return };
                FrontendAction::ToggleProcessColumn(col.to_owned())
            }
            "columnsCategory" => {
                FrontendAction::ColumnsCategory(value.as_str().unwrap_or("all").to_owned())
            }
            "finishOnboarding" => FrontendAction::FinishOnboarding,
            "configurePrivilege" => FrontendAction::ConfigurePrivilege,
            "refreshDiskDetails" => {
                let Some(index) = value.as_u64() else { return };
                FrontendAction::RefreshDiskDetails(index)
            }
            "watchProcess" => FrontendAction::WatchProcess(value),
            "goToService" => {
                let Some(name) = value.as_str() else { return };
                FrontendAction::GoToService(name.to_owned())
            }
            "clearSearch" => FrontendAction::ClearSearch,
            "revealProcess" => FrontendAction::RevealProcess(value),
            "ruleToggle" => FrontendAction::RuleToggle(value),
            "ruleDelete" => FrontendAction::RuleDelete(value),
            "openDetails" => FrontendAction::OpenDetails(value.as_str().map(str::to_owned)),
            "deleteNote" => {
                let Some(id) = value.as_str() else { return };
                FrontendAction::DeleteNote(id.to_owned())
            }
            "pin" => FrontendAction::Pin(value.as_str().map(str::to_owned)),
            "settingsSection" => {
                FrontendAction::SettingsSection(value.as_str().unwrap_or_default().to_owned())
            }
            "historyPage" => {
                FrontendAction::HistoryPage(value.as_str().unwrap_or("system").to_owned())
            }
            pages::performance::rail::HIDE => FrontendAction::SetDeviceHidden(value),
            pages::performance::rail::RESTORE => FrontendAction::RestoreDevices,
            pages::performance::rail::DISK_ORDER => FrontendAction::SetDiskOrder(
                pages::performance::rail::DiskOrder::parse(value.as_str().unwrap_or_default()),
            ),
            pages::performance::rail::RESET_ORDER => FrontendAction::ResetDeviceOrder,
            _ if key.starts_with("filter.") => {
                self.set_filter(&key[7..], value.as_str().unwrap_or("all"), cx);
                cx.notify();
                return;
            }
            _ if key.starts_with("dialog.") => {
                if let Some(modal) = &mut self.overlay.modal {
                    if !modal.args.is_object() {
                        modal.args = json!({});
                    }
                    modal.args[&key[7..]] = value;
                }
                cx.notify();
                return;
            }
            _ => {
                self.preference(key, value, window, cx);
                return;
            }
        };
        self.act(action, window, cx);
    }

    /// Prints `ui-settled` once the instance has nothing left to do: no
    /// command awaiting its answer and no shown window with a frame to draw
    /// or present, at three checks in a row 16 ms apart; or after `within` ms
    /// with `settled: false`. A hidden window (the tray's flyouts made ahead
    /// of use, the main window in the tray) draws nothing until shown, so its
    /// demand does not count. Nor does a timer that will change the interface
    /// later (a hover card's delay, a tooltip's): the steps wait for those
    /// themselves.
    fn settle(&mut self, label: String, within: u64, window: &mut Window, cx: &mut Context<Self>) {
        let started = Instant::now();
        let within = std::time::Duration::from_millis(within);
        cx.spawn_in(window, async move |this, cx| {
            let mut quiet = 0;
            loop {
                smol::Timer::after(std::time::Duration::from_millis(16)).await;
                let Ok(busy) = this.update_in(cx, |this, window, cx| {
                    let main = window.window_handle();
                    let drawing =
                        |window: &Window| window.is_visible() && window.has_frame_demand();
                    !this.pending.is_empty()
                        || drawing(window)
                        || cx.windows().into_iter().any(|other| {
                            other != main
                                && other
                                    .update(cx, |_, window, _| drawing(window))
                                    .unwrap_or(false)
                        })
                }) else {
                    return;
                };
                quiet = if busy { 0 } else { quiet + 1 };
                let waited = started.elapsed();
                if quiet >= 3 || waited >= within {
                    println!(
                        "{}",
                        json!({"event":"ui-settled","label":label,"settled":quiet >= 3,
                            "ms":waited.as_millis() as u64})
                    );
                    return;
                }
            }
        })
        .detach();
    }

    pub(in crate::frontend) fn test_control(
        &mut self,
        control: &Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Asked on its own line after the controls it waits for, which are
        // then already applied; answering it changes nothing.
        if let Some(label) = control["settle"].as_str() {
            let within = control["within"].as_u64().unwrap_or(5000);
            self.settle(label.to_owned(), within, window, cx);
            return;
        }
        if self.options.fixture.is_some()
            && let Some(fields) = control["formValues"].as_object()
        {
            // A dialog's fields, or the page's own boxes (`historyReadingSearch`).
            for (key, value) in fields {
                let input = self
                    .overlay
                    .forms
                    .get(key)
                    .or_else(|| self.overlay.inputs.get(key))
                    .cloned();
                if let (Some(input), Some(value)) = (input, value.as_str()) {
                    input.update(cx, |state, cx| state.set_value(value, window, cx));
                }
            }
        }
        // The tray's flyouts, opened where the shell would put them but never
        // activated: "card", "panel", "warm" to make their window ahead of
        // use, or anything else to close them.
        // The right button going down on the tray icon, before a right
        // click (`trayFlyout: "panel"`) that follows it.
        if control["trayPress"].as_bool() == Some(true) {
            crate::shell::mark_right_press();
        }
        // The pointer resting on the tray icon ("rest") or leaving it
        // ("leave"), as the shell reports it: the hover card waits first.
        if let Some(hover) = control["trayHover"].as_str() {
            crate::shell::tray_hover(&self.host, hover == "rest");
        }
        if let Some(flyout) = control.get("trayFlyout") {
            let anchor = json!(crate::shell::sample_anchor());
            match flyout.as_str() {
                Some("card") => {
                    self.tray_card(true, serde_json::from_value(anchor).ok(), window, cx)
                }
                Some("panel") => {
                    if let Ok(anchor) = serde_json::from_value::<crate::shell::Anchor>(anchor) {
                        self.tray_flyout(super::tray::Kind::Panel, anchor, window, cx);
                    }
                }
                Some("warm") => self.warm_tray(window, cx),
                _ => {
                    self.tray_card(false, None, window, cx);
                    self.close_tray_panel(cx);
                }
            }
        }
        // The monitors' settings, through the commands the components page
        // sends; a test instance's taskbar monitor sits on its stand-in.
        if let Some(change) = control.get("desktopMonitor")
            && let Ok(patch) =
                serde_json::from_value::<crate::settings::DesktopMonitorPatch>(change.clone())
        {
            self.request(
                crate::app_command::AppCommand::SetDesktopMonitor(patch),
                Some("settings"),
                crate::app_command::RequestMeta::default(),
                window,
                cx,
            );
        }
        // Displays of the test's own in place of the system's (an empty
        // list, or none, for the system's): the components page and the
        // panel list them, and the taskbar monitor gets a stand-in taskbar
        // for each.
        if let Some(displays) = control.get("taskbarDisplays") {
            let displays =
                serde_json::from_value::<Vec<crate::shell::displays::Display>>(displays.clone())
                    .ok()
                    .filter(|displays| !displays.is_empty());
            crate::shell::displays::set_test(displays);
            self.sync_monitors(Some(window), cx);
        }
        // The edge of the primary display the stand-in taskbars are on
        // ("bottom", "top", "left", "right"): a vertical one on the left or
        // right.
        if let Some(edge) = control.get("taskbarEdge") {
            assert!(
                edge.as_str()
                    .is_some_and(crate::shell::set_test_taskbar_edge),
                "no taskbar edge {edge}"
            );
        }
        if let Some(change) = control.get("taskbarMonitor")
            && let Ok(patch) =
                serde_json::from_value::<crate::settings::TaskbarMonitorPatch>(change.clone())
        {
            self.request(
                crate::app_command::AppCommand::SetTaskbarMonitor(patch),
                Some("settings"),
                crate::app_command::RequestMeta::default(),
                window,
                cx,
            );
        }
        // An item of the desktop monitor's menu, as if chosen: the ones
        // that change its settings.
        if let Some(item) = control["desktopMonitorMenu"].as_str() {
            use crate::native_runtime::{DeskMenuAction, DesktopMonitorEvent};
            let action = match item {
                "topmost" => Some(DeskMenuAction::Topmost),
                "locked" => Some(DeskMenuAction::Locked),
                "hide" => Some(DeskMenuAction::Hide),
                "look:strip" => Some(DeskMenuAction::LookStrip),
                look if look.starts_with("look:") => {
                    serde_json::from_value::<crate::settings::DeskStyle>(json!(&look[5..]))
                        .ok()
                        .map(DeskMenuAction::LookPanel)
                }
                _ => None,
            };
            if let Some(action) = action {
                self.desktop_monitor_event(&DesktopMonitorEvent::Menu(action), window, cx);
            }
        }
        // The taskbar monitor's panel, opened over the monitor on its
        // stand-in but never activated ("open"), closed ("close"), or one of
        // its controls as if used, by its key ("style:curves",
        // "reading:gpu@<device>", "settings", "hide").
        match control["taskbarPanel"].as_str() {
            Some("open") => {
                let anchor = crate::shell::taskbar_monitor_anchor().expect("taskbar monitor shown");
                self.tray_flyout(super::tray::Kind::Monitor, anchor, window, cx);
            }
            Some("close") => self.close_tray_panel(cx),
            Some(item) => assert!(
                self.choose_taskbar_item(item, window, cx),
                "no taskbar panel control {item}"
            ),
            None => {}
        }
        // A drag in that panel, from one part to another ([list, part,
        // item] each, then a fraction of the second's height); with a
        // fixture only, as other presses.
        if self.options.fixture.is_some()
            && let Some(drag) = control.get("taskbarPanelDrag")
        {
            fn part(at: &Value) -> [&str; 3] {
                [0, 1, 2].map(|index| at[index].as_str().unwrap_or(""))
            }
            let fraction = drag[2].as_f64().unwrap_or(0.5) as f32;
            assert!(
                self.drag_in_taskbar_panel(part(&drag[0]), part(&drag[1]), fraction, cx),
                "no taskbar panel parts for {drag}"
            );
        }
        if self.options.fixture.is_some()
            && let Some(restored) = control.get("restored")
            && let Ok(info) =
                serde_json::from_value::<crate::native_runtime::RestoredInfo>(restored.clone())
        {
            self.host
                .emit(crate::native_runtime::HostEvent::Restored(info));
        }
        if self.options.fixture.is_some()
            && let Some(saved) = control.get("restoreWindow")
            && let Ok(saved) =
                serde_json::from_value::<argus_app::preferences::WindowPlacement>(saved.clone())
            && saved.valid()
            && let Some(native) = self.host.get_window("main")
            && native.is_visible().is_ok_and(|visible| !visible)
        {
            let file = self
                .host
                .path()
                .app_config_dir()
                .unwrap()
                .join("preferences.json");
            argus_app::preferences::save_window(&file, saved).expect("test window placement");
            crate::window_state::install(native.hwnd().unwrap(), file);
        }
        if self.options.fixture.is_some()
            && let Some(dimensions) = control["nativeResize"].as_array().filter(|a| a.len() == 2)
            && let Some(width) = dimensions[0]
                .as_f64()
                .filter(|n| n.is_finite() && (64. ..=8192.).contains(n))
            && let Some(height) = dimensions[1]
                .as_f64()
                .filter(|n| n.is_finite() && (64. ..=8192.).contains(n))
        {
            // Exercise synchronous WM_SIZE while GPUI's window is borrowed,
            // as happens when native placement is restored during startup.
            self.host
                .get_window("main")
                .expect("test window")
                .prepare_hidden_size(width as f32, height as f32)
                .expect("isolated native resize");
        }
        if self.options.fixture.is_some()
            && let Some(scale) = control["contentZoom"]
                .as_f64()
                .filter(|scale| scale.is_finite() && (0.5..=3.).contains(scale))
        {
            window.defer(cx, move |window, cx| {
                window.set_content_zoom(scale as f32, cx);
            });
        }
        #[cfg(debug_assertions)]
        if let Some(delay) = control["delayProcessQuery"].as_u64() {
            argus_core::process::testing::delay_next_counter_reply(delay);
        }
        if let Some(label) = control["inspectProcessSampling"].as_str() {
            #[cfg(debug_assertions)]
            let delayed = argus_core::process::testing::counter_reply_delayed();
            #[cfg(not(debug_assertions))]
            let delayed = false;
            let requested: Vec<u32> = values(&control["pids"])
                .iter()
                .filter_map(|v| v.as_u64().and_then(|n| u32::try_from(n).ok()))
                .collect();
            let processes = self
                .snapshot
                .as_deref()
                .map(|s| s.processes.as_slice())
                .unwrap_or_default();
            let selected: Vec<_> = self
                .snapshot
                .as_ref()
                .map(|snap| {
                    snap.processes
                        .iter()
                        .enumerate()
                        .filter(|(_, p)| requested.contains(&p.pid))
                        .map(|(idx, p)| {
                            let row = model::Row::process_row(Arc::clone(snap), idx as u32, 0);
                            json!({
                                "pid": p.pid,
                                "created": p.create_time,
                                "key": model::identity(p),
                                "sequence": p.sequence_number,
                                "pending": p.counters_pending,
                                "reused": p.sample_reused,
                                "cpu": row.metric(columns::ProcessColumn::Cpu),
                                "memory": row.metric(columns::ProcessColumn::Mem),
                            })
                        })
                        .collect()
                })
                .unwrap_or_default();
            println!(
                "{}",
                json!({
                    "event": "process-sampling",
                    "label": label,
                    "seq": self.sequence,
                    "timestamp": self.snapshot.as_deref().map(|s| s.timestamp),
                    "delayed": delayed,
                    "delaySupported": cfg!(debug_assertions),
                    "cpuPoints": self.charts.timeline.points(&model::SeriesKey::SystemCpu).map_or(0, |p| p.len()),
                    "selected": self.process.selected.get("processes"),
                    "count": processes.len(),
                    "roster": processes.iter().filter(|p| p.listed_by_roster).count(),
                    "reused": processes.iter().filter(|p| p.sample_reused).count(),
                    "pending": processes.iter().filter(|p| p.counters_pending).count(),
                    "targets": selected,
                })
            );
        }
        if let Some(label) = control["inspectVitals"].as_str() {
            let bounds = self
                .nav
                .anchors
                .borrow()
                .iter()
                .filter(|(key, _)| key.starts_with("vital-"))
                .map(|(key, b)| {
                    (
                        key.to_string(),
                        json!([
                            f32::from(b.left()),
                            f32::from(b.top()),
                            f32::from(b.size.width),
                            f32::from(b.size.height)
                        ]),
                    )
                })
                .collect::<serde_json::Map<_, _>>();
            println!(
                "{}",
                json!({"event":"ui-vitals","label":label,"bounds":bounds})
            );
        }
        if control["testTrayUpdate"].as_bool() == Some(true)
            && crate::shell::test_tray_delay().is_some()
        {
            crate::shell::set_tray_update(&self.host, Some("test"));
        }
        if let Some(label) = control["inspectMenu"].as_str() {
            println!(
                "{}",
                json!({"event":"ui-menu","label":label,"state":self.menu_state(window),
                    "window":{"active":window.is_window_active()}})
            );
        }
        if let Some(label) = control["inspectColumns"].as_str() {
            println!(
                "{}",
                json!({"event":"ui-process-columns","label":label,"state":self.process_columns_diagnostics(cx)})
            );
        }
        if self.options.fixture.is_some()
            && let Some(value) = control["columnSearch"].as_str()
            && let Some(input) = self.overlay.forms.get("columnsSearch").cloned()
        {
            input.update(cx, |state, cx| {
                state.replace_all(value.to_owned(), window, cx)
            });
        }
        if let Some(groups) = control["freezeChartGroups"].as_array()
            && let Some(layer) = self.charts.layer.clone()
        {
            layer.update(cx, |layer, _| {
                layer.frozen_groups = groups
                    .iter()
                    .filter_map(|group| group.as_str().map(str::to_owned))
                    .collect();
            });
            window.refresh();
        }
        if self.options.fixture.is_some()
            && let Some(time) = control["chartTime"]
                .as_f64()
                .filter(|time| time.is_finite())
        {
            self.charts.clock.borrow_mut().pause_at(time);
            if let Some(layer) = self.charts.layer.clone() {
                window.on_next_frame(move |window, cx| {
                    layer.update(cx, |layer, cx| {
                        let before = layer.fast_frames;
                        layer.advance(window, cx);
                        println!(
                            "{}",
                            json!({"event":"ui-chart-step","retained":layer.fast_frames>before})
                        );
                    });
                });
            }
            return;
        }
        if self.options.fixture.is_some() && control["fullPaint"].as_bool() == Some(true) {
            window.invalidate_render_cache();
            return;
        }
        if control["exit"].as_bool() == Some(true) {
            self.host.exit(0);
            return;
        }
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
            // A mouse-wheel notch at a point (test only): {"x":…,"y":…,"lines":…}.
            let event = ScrollEvent {
                position: point(px(number(wheel, "x") as f32), px(number(wheel, "y") as f32)),
                delta: ScrollDelta::Lines(point(
                    number(wheel, "linesX") as f32,
                    number(wheel, "lines") as f32,
                )),
                modifiers: Modifiers {
                    shift: boolean(wheel, "shift"),
                    ..Default::default()
                },
                touch_phase: TouchPhase::Moved,
                source: ScrollSource::Pointer,
            };
            window.defer(cx, move |window, cx| {
                if let Some(ms) = scrollbar::trace_ms() {
                    println!("{}", json!({"event":"wheel","ms":ms}));
                }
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
        // `modifiers` ("ctrl", "shift" or "ctrl-shift"): the keys held through
        // the step, as a Ctrl or Shift click on the process list picks rows.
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
        if let Some(label) = control["inspectLayout"].as_str() {
            if std::env::var_os("ARGUS_GPUI_VIEW_TRACE").is_some() {
                use gpui_kit::gpui::profiler::{self, FrameEvent, FrameTimingCollector};
                let collector = self.frame_trace.get_or_insert_with(|| {
                    profiler::set_trace_enabled(true);
                    FrameTimingCollector::new()
                });
                let mut draws = collector
                    .collect_unseen()
                    .into_iter()
                    .filter_map(|event| match event {
                        FrameEvent::Draw(frame) => Some(frame),
                        _ => None,
                    })
                    .collect::<Vec<_>>();
                draws.sort_by_key(|frame| std::cmp::Reverse(frame.draw_duration()));
                println!(
                    "{}",
                    json!({"event":"ui-draw-phases","label":label,"draws":draws.len(),"slowest":draws.iter().take(12).map(|frame|json!({"totalUs":frame.draw_duration().as_micros(),"requestUs":frame.phases.request_layout.as_micros(),"prepaintUs":frame.phases.prepaint.as_micros(),"paintUs":frame.phases.paint.as_micros(),"invalidations":frame.invalidations})).collect::<Vec<_>>()})
                );
                use profiler::journal::{ForegroundEvent, ForegroundJournalEntry};
                let journal = self
                    .view_trace
                    .get_or_insert_with(|| cx.foreground_journal().collector());
                let mut views = journal
                    .collect_unseen()
                    .entries
                    .into_iter()
                    .filter_map(|entry| match entry {
                        ForegroundJournalEntry::Event(ForegroundEvent::View(view)) => Some(view),
                        _ => None,
                    })
                    .collect::<Vec<_>>();
                views.sort_by_key(|view| std::cmp::Reverse(view.self_duration));
                println!(
                    "{}",
                    json!({"event":"ui-view-phases","label":label,"slowest":views.iter().take(16).map(|view|json!({"name":view.name,"phase":view.phase.as_str(),"selfUs":view.self_duration.as_micros(),"elapsedUs":view.end.duration_since(view.start).as_micros()})).collect::<Vec<_>>()})
                );
            }
            println!(
                "{}",
                json!({
                    "event": "ui-conditions",
                    "label": label,
                    "processes": self.snapshot.as_deref().map_or(0, |s| s.system.process_count),
                    "intervalMs": self.interval,
                    "dpiScale": window.scale_factor(),
                    "gpus": self.snapshot.as_deref().map(|s| {
                        s.hardware.gpus.iter().map(|gpu| json!({
                            "id": gpu.info.id,
                            "clockMhz": gpu.clock_mhz,
                            "clockMaxMhz": gpu.clock_max_mhz,
                            "boardPowerWatts": gpu.board_power,
                        })).collect::<Vec<_>>()
                    }).unwrap_or_default(),
                })
            );
            let fast_frames = self
                .charts
                .layer
                .as_ref()
                .map_or(0, |layer| layer.read(cx).fast_frames);
            println!(
                "{}",
                json!({"event":"ui-retained-frames","label":label,"fastFrames":fast_frames})
            );
            if let Some(layer) = &self.charts.layer {
                println!(
                    "{}",
                    json!({"event":"ui-chart-states","label":label,"charts":layer.read(cx).diagnostics(window)})
                );
            }
            println!(
                "{}",
                json!({"event":"ui-work","label":label,"serializeUs":self.work.serialize_us,"backgroundGroupUs":self.work.background_group_us,"timelineUs":self.work.timeline_us,"rowsUs":self.work.rows_us,"rowsMaxUs":self.work.rows_max_us,"rowBuilds":self.work.row_builds})
            );
            let (builds, micros, peak_bytes) = charts::raster_metrics();
            println!(
                "{}",
                json!({"event":"ui-chart-work","label":label,"rasterBuilds":builds,"rasterMicros":micros,"peakRasterBuildBytes":peak_bytes,"memory":charts::memory_snapshot(cx)})
            );
            self.inspect_memory(label, cx);
            let frames = window.frame_duration_snapshot();
            let controls = window.window_control_regions();
            let control_matches = |area| {
                controls
                    .iter()
                    .find(|(kind, _)| *kind == area)
                    .is_some_and(|(_, bounds)| {
                        window.window_control_area_at(bounds.center()) == Some(area)
                    })
            };
            let drag_points = controls
                .iter()
                .filter(|(area, _)| *area == WindowControlArea::Drag)
                .map(|(_, bounds)| {
                    (0..(f32::from(bounds.size.width) / 8.) as usize)
                        .filter(|index| {
                            window.window_control_area_at(point(
                                bounds.left() + px(*index as f32 * 8.),
                                bounds.center().y,
                            )) == Some(WindowControlArea::Drag)
                        })
                        .count()
                })
                .sum::<usize>();
            // The search box (on pages that have one) and the page bar's end
            // controls take the pointer; the bar's stretch drags the window.
            let bar = *self.nav.bar_regions.borrow();
            let actions_are_client = (!self.has_search()
                || window
                    .window_control_area_at(self.nav.toolbar_regions.borrow()[1].center())
                    .is_none())
                && window.window_control_area_at(bar[0].center()).is_none();
            let stretch_drags =
                window.window_control_area_at(bar[2].center()) == Some(WindowControlArea::Drag);
            // Keeping on top is the client's own button; the title row's
            // height under the caption buttons drags the window.
            let keep_on_top_is_client = self
                .nav
                .anchors
                .borrow()
                .get(caption::KEEP_ON_TOP_BUTTON)
                .is_some_and(|bounds| window.window_control_area_at(bounds.center()).is_none());
            let under_captions_drags = window.window_control_area_at(point(
                window.viewport_size().width - px(8.),
                theme::dimension("toolbarHeight") - px(4.),
            )) == Some(WindowControlArea::Drag);
            println!(
                "{}",
                json!({"event":"ui-caption","label":label,"registered":controls.len(),"dragPoints":drag_points,"actionsAreClient":actions_are_client,"stretchDrags":stretch_drags,
                "keepOnTopIsClient":keep_on_top_is_client,"underCaptionsDrags":under_captions_drags,
                "minimize":control_matches(WindowControlArea::Min),"maximize":control_matches(WindowControlArea::Max),"close":control_matches(WindowControlArea::Close)})
            );
            println!(
                "{}",
                json!({"event":"ui-frame-duration","label":label,
                "drawP50Ms":frames.draw_duration_histogram.value_at_quantile(0.5) as f64/1e6,
                "drawP95Ms":frames.draw_duration_histogram.value_at_quantile(0.95) as f64/1e6,
                "drawP99Ms":frames.draw_duration_histogram.value_at_quantile(0.99) as f64/1e6,
                "drawMaxMs":frames.draw_duration_histogram.max() as f64/1e6})
            );
            let temperature = self
                .charts
                .timeline
                .points(&model::SeriesKey::CpuTemperature)
                .unwrap_or_default();
            let about_max = f32::from(self.nav.about_scroll.max_offset().y);
            let about_offset = f32::from(self.nav.about_scroll.offset().y).abs();
            let native_window = self.host.get_window("main").and_then(|native| {
                use windows::Win32::{Foundation::RECT, UI::WindowsAndMessaging::*};
                let hwnd = native.hwnd().ok()?;
                let mut client = RECT::default();
                unsafe { GetClientRect(hwnd, &mut client) }.ok()?;
                let viewport = window
                    .viewport_size()
                    .map(|length| length * window.scale_factor());
                Some(json!({
                    "visible": unsafe { IsWindowVisible(hwnd).as_bool() },
                    "maximized": unsafe { IsZoomed(hwnd).as_bool() },
                    "topmost": unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) } as u32 & WS_EX_TOPMOST.0 != 0,
                    "width": client.right, "height": client.bottom,
                    "viewportMatchesClient": (f32::from(viewport.width) - client.right as f32).abs() < 1.
                        && (f32::from(viewport.height) - client.bottom as f32).abs() < 1.
                }))
            });
            let mut layout = json!({"event":"ui-layout","label":label,"page":self.nav.page,"device":self.perf.device,
                "vitals":self.vitals_band_state(),
                "visibility":{"enabled":self.prefs.get::<bool>(visibility::preference(&self.nav.page),false),
                    "pids":self.process.rows.iter().filter(|row|row.section.is_none()).flat_map(|row| row.members().map(|p| p.pid)).collect::<std::collections::BTreeSet<_>>()},
                "processTree":{"view":self.process.view,"visibleRows":self.process.rows.len(),"visibleChildren":self.process.rows.iter().filter(|row|row.depth > 0).count(),"expandedParents":self.process.rows.iter().filter(|row|row.section.is_none() && row.expandable && row.expanded).count(),"searching":!self.process.query.trim().is_empty(),"titles":self.process.rows.iter().map(|row|row.title.as_str()).collect::<Vec<_>>(),"heldOrder":self.table_chrome.held_order},
                "selectedRow":self.process.rows.iter().find(|row|self.process.selected.get(&self.nav.page)==Some(&row.key)).map(|row|row.title.as_str()),
                "animations":{"ui":!cx.reduce_motion(),"window":crate::window_motion::enabled(),"charts":format!("{:?}",self.charts.clock.borrow().mode)},
                "cpuTemperatureHistory":{"recentSamples":temperature.len().min(60),"recentMissing":temperature.iter().rev().take(60).filter(|(_,value)|value.is_none()).count(),"last":temperature.last().and_then(|(_,value)|*value)},
                "systemBackdrop":crate::platform::supports_backdrop(),"backgroundAlpha":theme::Palette::current(cx).background.a,
                "graphics":{"softwareRequested":gpui_kit::gpui::windows_software_rendering_requested(),
                    "software":window.gpu_specs().map(|specs| specs.is_software_emulated),
                    "requestedAdapter":match gpui_kit::gpui::windows_graphics_request() {
                        gpui_kit::gpui::WindowsGraphicsRequest::Auto => json!("auto"),
                        gpui_kit::gpui::WindowsGraphicsRequest::Software => json!("software"),
                        gpui_kit::gpui::WindowsGraphicsRequest::Adapter(target) => json!({
                            "vendorId": target.vendor_id,
                            "deviceId": target.device_id,
                            "subSysId": target.sub_sys_id,
                            "pci": target.pci,
                        }),
                    },
                    "adapter":window.windows_graphics_adapter().map(|target| json!({
                        "vendorId": target.vendor_id,
                        "deviceId": target.device_id,
                        "subSysId": target.sub_sys_id,
                        "pci": target.pci,
                    }))},
                "userGroups":{"mode":self.user_grouping().key(),"grouped":self.user_groups().is_some(),
                    "users":model::UserGroups::new(self.snapshot.as_deref().map(|s| s.sessions.as_slice()).unwrap_or_default()).users(),
                    "headings":self.process.rows.iter().filter(|row|row.user.is_some()).map(|row|json!({"key":row.key,"title":row.title,"count":row.entry_count(),"expanded":row.expanded})).collect::<Vec<_>>()},
                "dialog":self.dialog_test_state(),
                "tray":self.tray_test_state(cx),
                "monitors":self.monitors_test_state(cx),
                "toasts":self.overlay.toasts.iter().filter(|toast| toast.leaving.is_none()).map(|toast| toast.text.as_str()).collect::<Vec<_>>(),
                "diagnosticCopy":if self.options.fixture.is_some() { self.data.get("diagnosticCopy") } else { None },
                "diagnosticCopyReady":self.options.fixture.is_some() && self.data.contains_key("diagnosticCopy"),
                "skippedRequest":self.data.get("skippedRequest"),
                "performance":self.performance_test_state(),
                "star":self.star_test_state(),
                "history":self.history_inspect(cx),
                "sequence":self.sequence,"timestamp":self.snapshot.as_deref().map(|s| s.timestamp),"processIcons":self.process.icons.borrow().len(),
                "allocationHeadroomBytes":crate::memory_pressure::available_memory(),
                "nativeWindow":native_window,
                "width":f32::from(window.viewport_size().width),"height":f32::from(window.viewport_size().height),"scaleFactor":window.scale_factor(),"remSize":f32::from(window.rem_size()),
                "cpuPlot":self.chart_bounds("cpu-overall-plot").map(|b|[f32::from(b.left()),f32::from(b.top()),f32::from(b.size.width),f32::from(b.size.height)]),
                "performanceScrollY":f32::from(self.perf.device_scroll.max_offset().y),
                "performanceCardHeight":self.perf.card_chrome.get().map(|chrome| f32::from(window.viewport_size().height - chrome)),
                "aboutScroll":{"max":about_max,"offset":about_offset,"canScroll":about_max > 0.5,
                    "atEnd":about_max > 0.5 && (about_offset-about_max).abs() < 0.5},
                "settingsScrollY":f32::from(self.nav.settings_rail.scroll.max_offset().y),"settingsTop":self.nav.settings_rail.scroll.top_item(),"sections":self.section_rail_state()});
            // The rows picked together with the selected one (`picks`).
            layout["pickedRows"] = json!(
                self.picked_rows()
                    .iter()
                    .map(|row| row.title.as_str())
                    .collect::<Vec<_>>()
            );
            let watch_lanes = self.watch_lanes_inspect();
            layout["watch"] = json!(self.data.get("processWatch").map(|watch| json!({
                "pid": watch["pid"],
                "state": watch["state"],
                "runs": values(&watch["runs"]).len(),
                "liveRuns": watch["liveRuns"],
                "points": values(&watch["points"]).len(),
                "missing": values(&watch["points"]).iter().filter(|point| point["memory"].is_null()).count(),
                "lanes": watch_lanes,
            })));
            layout["watchAction"] = json!(self.data.get("watchLastAction"));
            // What a copy put in place of the clipboard (`Desktop::copy_text`).
            layout["lastCopy"] =
                json!(self.options.fixture.as_ref().and(self.data.get("lastCopy")));
            layout["tableCsv"] =
                json!(self.options.fixture.as_ref().and(self.data.get("tableCsv")));
            layout["caption"] = json!({"keepOnTop":self.keeps_on_top(),"keepOnTopIsClient":keep_on_top_is_client,"underCaptionsDrags":under_captions_drags});
            let (level, tab_icons) = self.bar_state();
            let anchors = self.nav.anchors.borrow();
            let pick_left_of_more = anchors
                .get(layout::PICK_WINDOW)
                .zip(anchors.get(layout::MORE))
                .is_some_and(|(pick, more)| {
                    f32::from(pick.right()) <= f32::from(more.left()) + 0.5
                        && (f32::from(pick.top()) - f32::from(more.top())).abs() < 0.5
                });
            drop(anchors);
            layout["pageBar"] = json!({
                "level": level,
                "tabIcons": tab_icons,
                "pickingWindow": self.process.picking_window,
                "pickWindowLeftOfMore": pick_left_of_more,
            });
            println!("{layout}");
        }
        if self.options.fixture.is_some()
            && let Some(key) = control["clickHeader"].as_str()
            && let Some(bounds) = self.table_chrome.header_bounds.borrow().get(key).copied()
        {
            // Exercise the real hit target, away from the text and sort indicator.
            let position = point(
                bounds.left() + bounds.size.width * 0.15,
                bounds.top() + bounds.size.height * 0.25,
            );
            window.defer(cx, move |window, cx| {
                window.dispatch_event(
                    PlatformInput::MouseMove(MouseMoveEvent {
                        position,
                        ..Default::default()
                    }),
                    cx,
                );
                window.dispatch_event(
                    PlatformInput::MouseDown(MouseDownEvent {
                        position,
                        button: MouseButton::Left,
                        click_count: 1,
                        ..Default::default()
                    }),
                    cx,
                );
                window.dispatch_event(
                    PlatformInput::MouseUp(MouseUpEvent {
                        position,
                        button: MouseButton::Left,
                        click_count: 1,
                        ..Default::default()
                    }),
                    cx,
                );
                window.dispatch_event(
                    PlatformInput::MouseMove(MouseMoveEvent {
                        position: point(px(-1.), px(-1.)),
                        ..Default::default()
                    }),
                    cx,
                );
            });
        }
        if self.options.fixture.is_some()
            && let Some(data) = control["data"].as_object()
        {
            for (key, value) in data {
                self.data.insert(key.clone(), value.clone());
            }
            self.take_list_data();
        }
        // A sample made up from the current one (fixture only), accepted as a
        // collected one: taken `at` ms from now on the wall clock, with `set`
        // replacing values by JSON pointer. The first one starts the chart
        // clock as in a live session, so that a test can watch curves scroll
        // while samples arrive (`chartTime` still stops it).
        if self.options.fixture.is_some()
            && let Some(sample) = control.get("sample")
        {
            let wall = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs_f64()
                * 1000.;
            let mut raw = self.fixture_raw.clone().unwrap_or_else(|| json!({}));
            raw["timestamp"] = json!((wall + number(sample, "at")).round());
            raw["seq"] = json!(self.sequence + 1);
            if let Some(set) = sample["set"].as_object() {
                for (pointer, value) in set {
                    if let Some(slot) = raw.pointer_mut(pointer) {
                        *slot = value.clone();
                    }
                }
            }
            self.fixture_raw = Some(raw.clone());
            let snap: argus_core::Snapshot =
                serde_json::from_value(raw).expect("valid fixture sample");
            let prev_state = self
                .snapshot
                .as_deref()
                .and_then(|s| s.hardware.cpu_sensors.as_ref().map(|c| c.state));
            let next_state = snap.hardware.cpu_sensors.as_ref().map(|c| c.state);
            let full = self.snapshot.is_none() || prev_state != next_state;
            self.accept_snapshot(Arc::new(snap), window, cx);
            if !self.fixture_samples {
                self.fixture_samples = true;
                self.charts.clock.borrow_mut().set_paused(false);
            }
            if control.as_object().is_some_and(|object| object.len() == 1) {
                self.notify_snapshot(full, window, cx);
                return;
            }
            cx.notify();
        }
        // A command in flight (fixture only): held and never dispatched, so the
        // view shows what it shows while waiting, until `resolve` answers it.
        if self.options.fixture.is_some()
            && let Some(command) = control["hold"]["command"].as_str()
            && let Ok((cmd, meta)) =
                crate::app_command::AppCommand::from_test_control(command, &control["hold"]["args"])
        {
            self.next_request += 1;
            self.pending.insert(
                self.next_request,
                Pending {
                    command: cmd.pending(),
                    cache: control["hold"]["cache"].as_str().map(str::to_owned),
                    meta,
                },
            );
        }
        // Answers a held command, or one made up here, through the normal
        // completion path (fixture only): nothing is ended or restarted.
        if self.options.fixture.is_some()
            && let Some(command) = control["resolve"]["command"].as_str()
        {
            let answer = &control["resolve"];
            let held = self
                .pending
                .iter()
                .find(|(_, pending)| pending.command.command_name() == command)
                .map(|(id, _)| *id);
            let id = match held {
                Some(id) => Some(id),
                None => crate::app_command::AppCommand::from_test_control(command, &answer["args"])
                    .ok()
                    .map(|(cmd, meta)| {
                        self.next_request += 1;
                        self.pending.insert(
                            self.next_request,
                            Pending {
                                command: cmd.pending(),
                                cache: answer["cache"].as_str().map(str::to_owned),
                                meta,
                            },
                        );
                        self.next_request
                    }),
            };
            if let Some(id) = id {
                let value = answer["value"].clone();
                let result = if boolean(answer, "ok") {
                    crate::app_command::AppReply::from_resolve(command, value)
                } else {
                    Err(crate::app_command::HostActionError::from_resolve(
                        command, value,
                    ))
                };
                self.complete(id, result, window, cx);
            }
        }
        if let Some(text) = control["toast"].as_str() {
            self.notify_toast(widgets::ToastKind::Info, text.to_owned());
        }
        // The star request, whatever the day (tests never get it on their own).
        if control["starPrompt"].as_bool() == Some(true) {
            self.show_star();
        }
        // A portable copy's notice, which tests never get on their own either.
        if control["portableNotice"].as_bool() == Some(true) {
            self.show_portable_notice();
        }
        if self.options.fixture.is_some() && control["updateNotice"].as_bool() == Some(true) {
            let status = self.data.get("updates").cloned().unwrap_or_default();
            self.show_update_notice(text(&status, "state"), text(&status, "version"));
        }
        if control["recordHotkey"].as_bool() == Some(true) {
            self.begin_hotkey(window, cx);
        }
        if self.options.fixture.is_some()
            && let Some(keys) = control["keys"].as_array()
        {
            // Synthetic keys through the normal dispatch path, for dialogs and the recorder.
            let strokes = keys
                .iter()
                .filter_map(Value::as_str)
                .filter_map(|k| Keystroke::parse_with_os(k, OperatingSystem::Windows).ok())
                .collect::<Vec<_>>();
            window.defer(cx, move |window, cx| {
                for stroke in strokes {
                    let modifiers = |modifiers| {
                        PlatformInput::ModifiersChanged(ModifiersChangedEvent {
                            modifiers,
                            capslock: Default::default(),
                        })
                    };
                    window.dispatch_event(modifiers(stroke.modifiers), cx);
                    window.dispatch_event(
                        PlatformInput::KeyDown(KeyDownEvent {
                            keystroke: stroke.clone(),
                            is_held: false,
                            prefer_character_input: false,
                        }),
                        cx,
                    );
                    window
                        .dispatch_event(PlatformInput::KeyUp(KeyUpEvent { keystroke: stroke }), cx);
                    window.dispatch_event(modifiers(Modifiers::default()), cx);
                }
            });
        }
        if self.options.fixture.is_some()
            && let Some(id) = control["clickSelect"].as_str()
            && let Some(bounds) = self.nav.anchors.borrow().get(id).copied()
        {
            let position = bounds.center();
            window.defer(cx, move |window, cx| {
                for event in [
                    PlatformInput::MouseMove(MouseMoveEvent {
                        position,
                        ..Default::default()
                    }),
                    PlatformInput::MouseDown(MouseDownEvent {
                        position,
                        button: MouseButton::Left,
                        click_count: 1,
                        ..Default::default()
                    }),
                    PlatformInput::MouseUp(MouseUpEvent {
                        position,
                        button: MouseButton::Left,
                        click_count: 1,
                        ..Default::default()
                    }),
                ] {
                    window.dispatch_event(event, cx);
                }
            });
        }
        if let Some(section) = control["settingsSection"].as_str() {
            self.set_settings_section(section, window, cx);
        }
        if let (Some(section), Some(item)) = (
            control["locate"]["section"].as_str(),
            control["locate"]["item"].as_str(),
        ) {
            // Points out a settings card as a notice does (test only).
            self.locate_setting(section, item, window, cx);
        }
        if let Some(label) = control["inspectLayout"].as_str() {
            println!(
                "{}",
                json!({"event":"ui-render-counts","label":label,"desktop":self.nav.render_count.get(),"chartTicks":self.charts.frame,"sort":self.process.sort,"descending":self.process.descending})
            );
        }
        // The page's rows as built, to inspect titles and ordering.
        if let Some(label) = control["dumpRows"].as_str() {
            let rows: Vec<Value> = self
                .process
                .rows
                .iter()
                .map(|row| {
                    let count = if row.section.is_some()
                        || (self.nav.page == "network" && row.expandable)
                    {
                        json!(row.entry_count())
                    } else {
                        json!(row.member_count())
                    };
                    json!({
                        "key": row.key,
                        "title": row.title,
                        "detail": row.detail,
                        "depth": row.depth,
                        "count": count,
                        "section": row.section,
                        "nested": row.nested,
                        "cpu": row.metric(columns::ProcessColumn::Cpu),
                        "gpu": row.metric(columns::ProcessColumn::Gpu),
                    })
                })
                .collect();
            println!(
                "{}",
                json!({"event":"rows","label":label,"page":self.nav.page,"view":self.process.view,"sort":self.process.sort,"descending":self.process.descending,"rows":rows})
            );
        }
        if let Some(key) = control["sort"].as_str() {
            self.act(FrontendAction::Sort(key.into()), window, cx);
        }
        if let Some(index) = control["foldRow"].as_u64()
            && let Some(row) = self.process.rows.get(index as usize)
        {
            self.act(FrontendAction::Fold(row.key.clone()), window, cx);
        }
        // The details pane's width, as dragging its edge sets it (test only).
        if let Some(width) = control["detailsWidth"].as_f64() {
            self.process.details_width = Self::clamp_details_width(width as f32, window);
        }
        for key in [
            "navPosition",
            "navExpanded",
            "coreFilter",
            "diskPage",
            "historyPage",
            "uiMotion",
            "windowMotion",
            "historyRange",
            "netUnit",
            "fontSize",
            "uiScale",
        ] {
            if let Some(value) = control.get(key) {
                self.dispatch_test_preference(key, value.clone(), window, cx);
            }
        }
        // Any preference, through the same path as the interface's own
        // controls: `{"preference": {"diskPage": "details"}}`.
        if let Some(preferences) = control["preference"].as_object() {
            for (key, value) in preferences {
                self.dispatch_test_preference(key, value.clone(), window, cx);
            }
        }
        if let Some(mode) = control["motion"].as_str() {
            self.preference("motion.chartMode", json!(mode), window, cx);
        }
        if let Some(language) = control["language"].as_str()
            && let Ok(language) = serde_json::from_value(json!(language))
        {
            self.request(
                crate::app_command::AppCommand::SetLanguage { language },
                Some("settings"),
                crate::app_command::RequestMeta::default(),
                window,
                cx,
            );
        }
        if let Some(page) = control["page"].as_str() {
            self.act(FrontendAction::Page(page.into()), window, cx);
        }
        if let Some(query) = control["query"].as_str() {
            self.process.query = query.into();
            self.process
                .search
                .update(cx, |s, cx| s.set_value(query.to_owned(), window, cx));
            self.rebuild_rows(false, cx);
        }
        if let Some(index) = control["selectRow"].as_u64()
            && let Some(row) = self.process.rows.get(index as usize)
        {
            self.act(FrontendAction::Select(row.key.clone()), window, cx);
        }
        if let Some(key) = control["headerMenu"].as_str() {
            // As a right press at the start of that column's header would.
            let at = self
                .table_chrome
                .header_bounds
                .borrow()
                .get(key)
                .map(|bounds| point(bounds.left() + px(16.), bounds.bottom()));
            self.process_header_menu(Some(key.into()), at, window, cx);
        }
        // What a right press on that row does; `pointer` presses on it for real.
        if let Some(index) = control["rowMenu"].as_u64() {
            self.open_row_menu(index as usize, window, cx);
        }
        if control["dismiss"].as_bool() == Some(true) {
            self.act(FrontendAction::CloseOverlay, window, cx);
        }
        if let Some(view) = control["view"].as_str() {
            self.act(FrontendAction::View(view.into()), window, cx);
        }
        if let Some(view) = control["connectionView"].as_str() {
            self.act(FrontendAction::ConnectionView(view.into()), window, cx);
        }
        if let Some(device) = control["device"].as_str() {
            self.act(FrontendAction::Device(device.into()), window, cx);
        }
        if let Some(kind) = control["deviceKind"].as_str() {
            let hw = self.snapshot.as_deref().map(|s| &s.hardware);
            let device = match kind {
                "cpu" | "memory" => Some(kind.to_owned()),
                "gpu" => hw
                    .and_then(|h| h.gpus.first())
                    .map(|g| format!("gpu:{}", g.info.id)),
                "npu" => hw
                    .and_then(|h| h.npus.first())
                    .map(|n| format!("npu:{}", n.id)),
                "disk" => hw
                    .and_then(|h| h.disks.first())
                    .map(|d| format!("disk:{}", d.info.index)),
                "network" => hw
                    .and_then(|h| h.nics.first())
                    .map(|n| format!("nic:{}", n.info.id)),
                _ => None,
            };
            if let Some(device) = device {
                self.act(FrontendAction::Device(device), window, cx);
            }
        }
        if let Some(mode) = control["cpuMode"].as_str() {
            self.act(FrontendAction::CpuMode(mode.into()), window, cx);
        }
        if !control["details"].is_null() {
            self.process.details_mode = DetailsMode::parse(&control["details"]);
        }
        if let Some(dialog) = control["dialog"].as_str() {
            self.open_dialog(dialog, control["args"].clone(), window, cx);
        }
        if let Some(theme) = control["theme"].as_str()
            && let Ok(theme) = serde_json::from_value(json!(theme))
        {
            self.request(
                crate::app_command::AppCommand::SetTheme { theme },
                Some("settings"),
                crate::app_command::RequestMeta::default(),
                window,
                cx,
            );
        }
        if self.options.fixture.is_some()
            && let Some(pick) = control.get("pickWindow")
        {
            match pick {
                Value::Bool(true) => self.begin_window_pick(cx),
                Value::Bool(false) => self.cancel_window_pick(cx),
                Value::String(s) if s == "start" => self.begin_window_pick(cx),
                Value::String(s) if s == "cancel" => self.cancel_window_pick(cx),
                Value::String(s) if s == "clicked" => {
                    self.window_picked(
                        &crate::native_runtime::WindowPickOutcome::Clicked,
                        window,
                        cx,
                    );
                }
                Value::Object(_) => self.window_picked(
                    &crate::native_runtime::WindowPickOutcome::Picked {
                        pid: pick["pid"].as_u64().unwrap_or(0),
                        create_time: pick["createTime"].as_i64(),
                    },
                    window,
                    cx,
                ),
                _ => {}
            }
        }
        // A passive control stands for the input it dispatches alone: it draws
        // again only what the same input from the system would, so a frame
        // trace shows what a pointer move or a wheel notch invalidates.
        if control["passive"].as_bool() != Some(true) {
            cx.notify();
        }
    }
}
