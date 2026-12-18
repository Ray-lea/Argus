//! Hardware center: an interactive 3D vector motherboard driven by live
//! hardware readings, a self-check panel, and the device manager.
mod apps;
mod cleanup;
mod devices;
mod scene;
mod selfcheck;

use super::*;
use apps::AppsState;
use argus_view_logic::hardware_scene::{
    Camera, PartId, PartStatus, PartVisual, ScreenPoint, pick_at,
};
use cleanup::CleanupState;
use devices::{DeviceGuide, DeviceManagerState};
use selfcheck::SelfCheckState;
use std::cell::RefCell;
use std::rc::Rc;
use widgets::Tone;

/// How fast the board turns by itself when auto-rotate is on.
const AUTO_ROTATE_RAD_PER_SEC: f32 = 0.35;
/// Pointer travel below this many pixels is a click, not a drag.
const CLICK_SLOP: f32 = 4.;
/// Height of the 3D scene viewport.
const SCENE_HEIGHT: f32 = 440.;

/// A pointer press on the scene: where it started and where it was last.
#[derive(Clone, Copy, Debug)]
struct SceneDrag {
    start_x: f32,
    start_y: f32,
    last_x: f32,
    last_y: f32,
    moved: bool,
}

/// The hardware center's view state: the orbit camera, pointer and selection
/// state, the label and auto-rotate toggles, the self-check panel, and the
/// part statuses the last self-check reported.
pub(in crate::frontend) struct HardwareState {
    pub camera: Camera,
    drag: Option<SceneDrag>,
    hover: Option<PartId>,
    selected: Option<PartId>,
    labels: bool,
    auto_rotate: bool,
    last_rotate: Option<Instant>,
    scene_bounds: Rc<RefCell<Option<Bounds<Pixels>>>>,
    selfcheck: SelfCheckState,
    cleanup: CleanupState,
    apps: AppsState,
    devices: DeviceManagerState,
    polled_epoch: Option<u64>,
    status_overrides: Vec<(PartId, PartStatus)>,
}

impl Default for HardwareState {
    fn default() -> HardwareState {
        HardwareState {
            camera: Camera::reset(),
            drag: None,
            hover: None,
            selected: None,
            labels: true,
            auto_rotate: false,
            last_rotate: None,
            scene_bounds: Rc::new(RefCell::new(None)),
            selfcheck: SelfCheckState::default(),
            cleanup: CleanupState::default(),
            apps: AppsState::default(),
            devices: DeviceManagerState::default(),
            polled_epoch: None,
            status_overrides: Vec::new(),
        }
    }
}

