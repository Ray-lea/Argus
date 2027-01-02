//! Test controls for what stands outside the main window's page: the tray's
//! flyouts, the two monitors and their stand-in taskbars, and the window
//! itself.
use super::*;

impl Desktop {
    /// `trayPress`, `trayHover` and `trayFlyout`.
    pub(super) fn control_tray(
        &mut self,
        control: &Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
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
    }

    /// The desktop and taskbar monitors: their settings, the displays and the
    /// taskbar edge of the test's own, the desktop monitor's menu and the
    /// taskbar monitor's panel.
    pub(super) fn control_monitors(
        &mut self,
        control: &Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The monitors' settings, through the commands the components page
        // sends; a test instance's taskbar monitor sits on its stand-in.
        if let Some(change) = control.get("desktopMonitor")
            && let Ok(patch) =
                serde_json::from_value::<crate::settings::DesktopMonitorPatch>(change.clone())
        {
            self.request(
                crate::app_command::AppCommand::SetDesktopMonitor(patch),
                Some(Answer::Settings),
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
        // How long the stand-in taskbars are along their edge, logical
        // pixels (null for as long as before): too short a one leaves the
        // monitor room for only some of its readings.
        if let Some(length) = control.get("taskbarLength") {
            let length = length.as_i64().map(|length| length.clamp(200, 4000) as i32);
            crate::shell::set_test_taskbar_length(length);
        }
        // How tall the stand-in taskbars are across their edge, logical
        // pixels (null for the shell's 48): a short one, as Windows 11's
        // small taskbar, is where readings' styles follow the height.
        if let Some(height) = control.get("taskbarHeight") {
            let height = height.as_i64().map(|height| height.clamp(20, 200) as i32);
            crate::shell::set_test_taskbar_height(height);
        }
        // How tall the work area is that the taskbar monitor's cards and
        // panel open in, logical pixels (null for their display's): whether
        // they fit then does not depend on the display the test runs on.
        if let Some(height) = control.get("taskbarWork") {
            let height = height.as_i64().map(|height| height.clamp(200, 4000) as i32);
            crate::shell::set_test_taskbar_work(height);
        }
        // A card of the taskbar monitor, as the pointer resting there opens
        // it: on a reading (its key as saved, "cpu" or "disk@…") or on the
        // mark counting the readings with no room (true); false sends it
        // away, as a click there does.
        match control.get("taskbarCard") {
            Some(Value::Bool(false)) => self.taskbar_card(false, window, cx),
            Some(Value::Bool(true)) => {
                self.rest_on_taskbar(crate::shell::TaskbarTarget::More, window, cx)
            }
            Some(Value::String(reading)) => self.rest_on_taskbar(
                crate::shell::TaskbarTarget::Reading(reading.clone()),
                window,
                cx,
            ),
            Some(other) => panic!("no taskbar card {other}"),
            None => {}
        }
        // The pointer on the taskbar monitor, as the system's moves there:
        // on a reading (its key as saved) or on the mark (true), which
        // lights up when it has a card; false takes it off the monitor.
        match control.get("taskbarHover") {
            Some(Value::Bool(false)) => crate::shell::set_test_taskbar_hover(None),
            Some(Value::Bool(true)) => {
                crate::shell::set_test_taskbar_hover(Some(crate::shell::TaskbarTarget::More))
            }
            Some(Value::String(reading)) => crate::shell::set_test_taskbar_hover(Some(
                crate::shell::TaskbarTarget::Reading(reading.clone()),
            )),
            Some(other) => panic!("no taskbar hover {other}"),
            None => {}
        }
        // A card of the desktop monitor, as the pointer resting on a group
        // opens it beside the monitor: on the group whose first reading is
        // this one (its key as saved, "cpu" or "gpu@…"); false sends it
        // away, as a press on the monitor does.
        match control.get("desktopCard") {
            Some(Value::Bool(false)) => self.desk_card(false, window, cx),
            Some(Value::String(reading)) => assert!(
                self.rest_on_desk(reading.clone(), window, cx),
                "no desktop monitor group {reading}"
            ),
            Some(other) => panic!("no desktop card {other}"),
            None => {}
        }
        // Mouse-wheel lines over the middle of the list of the card of
        // readings left out, as the pointer there turns the wheel; less than
        // zero scrolls down.
        if let Some(lines) = control["taskbarCardWheel"].as_f64() {
            assert!(
                self.wheel_in_cut_card(lines as f32, cx),
                "no card of readings left out"
            );
        }
        // The menu of an application in a reading's card, by its place in
        // the list, as its "⋯" opens it; null closes it.
        if let Some(row) = control.get("taskbarCardMenu") {
            self.open_detail_menu(row.as_u64().map(|row| row as usize), cx);
        }
        if let Some(change) = control.get("taskbarMonitor")
            && let Ok(patch) =
                serde_json::from_value::<crate::settings::TaskbarMonitorPatch>(change.clone())
        {
            self.request(
                crate::app_command::AppCommand::SetTaskbarMonitor(patch),
                Some(Answer::Settings),
                crate::app_command::RequestMeta::default(),
                window,
                cx,
            );
        }
        // Limits as the components page sets them, its boxes showing them:
        // `{ "limits": { "cpu": { "high": 30, "critical": 60, "hold": 3 } } }`,
        // null for a reading's defaults, or `{ "reset": true }` for every
        // reading's.
        if let Some(change) = control.get("thresholds") {
            let patch = serde_json::from_value::<crate::settings::ThresholdsPatch>(change.clone())
                .ok()
                .filter(crate::settings::ThresholdsPatch::valid);
            let patch = patch.unwrap_or_else(|| panic!("no thresholds {change}"));
            self.change_monitor(
                crate::frontend::monitors::MonitorPatch::Thresholds(patch),
                window,
                cx,
            );
            self.refill_limit_boxes(window, cx);
        }
        // An item of the desktop monitor's menu, as if chosen: the ones
        // that change its settings.
        if let Some(item) = control["desktopMonitorMenu"].as_str() {
            use crate::native_runtime::{DeskMenuAction, DesktopMonitorEvent};
            let action = match item {
                "topmost" => Some(DeskMenuAction::Topmost),
                "locked" => Some(DeskMenuAction::Locked),
                "hide" => Some(DeskMenuAction::Hide),
                "settings" => Some(DeskMenuAction::Settings),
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
        // An edge of the desktop monitor's window, as if dragged: "left" or
        // "right", how many physical pixels wide the window is to get, and
        // "done" for the button let go.
        if let Some(stretch) = control.get("desktopMonitorStretch")
            && let Some([left, _, right, _]) = crate::shell::desk_monitor_rect()
        {
            use crate::native_runtime::{DesktopMonitorEvent, Fixed, Stretch};
            let stretch = Stretch {
                fixed: if stretch["edge"] == "left" {
                    Fixed::Right(right)
                } else {
                    Fixed::Left(left)
                },
                width: stretch["width"].as_i64().unwrap_or_default() as i32,
                done: stretch["done"].as_bool().unwrap_or_default(),
            };
            self.desktop_monitor_event(&DesktopMonitorEvent::Stretch(stretch), window, cx);
        }
        // The taskbar monitor's panel, opened over the monitor on its
        // stand-in but never activated ("open"), closed ("close"), or one of
        // its controls as if used, by its key ("style:curves",
        // "reading:gpu@<device>", "settings", "hide").
        match control["taskbarPanel"].as_str() {
            Some("open") => {
                let anchor =
                    crate::shell::test_taskbar_panel_anchor().expect("taskbar monitor shown");
                self.tray_flyout(super::tray::Kind::Monitor, anchor, window, cx);
            }
            Some("close") => self.close_tray_panel(cx),
            Some(item) => assert!(
                self.choose_taskbar_item(item, window, cx),
                "no taskbar panel control {item}"
            ),
            None => {}
        }
        // The monitor moved along the taskbar by hand, its panel's button
        // used ("taskbarPanel": "adjust"): the strip's controls as if used
        // ("reset", "cancel", "done", or {"by": pixels} as arrow keys), or a
        // drag along the taskbar ({"drag": pixels at 100 %, toward its end
        // above zero}), as test instances receive no pointer of the system's.
        if let Some(adjust) = control.get("taskbarAdjust") {
            use super::tray::AdjustAsk;
            let ask = match adjust.as_str() {
                Some("reset") => Some(AdjustAsk::Reset),
                Some("cancel") => Some(AdjustAsk::Cancel),
                Some("done") => Some(AdjustAsk::Done),
                Some(other) => panic!("no taskbarAdjust {other}"),
                None => adjust["by"].as_i64().map(|by| AdjustAsk::By(by as i32)),
            };
            match (ask, adjust["drag"].as_i64()) {
                (Some(ask), _) => assert!(self.adjust_in_strip(ask, cx), "no adjust strip"),
                (None, Some(drag)) => {
                    crate::shell::taskbar_adjust(crate::shell::TaskbarAdjust::TestDrag(drag as i32))
                }
                (None, None) => panic!("no taskbarAdjust {adjust}"),
            }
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
    }

    /// `desktopUnseen`, `restored`, `restoreWindow`, `nativeResize` and
    /// `contentZoom`.
    pub(super) fn control_window(
        &mut self,
        control: &Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The session locked or its display off (true), or back (false), as
        // the host finds from the notifications of Windows, which a test
        // instance leaves out.
        if let Some(unseen) = control["desktopUnseen"].as_bool() {
            gpui_windows::set_desktop_unseen(unseen);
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
    }
}