impl Desktop {
    /// The hardware center's camera, selection and part states, as read by
    /// the test controls.
    pub(in crate::frontend) fn hardware_test_state(&self) -> Value {
        let model = scene::scene_model(self.snapshot.as_deref(), &self.hardware.status_overrides);
        let dm_loaded = self.held.devices.get().is_some();
        let dm_total = self.held.devices.get().map_or(0, |tree| tree.devices.len());
        let dm_visible = {
            let query = self.hardware.devices.query.to_lowercase();
            let include_hidden = self.hardware.devices.include_hidden;
            self.held.devices.get().map_or(0, |tree| {
                tree.devices
                    .iter()
                    .filter(|node| {
                        if !include_hidden && !node.present {
                            return false;
                        }
                        if query.is_empty() {
                            return true;
                        }
                        node.name.to_lowercase().contains(&query)
                            || node.description.to_lowercase().contains(&query)
                            || node.class_key.to_lowercase().contains(&query)
                            || node.id.to_lowercase().contains(&query)
                            || node.manufacturer.to_lowercase().contains(&query)
                    })
                    .count()
            })
        };
        let dm_details = self
            .hardware
            .devices
            .selected
            .as_ref()
            .is_some_and(|id| self.held.device_details.contains_key(id));
        json!({
            "yaw": self.hardware.camera.yaw,
            "pitch": self.hardware.camera.pitch,
            "distance": self.hardware.camera.distance,
            "hover": self.hardware.hover.map(PartId::key),
            "selected": self.hardware.selected.map(PartId::key),
            "labels": self.hardware.labels,
            "autoRotate": self.hardware.auto_rotate,
            "selfCheckOpen": self.hardware.selfcheck.open,
            "selfCheck": self.hardware.selfcheck.report.as_ref().map(|report| {
                let counts = report.counts();
                json!({
                    "pass": counts.pass,
                    "warn": counts.warn,
                    "fail": counts.fail,
                    "skipped": counts.skipped,
                    "total": counts.total,
                    "worst": report.worst().key(),
                    "items": report
                        .items
                        .iter()
                        .map(|item| json!({"id": item.id, "status": item.status.key()}))
                        .collect::<Vec<_>>(),
                })
            }),
            "deviceManager": {
                "loaded": dm_loaded,
                "total": dm_total,
                "visible": dm_visible,
                "query": self.hardware.devices.query,
                "includeHidden": self.hardware.devices.include_hidden,
                "view": match self.hardware.devices.view {
                    devices::DeviceView::ByClass => "byClass",
                    devices::DeviceView::ByConnection => "byConnection",
                },
                "selected": self.hardware.devices.selected,
                "tab": self.hardware.devices.tab.key(),
                "detailsLoaded": dm_details,
                "driversOpen": self.hardware.devices.drivers_open,
                "driversLoaded": self.held.driver_packages.came(),
                "drivers": self.held.driver_packages.get().map_or(0, |list| list.len()),
                "updatesRequested": self.hardware.devices.updates_requested,
                "updatesLoaded": self.held.driver_updates.came(),
                "updatesUnavailable": self
                    .held
                    .driver_updates
                    .get()
                    .is_some_and(|search| search.unavailable),
                "updates": self
                    .held
                    .driver_updates
                    .get()
                    .map_or(0, |search| search.updates.len()),
                "selectedResources": self
                    .hardware
                    .devices
                    .selected
                    .as_ref()
                    .and_then(|id| self.held.device_details.get(id))
                    .map(|details| {
                        json!({
                            "memory": details.resources.memory.len(),
                            "io": details.resources.io.len(),
                            "interrupts": details.resources.interrupts.len(),
                            "dma": details.resources.dma.len(),
                        })
                    }),
                "selectedEvents": self
                    .hardware
                    .devices
                    .selected
                    .as_ref()
                    .and_then(|id| self.held.device_details.get(id))
                    .map(|details| details.events.len()),
                "selectedEventsUnavailable": self
                    .hardware
                    .devices
                    .selected
                    .as_ref()
                    .and_then(|id| self.held.device_details.get(id))
                    .is_some_and(|details| details.events_unavailable),
                "selectedPower": self
                    .hardware
                    .devices
                    .selected
                    .as_ref()
                    .and_then(|id| self.held.device_details.get(id))
                    .map(|details| {
                        json!({
                            "canWake": details.power.can_wake,
                            "wakeArmed": details.power.wake_armed,
                        })
                    }),
            },
            "cleanup": {
                "scanned": self.held.cleanup_scan.get().is_some(),
                "categories": self.held.cleanup_scan.get().map_or(0, |list| list.len()),
                "selected": self.hardware.cleanup.selected.len(),
                "confirmOpen": self.hardware.cleanup.confirm_open,
                "showResult": self.hardware.cleanup.show_result,
                "resultFreed": self.held.cleanup_result.get().map_or(0, |result| result.freed_bytes),
            },
            "deviceAction": {
                "pending": self.hardware.devices.pending_action.is_some(),
                "pendingKind": self.hardware.devices.pending_action.as_ref().map(|action| action.kind.key()),
                "busy": self.hardware.devices.in_flight.is_some(),
                "feedbackKind": self.hardware.devices.action_feedback.as_ref().map(|feedback| feedback.kind.key()),
                "deleteDriver": self.hardware.devices.pending_action.as_ref().is_some_and(|action| action.delete_driver),
                "feedbackOk": self.hardware.devices.action_feedback.as_ref().map(|feedback| feedback.ok),
                "feedbackReboot": self.hardware.devices.action_feedback.as_ref().map(|feedback| feedback.reboot_required),
                "feedbackCode": self.hardware.devices.action_feedback.as_ref().and_then(|feedback| feedback.code),
                "feedbackGuide": self.hardware.devices.action_feedback.as_ref().and_then(|feedback| feedback.guide.map(|guide| match guide {
                    DeviceGuide::Resolve => "resolve",
                    DeviceGuide::Update => "update",
                })),
            },
            "apps": {
                "count": self.held.installed_apps.get().map_or(0, |list| list.len()),
                "visible": self.held.installed_apps.get().map_or(0, |list| {
                    let query = self.hardware.apps.query.as_str();
                    list.iter()
                        .filter(|app| {
                            query.is_empty()
                                || app.name.to_lowercase().contains(query)
                                || app.publisher.to_lowercase().contains(query)
                                || app.version.to_lowercase().contains(query)
                        })
                        .count()
                }),
                "confirm": self.hardware.apps.confirm.is_some(),
                "launched": self.hardware.apps.launched.clone(),
            },
            "parts": model.parts.len(),
            "visuals": model
                .visuals
                .iter()
                .map(|(part, visual)| {
                    json!({
                        "part": part.key(),
                        "status": match visual.status {
                            PartStatus::Unknown => "unknown",
                            PartStatus::Healthy => "healthy",
                            PartStatus::Busy => "busy",
                            PartStatus::Warn => "warn",
                            PartStatus::Fault => "fault",
                        },
                        "intensity": visual.intensity,
                    })
                })
                .collect::<Vec<_>>(),
        })
    }

    /// Asks once per page visit for the privileged service state the
    /// self-check reads and the device tree the device manager shows.
    pub(in crate::frontend) fn poll_hardware(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let epoch = self.nav.page_epoch;
        if self.hardware.polled_epoch != Some(epoch) {
            self.hardware.polled_epoch = Some(epoch);
            self.request(
                crate::app_command::AppCommand::PrivilegedServiceStatus,
                Some(Answer::Privilege),
                crate::app_command::RequestMeta::default(),
                window,
                cx,
            );
            self.request(
                crate::app_command::AppCommand::ListDevices {
                    include_hidden: self.hardware.devices.include_hidden,
                },
                Some(Answer::Devices),
                crate::app_command::RequestMeta::default(),
                window,
                cx,
            );
            self.request(
                crate::app_command::AppCommand::ListVolumes,
                Some(Answer::Volumes),
                crate::app_command::RequestMeta::default(),
                window,
                cx,
            );
            if self.net_lists.startup.is_none() {
                self.request(
                    crate::app_command::AppCommand::ListStartup,
                    Some(Answer::Startup),
                    crate::app_command::RequestMeta::default(),
                    window,
                    cx,
                );
            }
            // A fixture injects its cleanup scan and installed apps; a live
            // run reads both once in the background.
            if self.options.fixture.is_none() {
                self.request(
                    crate::app_command::AppCommand::ScanCleanup,
                    Some(Answer::CleanupScan),
                    crate::app_command::RequestMeta::default(),
                    window,
                    cx,
                );
                self.request(
                    crate::app_command::AppCommand::ListInstalledApps,
                    Some(Answer::InstalledApps),
                    crate::app_command::RequestMeta::default(),
                    window,
                    cx,
                );
            }
        }
    }

    pub(in crate::frontend) fn hardware_view(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.nav.palette;
        if self.hardware.auto_rotate && !cx.reduce_motion() {
            let now = Instant::now();
            let elapsed = self
                .hardware
                .last_rotate
                .map_or(0.016, |last| (now - last).as_secs_f32().min(0.1));
            self.hardware.last_rotate = Some(now);
            let turn = std::f32::consts::TAU;
            self.hardware.camera.yaw =
                (self.hardware.camera.yaw + elapsed * AUTO_ROTATE_RAD_PER_SEC) % turn;
            cx.notify();
            window.request_animation_frame();
        } else {
            self.hardware.last_rotate = None;
        }
        let model = Rc::new(scene::scene_model(
            self.snapshot.as_deref(),
            &self.hardware.status_overrides,
        ));
        let focus = self.focus_for("hardware-scene", cx);
        let bounds_now = self
            .hardware
            .scene_bounds
            .borrow()
            .map(|bounds| (f32::from(bounds.size.width), f32::from(bounds.size.height)));
        let section = |id: &str, title: String, hint: String, body: AnyElement| {
            div()
                .id(id.to_owned())
                .w_full()
                .p(px(14.))
                .border_1()
                .border_color(p.stroke)
                .rounded(px(8.))
                .bg(p.layer)
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(3.))
                        .child(
                            div()
                                .text_size(theme::font(12.))
                                .font_weight(theme::LABEL_WEIGHT)
                                .text_color(p.muted)
                                .child(title),
                        )
                        .child(
                            div()
                                .text_size(theme::font(11.))
                                .text_color(p.faint)
                                .child(hint),
                        ),
                )
                .child(body)
        };

        // The 3D scene canvas: paints the board and handles the pointer.
        let scene_canvas = {
            let model = model.clone();
            let camera = self.hardware.camera;
            let hover = self.hardware.hover;
            let selected = self.hardware.selected;
            canvas(
                |bounds, _, _| bounds,
                move |bounds, _, window, _| {
                    scene::paint_scene(window, bounds, &model, &camera, hover, selected, &p);
                },
            )
            .absolute()
            .inset_0()
        };
        let leader_canvas = {
            let model = model.clone();
            let camera = self.hardware.camera;
            let labels_on = self.hardware.labels;
            canvas(
                |bounds, _, _| bounds,
                move |bounds, _, window, _| {
                    if labels_on {
                        scene::paint_leaders(window, bounds, &model.parts, &camera, &p);
                    }
                },
            )
            .absolute()
            .inset_0()
        };
        // Records the scene's window-space bounds and asks for one more
        // frame the first time, so the label layer can place its cards.
        let bounds_probe = {
            let slot = self.hardware.scene_bounds.clone();
            canvas(
                move |bounds, window, _| {
                    let mut slot = slot.borrow_mut();
                    let first = slot.is_none();
                    *slot = Some(bounds);
                    drop(slot);
                    if first {
                        window.request_animation_frame();
                    }
                    bounds
                },
                |_, _, _, _| {},
            )
            .absolute()
            .inset_0()
        };

        // Label cards above the board, one per annotated part.
        let mut labels: Vec<AnyElement> = Vec::new();
        if self.hardware.labels
            && let Some((width, height)) = bounds_now
        {
            for placement in scene::label_layout(&model.parts, &self.hardware.camera, width, height)
            {
                let part = placement.part;
                let visual = model
                    .visuals
                    .get(&part)
                    .copied()
                    .unwrap_or_else(PartVisual::unknown);
                let tint = scene::status_tint(visual.status, &p);
                labels.push(
                    div()
                        .id(SharedString::from(format!("hardware-label-{}", part.key())))
                        .absolute()
                        .left(px(placement.x))
                        .top(px(placement.y))
                        .w(px(placement.width))
                        .h(px(scene::LABEL_HEIGHT))
                        .px(px(8.))
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(6.))
                        .rounded(px(12.))
                        .bg(p.tip.opacity(0.94))
                        .border_1()
                        .border_color(if self.hardware.selected == Some(part) {
                            p.accent
                        } else {
                            p.stroke
                        })
                        .text_size(theme::font(10.5))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _, _, cx| {
                                if part == PartId::SelfCheck {
                                    this.hardware.selfcheck.open = true;
                                }
                                this.hardware.selected = Some(part);
                                cx.stop_propagation();
                                cx.notify();
                            }),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_color(p.ink)
                                .child(label(part.label_key())),
                        )
                        .child(div().w(px(1.)).h(px(10.)).flex_shrink_0().bg(p.stroke))
                        .child(
                            div()
                                .flex_shrink_0()
                                .text_color(tint)
                                .font_weight(theme::LABEL_WEIGHT)
                                .child(scene::status_label(visual.status)),
                        )
                        .child(crate::frontend::layout::anchor_probe(
                            SharedString::from(format!("hardware-label-{}", part.key())),
                            self.nav.anchors.clone(),
                        ))
                        .into_any_element(),
                );
            }
        }

        // Toolbar over the top-right corner of the scene.
        let anchors = self.nav.anchors.clone();
        let is_test = self.options.test;
        let toolbar = div()
            .absolute()
            .top(px(10.))
            .right(px(10.))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(4.))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                self.btn_small_icon_named(
                    "hardware-scene-zoom-in",
                    label("hardware.scene.zoomIn"),
                    "PlusIcon",
                    13.,
                    Tone::Ghost,
                )
                .when(is_test, |button| {
                    button.child(crate::frontend::layout::anchor_probe(
                        "hardware-scene-zoom-in",
                        anchors.clone(),
                    ))
                })
                .on_click(cx.listener(|this, _, _, cx| {
                    this.hardware.camera.zoom(1.);
                    cx.notify();
                })),
            )
            .child(
                self.btn_small_icon_named(
                    "hardware-scene-zoom-out",
                    label("hardware.scene.zoomOut"),
                    "MinusIcon",
                    13.,
                    Tone::Ghost,
                )
                .when(is_test, |button| {
                    button.child(crate::frontend::layout::anchor_probe(
                        "hardware-scene-zoom-out",
                        anchors.clone(),
                    ))
                })
                .on_click(cx.listener(|this, _, _, cx| {
                    this.hardware.camera.zoom(-1.);
                    cx.notify();
                })),
            )
            .child(
                self.btn_small_icon_named(
                    "hardware-scene-reset",
                    label("hardware.scene.reset"),
                    "ResetIcon",
                    13.,
                    Tone::Ghost,
                )
                .when(is_test, |button| {
                    button.child(crate::frontend::layout::anchor_probe(
                        "hardware-scene-reset",
                        anchors.clone(),
                    ))
                })
                .on_click(cx.listener(|this, _, _, cx| {
                    this.hardware.camera = Camera::reset();
                    cx.notify();
                })),
            )
            .child(
                self.btn_small_icon_named(
                    "hardware-scene-auto-rotate",
                    label("hardware.scene.autoRotate"),
                    "RefreshIcon",
                    13.,
                    if self.hardware.auto_rotate {
                        Tone::Accent
                    } else {
                        Tone::Ghost
                    },
                )
                .when(is_test, |button| {
                    button.child(crate::frontend::layout::anchor_probe(
                        "hardware-scene-auto-rotate",
                        anchors.clone(),
                    ))
                })
                .on_click(cx.listener(|this, _, _, cx| {
                    this.hardware.auto_rotate = !this.hardware.auto_rotate;
                    this.hardware.last_rotate = None;
                    cx.notify();
                })),
            )
            .child(
                self.btn_small_icon_named(
                    "hardware-scene-labels",
                    label("hardware.scene.labels"),
                    if self.hardware.labels {
                        "EyeIcon"
                    } else {
                        "EyeOffIcon"
                    },
                    13.,
                    if self.hardware.labels {
                        Tone::Accent
                    } else {
                        Tone::Ghost
                    },
                )
                .when(is_test, |button| {
                    button.child(crate::frontend::layout::anchor_probe(
                        "hardware-scene-labels",
                        anchors.clone(),
                    ))
                })
                .on_click(cx.listener(|this, _, _, cx| {
                    this.hardware.labels = !this.hardware.labels;
                    cx.notify();
                })),
            )
            .child(
                self.btn_small_icon_named(
                    "hardware-selfcheck-start",
                    label("hardware.selfcheck.start"),
                    "ShieldCheckIcon",
                    13.,
                    Tone::Accent,
                )
                .when(is_test, |button| {
                    button.child(crate::frontend::layout::anchor_probe(
                        "hardware-selfcheck-start",
                        anchors.clone(),
                    ))
                })
                .on_click(cx.listener(|this, _, _, cx| {
                    this.hardware.selfcheck.open = !this.hardware.selfcheck.open;
                    cx.notify();
                })),
            );

        // The selected part's detail card, on the right of the scene.
        let detail_card = self
            .hardware
            .selected
            .filter(|part| *part != PartId::Board)
            .map(|part| {
                let visual = model
                    .visuals
                    .get(&part)
                    .copied()
                    .unwrap_or_else(PartVisual::unknown);
                let (spec, live) = scene::part_detail(part, self.snapshot.as_deref(), &visual);
                let tint = scene::status_tint(visual.status, &p);
                div()
                    .absolute()
                    .top(px(40.))
                    .left(px(0.))
                    .right(px(0.))
                    .flex()
                    .justify_center()
                    .child(
                        div()
                            .id("hardware-part-detail")
                            .w(px(256.))
                            .p(px(10.))
                            .rounded(px(8.))
                            .bg(p.tip.opacity(0.96))
                            .border_1()
                            .border_color(p.stroke)
                            .flex()
                            .flex_col()
                            .gap(px(5.))
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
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
                                            .truncate()
                                            .text_size(theme::font(12.))
                                            .font_weight(theme::LABEL_WEIGHT)
                                            .text_color(p.ink)
                                            .child(label(part.label_key())),
                                    )
                                    .child(
                                        div()
                                            .flex_shrink_0()
                                            .text_size(theme::font(10.5))
                                            .font_weight(theme::LABEL_WEIGHT)
                                            .text_color(tint)
                                            .child(scene::status_label(visual.status)),
                                    )
                                    .child(
                                        self.btn_small_icon_named(
                                            "hardware-detail-close",
                                            label("hardware.detail.close"),
                                            "CloseIcon",
                                            12.,
                                            Tone::Ghost,
                                        )
                                        .when(is_test, |button| {
                                            button.child(crate::frontend::layout::anchor_probe(
                                                "hardware-detail-close",
                                                anchors.clone(),
                                            ))
                                        })
                                        .on_click(
                                            cx.listener(|this, _, _, cx| {
                                                this.hardware.selected = None;
                                                cx.notify();
                                            }),
                                        ),
                                    ),
                            )
                            .when(!spec.is_empty(), |card| {
                                card.child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap(px(2.))
                                        .child(
                                            div()
                                                .text_size(theme::font(10.))
                                                .text_color(p.faint)
                                                .child(label("hardware.detail.specs")),
                                        )
                                        .child(
                                            div()
                                                .text_size(theme::font(11.))
                                                .text_color(p.muted)
                                                .child(spec),
                                        ),
                                )
                            })
                            .when(!live.is_empty(), |card| {
                                card.child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap(px(2.))
                                        .child(
                                            div()
                                                .text_size(theme::font(10.))
                                                .text_color(p.faint)
                                                .child(label("hardware.detail.live")),
                                        )
                                        .child(
                                            div()
                                                .text_size(theme::font(11.))
                                                .text_color(p.ink)
                                                .font_features(theme::tabular())
                                                .child(live),
                                        ),
                                )
                            })
                            .child(
                                self.btn_small(
                                    "hardware-detail-locate",
                                    label("hardware.detail.locate"),
                                    Some("SearchIcon"),
                                    Tone::Plain,
                                )
                                .when(is_test, |button| {
                                    button.child(crate::frontend::layout::anchor_probe(
                                        "hardware-detail-locate",
                                        anchors.clone(),
                                    ))
                                })
                                .on_click(cx.listener(
                                    move |this, _, window, cx| {
                                        this.locate_device_for_part(part, window, cx);
                                        cx.notify();
                                    },
                                )),
                            ),
                    )
                    .into_any_element()
            });

        let scene_surface = div()
            .id("hardware-scene-surface")
            .relative()
            .w_full()
            .h(px(SCENE_HEIGHT))
            .rounded(px(8.))
            .border_1()
            .border_color(p.stroke)
            .bg(p.layer)
            .overflow_hidden()
            .track_focus(&focus)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                let key = event.keystroke.key.to_ascii_lowercase();
                let mut handled = true;
                match key.as_str() {
                    "left" => this.hardware.camera.drag(-24., 0.),
                    "right" => this.hardware.camera.drag(24., 0.),
                    "up" => this.hardware.camera.drag(0., -16.),
                    "down" => this.hardware.camera.drag(0., 16.),
                    "+" | "=" => this.hardware.camera.zoom(1.),
                    "-" | "_" => this.hardware.camera.zoom(-1.),
                    "home" => this.hardware.camera = Camera::reset(),
                    "enter" | "space" => match this.hardware.selected {
                        Some(PartId::SelfCheck) => this.hardware.selfcheck.open = true,
                        Some(_) => {}
                        None => handled = false,
                    },
                    "escape" => {
                        this.hardware.selected = None;
                        this.hardware.selfcheck.open = false;
                    }
                    _ => handled = false,
                }
                if handled {
                    cx.stop_propagation();
                    cx.notify();
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    this.focus_for("hardware-scene", cx).focus(window, cx);
                    let x = f32::from(event.position.x);
                    let y = f32::from(event.position.y);
                    this.hardware.drag = Some(SceneDrag {
                        start_x: x,
                        start_y: y,
                        last_x: x,
                        last_y: y,
                        moved: false,
                    });
                    cx.notify();
                }),
            )
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                if this.hardware.drag.is_some() {
                    if !event.dragging() {
                        this.hardware.drag = None;
                        cx.notify();
                        return;
                    }
                    let x = f32::from(event.position.x);
                    let y = f32::from(event.position.y);
                    let mut turn: Option<(f32, f32)> = None;
                    if let Some(drag) = this.hardware.drag.as_mut() {
                        let dx = x - drag.last_x;
                        let dy = y - drag.last_y;
                        if !drag.moved
                            && ((x - drag.start_x).powi(2) + (y - drag.start_y).powi(2)).sqrt()
                                > CLICK_SLOP
                        {
                            drag.moved = true;
                            turn = Some((x - drag.start_x, y - drag.start_y));
                        } else if drag.moved {
                            turn = Some((dx, dy));
                        }
                        drag.last_x = x;
                        drag.last_y = y;
                    }
                    if let Some((dx, dy)) = turn {
                        this.hardware.camera.drag(dx, dy);
                    }
                    cx.notify();
                    return;
                }
                // Hover feedback: pick the part under the pointer.
                let Some(bounds) = *this.hardware.scene_bounds.borrow() else {
                    return;
                };
                let width = f32::from(bounds.size.width);
                let height = f32::from(bounds.size.height);
                let screen = ScreenPoint {
                    x: f32::from(event.position.x) - f32::from(bounds.origin.x),
                    y: f32::from(event.position.y) - f32::from(bounds.origin.y),
                };
                let model =
                    scene::scene_model(this.snapshot.as_deref(), &this.hardware.status_overrides);
                let hover = pick_at(&model.parts, &this.hardware.camera, width, height, screen)
                    .filter(|part| *part != PartId::Board);
                if hover != this.hardware.hover {
                    this.hardware.hover = hover;
                    cx.notify();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    let Some(drag) = this.hardware.drag.take() else {
                        return;
                    };
                    if drag.moved {
                        cx.notify();
                        return;
                    }
                    if let Some(bounds) = *this.hardware.scene_bounds.borrow() {
                        let width = f32::from(bounds.size.width);
                        let height = f32::from(bounds.size.height);
                        let screen = ScreenPoint {
                            x: drag.last_x - f32::from(bounds.origin.x),
                            y: drag.last_y - f32::from(bounds.origin.y),
                        };
                        let model = scene::scene_model(
                            this.snapshot.as_deref(),
                            &this.hardware.status_overrides,
                        );
                        let hit =
                            pick_at(&model.parts, &this.hardware.camera, width, height, screen);
                        if hit == Some(PartId::SelfCheck) {
                            this.hardware.selfcheck.open = true;
                        }
                        this.hardware.selected = hit;
                    }
                    cx.notify();
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    if this.hardware.drag.take().is_some() {
                        cx.notify();
                    }
                }),
            )
            .on_scroll(cx.listener(|this, event: &ScrollEvent, _, cx| {
                let lines = match event.delta {
                    ScrollDelta::Lines(delta) => delta.y,
                    ScrollDelta::Pixels(delta) => f32::from(delta.y) / 40.,
                    ScrollDelta::Pages(delta) => delta.y * 4.,
                };
                if lines.abs() > 0.001 {
                    this.hardware.camera.zoom(lines * 0.6);
                    cx.stop_propagation();
                    cx.notify();
                }
            }))
            .child(crate::frontend::layout::anchor_probe(
                "hardware-scene",
                anchors.clone(),
            ))
            .child(scene_canvas)
            .child(leader_canvas)
            .children(labels)
            .when_some(detail_card, |surface, card| surface.child(card))
            .child(toolbar)
            .child(bounds_probe);

        let selfcheck_body = self.hardware_selfcheck_body(window, cx);
        let devices_body = self.hardware_devices_body(window, cx);

        div()
            .size_full()
            .min_h_0()
            .px(px(12.))
            .child(
                div()
                    .id("hardware-content")
                    .size_full()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .pt(px(4.))
                    .pb(px(32.))
                    .child(section(
                        "hardware-scene",
                        label("hardware.scene.title"),
                        label("hardware.scene.hint"),
                        scene_surface.into_any_element(),
                    ))
                    .child(section(
                        "hardware-selfcheck",
                        label("hardware.selfcheck.title"),
                        label("hardware.selfcheck.hint"),
                        selfcheck_body,
                    ))
                    .child(section(
                        "hardware-devices",
                        label("hardware.devices.title"),
                        label("hardware.devices.hint"),
                        devices_body,
                    )),
            )
            .into_any_element()
    }
}
