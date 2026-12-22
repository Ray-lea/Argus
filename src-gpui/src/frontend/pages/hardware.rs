//! Hardware center: an interactive 3D vector motherboard driven by live
//! hardware readings, a self-check panel, and the device manager.
mod apps;
mod cleanup;
mod devices;
mod diag;
mod scene;
mod selfcheck;

use super::*;
use apps::AppsState;
use argus_view_logic::hardware_scene::{
    Appearance, COLOR_PRESETS, Camera, CircuitZone, DeviceForm, MAX_MESH_BYTES, MeshModel, PartId,
    PartStatus, PartVisual, RegionLook, ScreenPoint, SurfaceStyle, ZoneId, parse_mesh, pick_at,
    pick_mesh_region,
};
use cleanup::CleanupState;
use devices::{DeviceGuide, DeviceManagerState};
use gpui_kit::gpui::ScrollHandle;
use selfcheck::SelfCheckState;
use std::cell::RefCell;
use std::rc::Rc;
use widgets::Tone;

/// How fast the board turns by itself when auto-rotate is on.
const AUTO_ROTATE_RAD_PER_SEC: f32 = 0.35;
/// Pointer travel below this many pixels is a click, not a drag.
const CLICK_SLOP: f32 = 4.;
/// Default, minimum and maximum height of the 3D scene viewport.
pub const HW_SCENE_DEFAULT: f32 = 440.;
pub const HW_SCENE_MIN: f32 = 240.;
pub const HW_SCENE_MAX: f32 = 760.;
/// Default width of the self-check sidebar on the right of the 3D scene.
pub const HW_SIDEBAR_DEFAULT: f32 = 340.;
pub const HW_SIDEBAR_MIN: f32 = 220.;
pub const HW_SIDEBAR_MAX: f32 = 520.;
/// Default and limit widths of the device details pane beside the device tree.
pub const DEVICE_DETAIL_DEFAULT: f32 = 330.;
pub const DEVICE_DETAIL_MIN: f32 = 240.;
pub const DEVICE_DETAIL_MAX: f32 = 560.;
/// Gap between the splitter handle and the sidebar body.
const HW_SPLITTER_GAP: f32 = 8.;
const HW_SPLITTER_WIDTH: f32 = 12.;
/// Vertical gap between the scene row and the device manager section.
const HW_CONTENT_GAP: f32 = 12.;
/// Hit height of the horizontal splitter under the scene.
const HW_H_SPLITTER_HEIGHT: f32 = 12.;
const KEY_STEP: f32 = 16.;

/// A pointer press on the scene: where it started and where it was last.
/// When `pan` is true the drag pans the camera target instead of rotating.
#[derive(Clone, Copy, Debug)]
struct SceneDrag {
    start_x: f32,
    start_y: f32,
    last_x: f32,
    last_y: f32,
    moved: bool,
    pan: bool,
}

/// Which model region an appearance editor changes: a built-in part or an
/// imported mesh region.
#[derive(Clone, Debug)]
enum AppearanceTarget {
    Part(String),
    Region(String),
}

/// Packs an RGB triple into the `0xRRGGBB` form `rgb()` takes.
fn packed_rgb(color: [u8; 3]) -> u32 {
    (u32::from(color[0]) << 16) | (u32::from(color[1]) << 8) | u32::from(color[2])
}

/// The circuit zone whose vector badge is under a viewport pixel.
fn zone_at(
    zones: &[CircuitZone],
    camera: &Camera,
    width: f32,
    height: f32,
    screen: ScreenPoint,
) -> Option<ZoneId> {
    let mut best: Option<(f32, ZoneId)> = None;
    for zone in zones {
        let Some(anchor) = camera.project(zone.anchor, width, height) else {
            continue;
        };
        let distance = ((anchor.x - screen.x).powi(2) + (anchor.y - screen.y).powi(2)).sqrt();
        if distance <= 15. && best.is_none_or(|(best_distance, _)| distance < best_distance) {
            best = Some((distance, zone.id));
        }
    }
    best.map(|(_, id)| id)
}

/// The hardware center's view state: the orbit camera, pointer and selection
/// state, the label and auto-rotate toggles, the self-check panel, and the
/// part statuses the last self-check reported.
pub(in crate::frontend) struct HardwareState {
    pub camera: Camera,
    /// The form the camera was last framed for, so switching to a portable
    /// model refits it once the scene bounds are known.
    camera_form: Option<DeviceForm>,
    drag: Option<SceneDrag>,
    hover: Option<PartId>,
    selected: Option<PartId>,
    hover_zone: Option<ZoneId>,
    selected_zone: Option<ZoneId>,
    zones_visible: bool,
    labels: bool,
    labels_all: bool,
    /// When `Some`, only parts in that category get labels.
    labels_filter: Option<argus_view_logic::hardware_scene::PartCategory>,
    auto_rotate: bool,
    last_rotate: Option<Instant>,
    scene_bounds: Rc<RefCell<Option<Bounds<Pixels>>>>,
    selfcheck: SelfCheckState,
    cleanup: CleanupState,
    apps: AppsState,
    devices: DeviceManagerState,
    polled_epoch: Option<u64>,
    status_overrides: Vec<(PartId, PartStatus)>,
    /// The page's scroll container, so "locate in device manager" can bring
    /// the device manager section into view.
    content_scroll: ScrollHandle,
    /// Scroll handle for the self-check panel, used to reveal an opened test.
    selfcheck_scroll: ScrollHandle,
    /// The machine's firmware identity: used to detect the model form and to
    /// show the full model name at the bottom of the scene.
    identity: argus_core::hardware::SystemIdentity,
    /// The device model drawn in the scene: the desktop board or a portable
    /// form, auto-detected from the firmware identity and cycleable in the
    /// scene toolbar.
    form: DeviceForm,
    /// Whether the scene toolbar's model button chose the form by hand, so
    /// the automatic detection leaves it alone.
    form_manual: bool,
    /// The imported custom board model, when one is in use.
    custom_model: Option<argus_view_logic::hardware_scene::custom::CustomBoardModel>,
    /// The imported 3D mesh model (OBJ or STL), when one is in use.
    mesh_model: Option<Rc<MeshModel>>,
    /// The mesh region under the pointer and the selected region.
    hover_region: Option<usize>,
    selected_region: Option<usize>,
    /// Per-part and per-region colour and surface style overrides.
    appearance: Appearance,
    /// Whether the saved custom model was looked up on disk yet.
    custom_loaded: bool,
    /// The fixture's 3D import sample: `obj`, `stl` or the default JSON.
    fixture_sample: Option<String>,
    /// Width of the self-check sidebar on the right of the scene, in px.
    pub(in crate::frontend) sidebar_width: f32,
    /// Height of the 3D scene viewport, in px.
    pub(in crate::frontend) scene_height: f32,
}

impl HardwareState {
    /// Width of the device details pane beside the device tree.
    pub(in crate::frontend) fn device_detail_width(&self) -> f32 {
        self.devices.detail_width
    }

    /// Restores the device details pane's saved width.
    pub(in crate::frontend) fn set_device_detail_width(&mut self, width: f32) {
        self.devices.detail_width = width;
    }

    /// Whether a locate-problem request is waiting for the device tree.
    pub(in crate::frontend) fn has_pending_locate_problem(&self) -> bool {
        self.devices.pending_locate_problem
    }

    /// Drops a pending locate-problem request after the device list request fails.
    pub(in crate::frontend) fn cancel_pending_locate_problem(&mut self) {
        self.devices.pending_locate_problem = false;
    }

    /// The form the firmware identity and snapshot imply, unless the toolbar
    /// button chose one by hand.
    fn effective_form(&self, snapshot: Option<&argus_core::Snapshot>) -> DeviceForm {
        if self.form_manual {
            return self.form;
        }
        let has_battery = snapshot.is_some_and(|snapshot| !snapshot.hardware.batteries.is_empty());
        DeviceForm::detect(
            &self.identity.manufacturer,
            &self.identity.product,
            &self.identity.family,
            has_battery,
        )
    }

    /// Refreshes the automatic form choice before drawing the scene.
    fn sync_form(&mut self, snapshot: Option<&argus_core::Snapshot>) {
        if !self.form_manual {
            self.form = self.effective_form(snapshot);
        }
    }

    /// The full model name shown at the bottom of the 3D scene.
    fn display_model(&self) -> String {
        let product = self.identity.product.trim();
        if !product.is_empty() {
            return product.to_owned();
        }
        self.identity.board_product.trim().to_owned()
    }
}

impl Default for HardwareState {
    fn default() -> HardwareState {
        let identity = argus_core::hardware::system_identity();
        let form = DeviceForm::detect(
            &identity.manufacturer,
            &identity.product,
            &identity.family,
            false,
        );
        HardwareState {
            camera: Camera::reset(),
            camera_form: None,
            drag: None,
            hover: None,
            selected: None,
            hover_zone: None,
            selected_zone: None,
            zones_visible: true,
            labels: true,
            labels_all: false,
            labels_filter: None,
            auto_rotate: false,
            last_rotate: None,
            scene_bounds: Rc::new(RefCell::new(None)),
            selfcheck: SelfCheckState::default(),
            cleanup: CleanupState::default(),
            apps: AppsState::default(),
            devices: DeviceManagerState::default(),
            polled_epoch: None,
            status_overrides: Vec::new(),
            content_scroll: ScrollHandle::new(),
            selfcheck_scroll: ScrollHandle::new(),
            identity,
            form,
            form_manual: false,
            custom_model: None,
            mesh_model: None,
            hover_region: None,
            selected_region: None,
            appearance: Appearance::default(),
            custom_loaded: false,
            fixture_sample: None,
            sidebar_width: HW_SIDEBAR_DEFAULT,
            scene_height: HW_SCENE_DEFAULT,
        }
    }
}

/// Formats a rejected custom model into a user-facing message.
fn board_model_error_text(
    error: &argus_view_logic::hardware_scene::custom::BoardModelError,
) -> String {
    let text = label(error.message_key());
    match error.part_name() {
        Some(name) => text.replace("{name}", name),
        None => text,
    }
}

/// Formats a rejected 3D mesh file into a user-facing message.
fn board_mesh_error_text(error: &argus_view_logic::hardware_scene::MeshError) -> String {
    label(error.message_key())
}

impl Desktop {
    /// Chooses which bundled sample the fixture imports through the model
    /// button: `obj`, `stl` or the default JSON custom model.
    pub(in crate::frontend) fn set_board_model_sample(&mut self, sample: String) {
        self.hardware.fixture_sample = Some(sample);
    }

    /// Takes the firmware identity a fixture gives for the hardware center:
    /// it names the machine at the bottom of the scene and lets the automatic
    /// form detection run again.
    pub(in crate::frontend) fn set_system_identity(
        &mut self,
        identity: argus_core::hardware::SystemIdentity,
    ) {
        self.hardware.identity = identity;
        self.hardware.form_manual = false;
        self.hardware.selected_zone = None;
        self.hardware.hover_zone = None;
        self.hardware.selected_region = None;
        self.hardware.hover_region = None;
        self.hardware.sync_form(self.snapshot.as_deref());
    }

    /// The hardware center's camera, selection and part states, as read by
    /// the test controls.
    pub(in crate::frontend) fn hardware_test_state(&self) -> Value {
        let form = self.hardware.effective_form(self.snapshot.as_deref());
        let model = scene::scene_model(
            self.snapshot.as_deref(),
            &self.hardware.status_overrides,
            self.hardware.custom_model.as_ref(),
            form,
        );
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
        let audit_json = self.hardware.selfcheck.report.as_ref().map(|_| {
            let audit = selfcheck::audit_from_desktop(self);
            let counts = audit.counts();
            json!({
                "pass": counts.pass,
                "warn": counts.warn,
                "fail": counts.fail,
                "skipped": counts.skipped,
                "total": counts.total,
                "items": audit
                    .items
                    .iter()
                    .map(|item| {
                        json!({
                            "id": item.id,
                            "kind": item.kind.key(),
                            "status": item.status.key(),
                            "facts": item.facts.len(),
                            "tests": item
                                .tests
                                .iter()
                                .map(|test| test.key())
                                .collect::<Vec<_>>(),
                            "part": item.related_part.map(PartId::key),
                        })
                    })
                    .collect::<Vec<_>>(),
            })
        });
        let running_test = self
            .hardware
            .selfcheck
            .running
            .as_ref()
            .filter(|key| self.awaits(&Answer::HardwareTest((*key).clone())));
        let test_results: serde_json::Map<String, Value> = self
            .held
            .hardware_tests
            .iter()
            .map(|(key, result)| {
                (
                    key.clone(),
                    serde_json::to_value(result).unwrap_or(Value::Null),
                )
            })
            .collect();
        let thermal_tags = scene::thermal_tags(self.snapshot.as_deref(), &model.parts);
        let annotated = argus_view_logic::hardware_scene::board::annotated_parts_for_view(
            &model.parts,
            self.hardware.labels_filter,
            self.hardware.labels_all,
        );
        let part_names: std::collections::BTreeMap<String, String> = annotated
            .iter()
            .map(|id| (id.key(), scene::part_display_name(*id, &model.parts)))
            .collect();
        let part_readings: std::collections::BTreeMap<String, String> = annotated
            .iter()
            .filter_map(|id| {
                scene::part_readings(*id, self.snapshot.as_deref())
                    .map(|reading| (id.key(), reading))
            })
            .collect();
        let mut state = json!({
            "form": form.key(),
            "deviceModel": self.hardware.display_model(),
            "yaw": self.hardware.camera.yaw,
            "pitch": self.hardware.camera.pitch,
            "distance": self.hardware.camera.distance,
            "hover": self.hardware.hover.map(PartId::key),
            "selected": self.hardware.selected.map(PartId::key),
            "hoverZone": self.hardware.hover_zone.map(ZoneId::key),
            "selectedZone": self.hardware.selected_zone.map(ZoneId::key),
            "zonesVisible": self.hardware.zones_visible,
            "zones": model
                .zones
                .iter()
                .map(|zone| json!({
                    "id": zone.id.key(),
                    "part": zone.id.part().map(PartId::key),
                }))
                .collect::<Vec<_>>(),
            "labels": self.hardware.labels,
            "autoRotate": self.hardware.auto_rotate,
            "sceneSidebarWidth": self.hardware.sidebar_width,
            "sceneHeight": self.hardware.scene_height,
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
            "hardwareAudit": audit_json,
            "expandedAudit": self.hardware.selfcheck.expanded_audit.clone(),
            "hardwareTests": {
                "running": running_test,
                "results": test_results,
            },
            "diag": {
                "active": self.hardware.selfcheck.diag.active.map(argus_view_logic::hardware_diag::TestKind::key),
                "screen": self.hardware.selfcheck.diag.screen.map(argus_view_logic::hardware_diag::ScreenPattern::key),
                "keysPressed": self.hardware.selfcheck.diag.keyboard.pressed_count(),
                "keysTotal": self.hardware.selfcheck.diag.keyboard.total(),
                "mouseComplete": self.hardware.selfcheck.diag.mouse.complete(),
                "touchpadComplete": self.hardware.selfcheck.diag.touchpad.complete(),
                "lastSound": self.hardware.selfcheck.diag.last_sound.map(argus_view_logic::hardware_diag::SoundTone::key),
            },
            "thermal": {
                "tags": thermal_tags
                    .iter()
                    .map(|tag| json!({
                        "key": tag.key,
                        "name": tag.name,
                        "value": tag.value,
                        "part": tag.part.map(PartId::key),
                    }))
                    .collect::<Vec<_>>(),
            },
            "serviceBanner": self
                .held
                .privilege
                .get()
                .is_some_and(|status| !widgets::service_connected(status)),
            "customModel": self.hardware.custom_model.is_some(),
            "customModelParts": self
                .hardware
                .custom_model
                .as_ref()
                .map_or(0, |model| model.parts.len()),
            "meshModel": self.hardware.mesh_model.is_some(),
            "meshFormat": self.hardware.mesh_model.as_ref().map(|model| model.format.key()),
            "meshRegions": self
                .hardware
                .mesh_model
                .as_ref()
                .map_or(0, |model| model.regions.len()),
            "meshTriangles": self
                .hardware
                .mesh_model
                .as_ref()
                .map_or(0, |model| model.triangle_count()),
            "meshRegionNames": self.hardware.mesh_model.as_ref().map(|model| {
                model
                    .regions
                    .iter()
                    .map(|region| region.name.clone())
                    .collect::<Vec<_>>()
            }),
            "hoverRegion": self.hardware.hover_region.and_then(|index| {
                self.hardware
                    .mesh_model
                    .as_ref()
                    .and_then(|model| model.regions.get(index))
                    .map(|region| region.name.clone())
            }),
            "selectedRegion": self.hardware.selected_region.and_then(|index| {
                self.hardware
                    .mesh_model
                    .as_ref()
                    .and_then(|model| model.regions.get(index))
                    .map(|region| region.name.clone())
            }),
            "appearance": serde_json::from_str::<Value>(&self.hardware.appearance.to_json())
                .unwrap_or(Value::Null),
            "deviceManager": {
                "loaded": dm_loaded,
                "total": dm_total,
                "visible": dm_visible,
                "detailWidth": self.hardware.devices.detail_width,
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
        });
        state["partNames"] = serde_json::to_value(&part_names).unwrap_or(Value::Null);
        state["partReadings"] = serde_json::to_value(&part_readings).unwrap_or(Value::Null);
        state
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

    /// The file the imported custom board model is kept in.
    fn board_model_path(&self) -> Option<std::path::PathBuf> {
        self.local_data_dir()
            .map(|dir| dir.join("board-model.json"))
    }

    /// The file a saved 3D mesh model of `ext` is kept in.
    fn board_mesh_path(&self, ext: &str) -> Option<std::path::PathBuf> {
        self.local_data_dir()
            .map(|dir| dir.join(format!("board-mesh.{ext}")))
    }

    /// The file the appearance overrides are kept in.
    fn board_appearance_path(&self) -> Option<std::path::PathBuf> {
        self.local_data_dir()
            .map(|dir| dir.join("board-appearance.json"))
    }

    /// Loads the saved appearance overrides and custom model once per page
    /// lifetime. Fixtures skip disk state so tests stay deterministic.
    fn ensure_custom_board_model(&mut self) {
        if self.hardware.custom_loaded {
            return;
        }
        self.hardware.custom_loaded = true;
        if self.options.fixture.is_some() {
            return;
        }
        if let Some(path) = self.board_appearance_path()
            && let Ok(source) = std::fs::read_to_string(path)
            && let Some(appearance) = Appearance::parse(&source)
        {
            self.hardware.appearance = appearance;
        }
        if let Some(path) = self.board_model_path()
            && let Ok(source) = std::fs::read_to_string(path)
        {
            match argus_view_logic::hardware_scene::custom::parse_board_model(&source) {
                Ok(model) => self.hardware.custom_model = Some(model),
                Err(error) => log::warn!("custom board model ignored: key={}", error.message_key()),
            }
        }
        if self.hardware.custom_model.is_none() {
            for ext in ["obj", "stl"] {
                let Some(path) = self.board_mesh_path(ext) else {
                    continue;
                };
                let Ok(bytes) = std::fs::read(&path) else {
                    continue;
                };
                let name = path.file_name().and_then(|name| name.to_str());
                match parse_mesh(&bytes, name) {
                    Ok(model) => {
                        self.hardware.mesh_model = Some(Rc::new(model));
                        break;
                    }
                    Err(error) => {
                        log::warn!("saved board mesh ignored: key={}", error.message_key())
                    }
                }
            }
        }
    }

    /// Opens a file dialog to import a custom board model or a 3D mesh
    /// (OBJ / STL); the fixture uses bundled samples so tests cover the
    /// parse-and-apply path.
    pub(super) fn import_board_model(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.options.fixture.is_some() {
            match self.hardware.fixture_sample.as_deref() {
                Some("obj") => {
                    let source = argus_view_logic::hardware_scene::example_mesh_obj();
                    if let Ok(model) = parse_mesh(source.as_bytes(), Some("example.obj")) {
                        self.apply_mesh_model(model, Some(source.into_bytes()), "obj", cx);
                    }
                }
                Some("stl") => {
                    let source = argus_view_logic::hardware_scene::example_mesh_stl();
                    if let Ok(model) = parse_mesh(source.as_bytes(), Some("example.stl")) {
                        self.apply_mesh_model(model, Some(source.into_bytes()), "stl", cx);
                    }
                }
                _ => {
                    if let Ok(model) = argus_view_logic::hardware_scene::custom::parse_board_model(
                        argus_view_logic::hardware_scene::custom::EXAMPLE_MODEL,
                    ) {
                        self.apply_custom_board_model(model, None, cx);
                    }
                }
            }
            return;
        }
        let dialog = rfd::FileDialog::new()
            .add_filter(label("hardware.model.filter"), &["json", "obj", "stl"])
            .set_title(label("hardware.model.import"));
        let Some(picker) = self.start_picker(
            window,
            cx,
            "board-model",
            dialog,
            crate::platform::file_picker::Pick::File,
        ) else {
            return;
        };
        cx.spawn_in(window, async move |this, cx| {
            let Some(path) = picker.choose().await else {
                return;
            };
            let _ = this.update_in(cx, |this, window, cx| {
                this.load_board_model_path(&path, window, cx);
            });
        })
        .detach();
    }

    /// Reads, validates and applies a model file chosen by the user. OBJ and
    /// STL files become vector meshes; JSON files use the custom part model.
    fn load_board_model_path(
        &mut self,
        path: &std::path::Path,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use argus_view_logic::hardware_scene::custom;
        let bytes = match std::fs::read(path) {
            Ok(bytes) => bytes,
            Err(_) => {
                self.notify_toast(
                    widgets::ToastKind::Error,
                    label("hardware.model.error.json"),
                );
                cx.notify();
                return;
            }
        };
        let ext = path
            .extension()
            .and_then(|extension| extension.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if ext == "obj" || ext == "stl" {
            if bytes.len() > MAX_MESH_BYTES {
                self.notify_toast(
                    widgets::ToastKind::Error,
                    label("hardware.mesh.error.tooLarge"),
                );
                cx.notify();
                return;
            }
            let file_name = path.file_name().and_then(|name| name.to_str());
            match parse_mesh(&bytes, file_name) {
                Ok(model) => self.apply_mesh_model(model, Some(bytes), &ext, cx),
                Err(error) => {
                    self.notify_toast(widgets::ToastKind::Error, board_mesh_error_text(&error));
                    cx.notify();
                }
            }
            return;
        }
        if !ext.is_empty() && ext != "json" {
            self.notify_toast(
                widgets::ToastKind::Error,
                label("hardware.mesh.error.format"),
            );
            cx.notify();
            return;
        }
        if bytes.len() > custom::MAX_MODEL_BYTES {
            self.notify_toast(
                widgets::ToastKind::Error,
                label("hardware.model.error.tooLarge"),
            );
            cx.notify();
            return;
        }
        let Ok(source) = String::from_utf8(bytes) else {
            self.notify_toast(
                widgets::ToastKind::Error,
                label("hardware.model.error.json"),
            );
            cx.notify();
            return;
        };
        match custom::parse_board_model(&source) {
            Ok(model) => self.apply_custom_board_model(model, Some(&source), cx),
            Err(error) => {
                self.notify_toast(widgets::ToastKind::Error, board_model_error_text(&error));
                cx.notify();
            }
        }
    }

    /// Applies a validated model, saves it for later launches and announces it.
    fn apply_custom_board_model(
        &mut self,
        model: argus_view_logic::hardware_scene::custom::CustomBoardModel,
        source: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        if let Some(source) = source
            && let Some(path) = self.board_model_path()
        {
            if let Some(dir) = path.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            if let Err(error) = std::fs::write(&path, source) {
                log::warn!("custom board model not saved: {error}");
            }
            if self.options.fixture.is_none() {
                for ext in ["obj", "stl"] {
                    if let Some(mesh_path) = self.board_mesh_path(ext) {
                        let _ = std::fs::remove_file(mesh_path);
                    }
                }
            }
        }
        let name = model
            .name
            .clone()
            .unwrap_or_else(|| label("hardware.model.untitled"));
        self.hardware.custom_model = Some(model);
        self.hardware.mesh_model = None;
        self.hardware.selected = None;
        self.hardware.hover = None;
        self.hardware.selected_zone = None;
        self.hardware.hover_zone = None;
        self.hardware.selected_region = None;
        self.hardware.hover_region = None;
        self.notify_toast(
            widgets::ToastKind::Info,
            argus_core::tr!("hardware.model.imported", name = name),
        );
        cx.notify();
    }

    /// Applies a validated 3D mesh model, saves it for later launches and
    /// announces it.
    fn apply_mesh_model(
        &mut self,
        model: MeshModel,
        bytes: Option<Vec<u8>>,
        ext: &str,
        cx: &mut Context<Self>,
    ) {
        if let Some(bytes) = bytes
            && self.options.fixture.is_none()
        {
            for other in ["obj", "stl"] {
                if let Some(path) = self.board_mesh_path(other) {
                    let _ = std::fs::remove_file(path);
                }
            }
            if let Some(path) = self.board_mesh_path(ext) {
                if let Some(dir) = path.parent() {
                    let _ = std::fs::create_dir_all(dir);
                }
                if let Err(error) = std::fs::write(&path, bytes) {
                    log::warn!("board mesh not saved: {error}");
                }
            }
            if let Some(path) = self.board_model_path() {
                let _ = std::fs::remove_file(path);
            }
        }
        let name = model
            .name
            .clone()
            .unwrap_or_else(|| label("hardware.model.untitled"));
        let regions = model.regions.len();
        self.hardware.mesh_model = Some(Rc::new(model));
        self.hardware.custom_model = None;
        self.hardware.selected = None;
        self.hardware.hover = None;
        self.hardware.selected_zone = None;
        self.hardware.hover_zone = None;
        self.hardware.selected_region = None;
        self.hardware.hover_region = None;
        self.notify_toast(
            widgets::ToastKind::Info,
            argus_core::tr!("hardware.mesh.imported", name = name, regions = regions),
        );
        cx.notify();
    }

    /// Drops the custom model and returns to the built-in board layout.
    pub(super) fn restore_board_model(&mut self, cx: &mut Context<Self>) {
        if let Some(path) = self.board_model_path() {
            let _ = std::fs::remove_file(path);
        }
        for ext in ["obj", "stl"] {
            if let Some(path) = self.board_mesh_path(ext) {
                let _ = std::fs::remove_file(path);
            }
        }
        self.hardware.custom_model = None;
        self.hardware.mesh_model = None;
        self.hardware.selected = None;
        self.hardware.hover = None;
        self.hardware.selected_zone = None;
        self.hardware.hover_zone = None;
        self.hardware.selected_region = None;
        self.hardware.hover_region = None;
        self.notify_toast(widgets::ToastKind::Info, label("hardware.model.restored"));
        cx.notify();
    }

    /// The current appearance override for an editor target.
    fn look_for(&self, target: &AppearanceTarget) -> RegionLook {
        match target {
            AppearanceTarget::Part(key) => self
                .hardware
                .appearance
                .part(key)
                .cloned()
                .unwrap_or_default(),
            AppearanceTarget::Region(name) => self
                .hardware
                .appearance
                .region(name)
                .cloned()
                .unwrap_or_default(),
        }
    }

    /// Stores an appearance override and saves it for later launches.
    fn apply_look(&mut self, target: AppearanceTarget, look: RegionLook) {
        match target {
            AppearanceTarget::Part(key) => self.hardware.appearance.set_part(&key, look),
            AppearanceTarget::Region(name) => self.hardware.appearance.set_region(&name, look),
        }
        if self.options.fixture.is_none()
            && let Some(path) = self.board_appearance_path()
        {
            if let Some(dir) = path.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            if let Err(error) = std::fs::write(&path, self.hardware.appearance.to_json()) {
                log::warn!("board appearance not saved: {error}");
            }
        }
    }

    /// The colour and surface style editor shown in part, zone and mesh
    /// region cards.
    fn appearance_editor(
        &self,
        target: AppearanceTarget,
        look: RegionLook,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.nav.palette;
        let anchors = self.nav.anchors.clone();
        let is_test = self.options.test;
        let mut color_row = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap(px(4.));
        for (index, preset) in COLOR_PRESETS.iter().enumerate() {
            let preset = *preset;
            let target_click = target.clone();
            let selected = look.color == Some(preset);
            let id = SharedString::from(format!("hardware-appearance-color-{index}"));
            let swatch: Hsla = rgb(packed_rgb(preset)).into();
            color_row = color_row.child(
                div()
                    .id(id.clone())
                    .size(px(16.))
                    .rounded(px(4.))
                    .bg(swatch)
                    .border_1()
                    .border_color(if selected { p.accent } else { p.stroke })
                    .cursor_pointer()
                    .hover(|style| style.border_color(p.accent))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let mut next = this.look_for(&target_click);
                        next.color = if next.color == Some(preset) {
                            None
                        } else {
                            Some(preset)
                        };
                        this.apply_look(target_click.clone(), next);
                        cx.notify();
                    }))
                    .when(is_test, |chip| {
                        chip.child(crate::frontend::layout::anchor_probe(
                            id.clone(),
                            anchors.clone(),
                        ))
                    }),
            );
        }
        let mut style_row = div().flex().flex_row().flex_wrap().gap(px(4.));
        for style in SurfaceStyle::ALL {
            let target_click = target.clone();
            let selected = look.style == Some(style);
            let id = SharedString::from(format!("hardware-appearance-style-{}", style.key()));
            style_row = style_row.child(
                div()
                    .id(id.clone())
                    .px(px(6.))
                    .py(px(2.))
                    .rounded(px(4.))
                    .border_1()
                    .border_color(if selected { p.accent } else { p.stroke })
                    .bg(if selected {
                        p.accent.opacity(0.16)
                    } else {
                        p.layer
                    })
                    .cursor_pointer()
                    .text_size(theme::font(10.))
                    .text_color(if selected { p.accent } else { p.muted })
                    .hover(|style| style.border_color(p.accent))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let mut next = this.look_for(&target_click);
                        next.style = if next.style == Some(style) {
                            None
                        } else {
                            Some(style)
                        };
                        this.apply_look(target_click.clone(), next);
                        cx.notify();
                    }))
                    .when(is_test, |chip| {
                        chip.child(crate::frontend::layout::anchor_probe(
                            id.clone(),
                            anchors.clone(),
                        ))
                    })
                    .child(label(style.label_key())),
            );
        }
        let reset_target = target.clone();
        let reset = div()
            .id("hardware-appearance-reset")
            .px(px(6.))
            .py(px(2.))
            .rounded(px(4.))
            .border_1()
            .border_color(p.stroke)
            .cursor_pointer()
            .text_size(theme::font(10.))
            .text_color(p.muted)
            .hover(|style| style.border_color(p.accent))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |this, _, _, cx| {
                this.apply_look(reset_target.clone(), RegionLook::default());
                cx.notify();
            }))
            .when(is_test, |button| {
                button.child(crate::frontend::layout::anchor_probe(
                    "hardware-appearance-reset",
                    anchors.clone(),
                ))
            })
            .child(label("hardware.appearance.reset"));
        div()
            .flex()
            .flex_col()
            .gap(px(5.))
            .pt(px(5.))
            .border_t_1()
            .border_color(p.stroke)
            .child(
                div()
                    .text_size(theme::font(10.))
                    .text_color(p.faint)
                    .child(label("hardware.appearance.title")),
            )
            .child(color_row)
            .child(style_row)
            .child(div().flex().flex_row().items_center().child(reset))
            .into_any_element()
    }

    /// Fits the scene camera to the current model: the board's reference
    /// volume for desktops, the model's own bounds for portable shells.
    fn fit_hardware_camera(&mut self, model: &scene::SceneModel) {
        let (width, height) = self
            .hardware
            .scene_bounds
            .borrow()
            .map(|bounds| (f32::from(bounds.size.width), f32::from(bounds.size.height)))
            .unwrap_or((0., 0.));
        let portable = self.hardware.mesh_model.is_none()
            && self.hardware.custom_model.is_none()
            && self.hardware.form != DeviceForm::Board;
        if portable && let Some((min, max)) = scene::model_bounds(model) {
            self.hardware.camera.fit_bounds(min, max, width, height);
        } else {
            self.hardware.camera.fit(width, height);
        }
    }

    pub(in crate::frontend) fn hardware_view(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.nav.palette;
        self.hardware.sync_form(self.snapshot.as_deref());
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
        self.ensure_custom_board_model();
        let model = Rc::new(scene::scene_model(
            self.snapshot.as_deref(),
            &self.hardware.status_overrides,
            self.hardware.custom_model.as_ref(),
            self.hardware.form,
        ));
        let focus = self.focus_for("hardware-scene", cx);
        let bounds_now = self
            .hardware
            .scene_bounds
            .borrow()
            .map(|bounds| (f32::from(bounds.size.width), f32::from(bounds.size.height)));
        // Frame portable models once the scene bounds are known; switching
        // back to the desktop board restores the default board view.
        if self.hardware.mesh_model.is_none()
            && self.hardware.custom_model.is_none()
            && self.hardware.camera_form != Some(self.hardware.form)
        {
            if self.hardware.form == DeviceForm::Board {
                self.hardware.camera = Camera::reset();
                self.hardware.camera_form = Some(self.hardware.form);
            } else if bounds_now.is_some_and(|(width, height)| width > 2. && height > 2.) {
                self.fit_hardware_camera(&model);
                self.hardware.camera_form = Some(self.hardware.form);
            } else {
                window.request_animation_frame();
            }
        }
        let section_title = |title: String| {
            div()
                .flex_shrink_0()
                .text_size(theme::font(12.))
                .font_weight(theme::LABEL_WEIGHT)
                .text_color(p.muted)
                .child(title)
        };
        let section_hint = |hint: String| {
            div()
                .min_w_0()
                .text_size(theme::font(11.))
                .text_color(p.faint)
                .child(hint)
        };
        let section = |id: &str, title: String, hint: String, inline: bool, body: AnyElement| {
            let header = if inline {
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(10.))
                    .child(section_title(title))
                    .child(section_hint(hint))
            } else {
                div()
                    .flex()
                    .flex_col()
                    .gap(px(3.))
                    .child(section_title(title))
                    .child(section_hint(hint))
            };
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
                .child(header)
                .child(body)
        };

        // The 3D scene canvas: paints the board or imported mesh and handles
        // the pointer.
        let scene_canvas = {
            let model = model.clone();
            let camera = self.hardware.camera;
            let hover = self.hardware.hover;
            let selected = self.hardware.selected;
            let hover_zone = self.hardware.hover_zone;
            let selected_zone = self.hardware.selected_zone;
            let mesh = self.hardware.mesh_model.clone();
            let appearance = Rc::new(self.hardware.appearance.clone());
            let hover_region = self.hardware.hover_region;
            let selected_region = self.hardware.selected_region;
            canvas(
                |bounds, _, _| bounds,
                move |bounds, _, window, _| {
                    scene::paint_scene(
                        window,
                        bounds,
                        &model,
                        &camera,
                        hover,
                        selected,
                        hover_zone,
                        selected_zone,
                        mesh.as_deref(),
                        &appearance,
                        hover_region,
                        selected_region,
                        &p,
                    );
                },
            )
            .absolute()
            .inset_0()
        };
        let leader_canvas = {
            let model = model.clone();
            let camera = self.hardware.camera;
            let labels_on = self.hardware.labels && self.hardware.mesh_model.is_none();
            let labels_filter = self.hardware.labels_filter;
            let labels_all = self.hardware.labels_all;
            canvas(
                |bounds, _, _| bounds,
                move |bounds, _, window, _| {
                    if labels_on {
                        scene::paint_leaders(
                            window,
                            bounds,
                            &model.parts,
                            &model.zones,
                            &camera,
                            &p,
                            labels_filter,
                            labels_all,
                        );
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

        let anchors = self.nav.anchors.clone();
        let is_test = self.options.test;
        // Label cards above the board, one per annotated part.
        let label_placements: Vec<scene::LabelPlacement> =
            if self.hardware.labels && self.hardware.mesh_model.is_none() {
                bounds_now.map_or_else(Vec::new, |(width, height)| {
                    scene::label_layout(
                        &model.parts,
                        &model.zones,
                        &self.hardware.camera,
                        width,
                        height,
                        self.hardware.labels_filter,
                        self.hardware.labels_all,
                    )
                })
            } else {
                Vec::new()
            };
        let mut labels: Vec<AnyElement> = Vec::new();
        {
            for placement in &label_placements {
                let part = placement.part;
                let visual = model
                    .visuals
                    .get(&part)
                    .copied()
                    .unwrap_or_else(PartVisual::unknown);
                let tint = scene::status_tint(visual.status, &p);
                let name = scene::part_display_name(part, &model.parts);
                let reading = scene::part_readings(part, self.snapshot.as_deref());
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
                                this.hardware.selected_zone = None;
                                cx.stop_propagation();
                                cx.notify();
                            }),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .when(reading.is_none(), |name| name.flex_1())
                                .when(reading.is_some(), |name| name.flex_shrink_0())
                                .text_color(p.ink)
                                .child(name),
                        )
                        .when_some(reading, |row, reading| {
                            let tint = if reading.contains('°') {
                                p.temperature
                            } else if reading.chars().all(|c| matches!(c, '—' | ' ' | '·')) {
                                p.faint
                            } else {
                                p.ink
                            };
                            row.child(div().w(px(1.)).h(px(10.)).flex_shrink_0().bg(p.stroke))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .text_color(tint)
                                        .font_weight(theme::LABEL_WEIGHT)
                                        .font_features(theme::tabular())
                                        .child(reading),
                                )
                        })
                        .child(div().w(px(1.)).h(px(10.)).flex_shrink_0().bg(p.stroke))
                        .child(
                            div()
                                .flex_shrink_0()
                                .text_color(tint)
                                .font_weight(theme::LABEL_WEIGHT)
                                .child(scene::status_label(visual.status)),
                        )
                        .child({
                            let check_id = SharedString::from(format!(
                                "hardware-label-selfcheck-{}",
                                part.key()
                            ));
                            div()
                                .id(check_id.clone())
                                .flex()
                                .flex_shrink_0()
                                .items_center()
                                .justify_center()
                                .size(px(16.))
                                .rounded(px(4.))
                                .text_color(p.muted)
                                .hover(|style| style.bg(p.hover).text_color(p.accent))
                                .role(Role::Button)
                                .aria_label(label("hardware.label.selfcheck"))
                                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.hardware_selfcheck_part(part, window, cx);
                                }))
                                .when(is_test, |button| {
                                    button.child(crate::frontend::layout::anchor_probe(
                                        check_id,
                                        anchors.clone(),
                                    ))
                                })
                                .child(icon("ShieldCheckIcon", p.muted).size(px(11.)))
                        })
                        .child(crate::frontend::layout::anchor_probe(
                            SharedString::from(format!("hardware-label-{}", part.key())),
                            self.nav.anchors.clone(),
                        ))
                        .into_any_element(),
                );
            }
        }

        // Temperature and fan readings pinned beside the parts they belong to.
        let thermal_tag_nodes: Vec<AnyElement> =
            bounds_now.map_or_else(Vec::new, |(width, height)| {
                if self.hardware.mesh_model.is_some() {
                    return Vec::new();
                }
                let tags = scene::thermal_tags(self.snapshot.as_deref(), &model.parts);
                scene::thermal_tag_layout(
                    &tags,
                    &label_placements,
                    &self.hardware.camera,
                    width,
                    height,
                )
                .into_iter()
                .map(|placement| {
                    let missing = placement.value == "—";
                    let tint = if missing {
                        p.faint
                    } else if placement.key.contains("fan") {
                        p.ink
                    } else {
                        p.temperature
                    };
                    let tag_id =
                        SharedString::from(format!("hardware-thermal-tag-{}", placement.key));
                    div()
                        .id(tag_id.clone())
                        .absolute()
                        .left(px(placement.x))
                        .top(px(placement.y))
                        .h(px(scene::THERMAL_TAG_HEIGHT))
                        .px(px(6.))
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(4.))
                        .rounded(px(6.))
                        .bg(p.tip.opacity(0.94))
                        .border_1()
                        .border_color(
                            if self.hardware.selected.is_some()
                                && self.hardware.selected == placement.part
                            {
                                p.accent
                            } else {
                                p.stroke
                            },
                        )
                        .text_size(theme::font(10.))
                        .child(
                            div()
                                .flex_shrink_0()
                                .text_color(p.faint)
                                .child(placement.name),
                        )
                        .child(
                            div()
                                .flex_shrink_0()
                                .font_weight(theme::LABEL_WEIGHT)
                                .text_color(tint)
                                .font_features(theme::tabular())
                                .child(placement.value),
                        )
                        .when(is_test, |tag| {
                            tag.child(crate::frontend::layout::anchor_probe(
                                tag_id,
                                anchors.clone(),
                            ))
                        })
                        .into_any_element()
                })
                .collect()
            });

        // Vector UI badges floating over the board's circuit blocks; clicking
        // one runs the self-check for that block.
        let zone_badges: Vec<AnyElement> = if self.hardware.zones_visible
            && self.hardware.mesh_model.is_none()
            && !model.zones.is_empty()
        {
            bounds_now.map_or_else(Vec::new, |(width, height)| {
                let mut badges = Vec::new();
                for &zone in &model.zones {
                    let Some(anchor) = self.hardware.camera.project(zone.anchor, width, height)
                    else {
                        continue;
                    };
                    if anchor.x < 0. || anchor.x > width || anchor.y < 0. || anchor.y > height {
                        continue;
                    }
                    let visual = zone
                        .id
                        .part()
                        .and_then(|part| model.visuals.get(&part).copied())
                        .unwrap_or_else(PartVisual::unknown);
                    let tint = scene::status_tint(visual.status, &p);
                    let selected = self.hardware.selected_zone == Some(zone.id);
                    let problem = matches!(visual.status, PartStatus::Warn | PartStatus::Fault);
                    let zone_tooltip = label(zone.id.label_key());
                    let badge_id = SharedString::from(format!("hardware-zone-{}", zone.id.key()));
                    badges.push(
                        div()
                            .id(badge_id.clone())
                            .absolute()
                            .left(px(anchor.x - 11.))
                            .top(px(anchor.y - 11.))
                            .size(px(22.))
                            .rounded_full()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_center()
                            .bg(p.tip.opacity(0.92))
                            .border_1()
                            .border_color(if selected {
                                p.accent
                            } else if problem {
                                tint
                            } else {
                                p.stroke
                            })
                            .cursor_pointer()
                            .hover(|style| style.bg(p.hover).border_color(p.accent))
                            .tooltip(move |window, cx| {
                                widgets::tooltip(zone_tooltip.clone(), window, cx)
                            })
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.hardware_selfcheck_zone(zone, window, cx);
                            }))
                            .when(is_test, |badge| {
                                badge.child(crate::frontend::layout::anchor_probe(
                                    badge_id,
                                    anchors.clone(),
                                ))
                            })
                            .child(icon(zone.id.icon_name(), tint).size(px(11.)))
                            .into_any_element(),
                    );
                }
                badges
            })
        } else {
            Vec::new()
        };

        // Toolbar over the top-right corner of the scene: one capsule group
        // with rounded ends and a small gap between the icon buttons so
        // adjacent accent toggles stay distinct.
        let fit_model = model.clone();
        let reset_model = model.clone();
        let toolbar = div()
            .absolute()
            .top(px(10.))
            .right(px(10.))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(2.))
            .p(px(3.))
            .rounded_full()
            .border_1()
            .border_color(p.stroke)
            .bg(p.layer.opacity(0.94))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                self.btn_small_icon_named(
                    "hardware-scene-zoom-in",
                    label("hardware.scene.zoomIn"),
                    "PlusIcon",
                    13.,
                    Tone::Ghost,
                )
                .rounded_full()
                .px(px(6.))
                .tooltip(|window, cx| widgets::tooltip(label("hardware.scene.zoomIn"), window, cx))
                .when(is_test, |button| {
                    button.child(crate::frontend::layout::anchor_probe(
                        "hardware-scene-zoom-in",
                        anchors.clone(),
                    ))
                })
                .on_click(cx.listener(|this, _, _, cx| {
                    this.hardware.camera.zoom(1.);
                    cx.stop_propagation();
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
                .rounded_full()
                .px(px(6.))
                .tooltip(|window, cx| widgets::tooltip(label("hardware.scene.zoomOut"), window, cx))
                .when(is_test, |button| {
                    button.child(crate::frontend::layout::anchor_probe(
                        "hardware-scene-zoom-out",
                        anchors.clone(),
                    ))
                })
                .on_click(cx.listener(|this, _, _, cx| {
                    this.hardware.camera.zoom(-1.);
                    cx.stop_propagation();
                    cx.notify();
                })),
            )
            .child(
                self.btn_small_icon_named(
                    "hardware-scene-fit",
                    label("hardware.scene.fit"),
                    "FitViewIcon",
                    13.,
                    Tone::Ghost,
                )
                .rounded_full()
                .px(px(6.))
                .tooltip(|window, cx| widgets::tooltip(label("hardware.scene.fit"), window, cx))
                .when(is_test, |button| {
                    button.child(crate::frontend::layout::anchor_probe(
                        "hardware-scene-fit",
                        anchors.clone(),
                    ))
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.fit_hardware_camera(&fit_model);
                    cx.stop_propagation();
                    cx.notify();
                })),
            )
            .child(
                self.btn_small_icon_named(
                    "hardware-scene-reset",
                    label("hardware.scene.reset"),
                    "ResetViewIcon",
                    13.,
                    Tone::Ghost,
                )
                .rounded_full()
                .px(px(6.))
                .tooltip(|window, cx| widgets::tooltip(label("hardware.scene.reset"), window, cx))
                .when(is_test, |button| {
                    button.child(crate::frontend::layout::anchor_probe(
                        "hardware-scene-reset",
                        anchors.clone(),
                    ))
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    let portable = this.hardware.mesh_model.is_none()
                        && this.hardware.custom_model.is_none()
                        && this.hardware.form != DeviceForm::Board;
                    if portable {
                        this.fit_hardware_camera(&reset_model);
                    } else {
                        this.hardware.camera = Camera::reset();
                    }
                    cx.stop_propagation();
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
                .rounded_full()
                .px(px(6.))
                .tooltip(|window, cx| {
                    widgets::tooltip(label("hardware.scene.autoRotate"), window, cx)
                })
                .when(is_test, |button| {
                    button.child(crate::frontend::layout::anchor_probe(
                        "hardware-scene-auto-rotate",
                        anchors.clone(),
                    ))
                })
                .on_click(cx.listener(|this, _, _, cx| {
                    this.hardware.auto_rotate = !this.hardware.auto_rotate;
                    this.hardware.last_rotate = None;
                    cx.stop_propagation();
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
                .rounded_full()
                .px(px(6.))
                .tooltip(|window, cx| widgets::tooltip(label("hardware.scene.labels"), window, cx))
                .when(is_test, |button| {
                    button.child(crate::frontend::layout::anchor_probe(
                        "hardware-scene-labels",
                        anchors.clone(),
                    ))
                })
                .on_click(cx.listener(|this, _, _, cx| {
                    this.hardware.labels = !this.hardware.labels;
                    cx.stop_propagation();
                    cx.notify();
                })),
            )
            .child(
                self.btn_small_icon_named(
                    "hardware-scene-zones",
                    label("hardware.scene.zones"),
                    "ShieldIcon",
                    13.,
                    if self.hardware.zones_visible {
                        Tone::Accent
                    } else {
                        Tone::Ghost
                    },
                )
                .rounded_full()
                .px(px(6.))
                .tooltip(|window, cx| widgets::tooltip(label("hardware.scene.zones"), window, cx))
                .when(is_test, |button| {
                    button.child(crate::frontend::layout::anchor_probe(
                        "hardware-scene-zones",
                        anchors.clone(),
                    ))
                })
                .on_click(cx.listener(|this, _, _, cx| {
                    this.hardware.zones_visible = !this.hardware.zones_visible;
                    if !this.hardware.zones_visible {
                        this.hardware.selected_zone = None;
                        this.hardware.hover_zone = None;
                    }
                    cx.stop_propagation();
                    cx.notify();
                })),
            )
            .child({
                self.btn_small_icon_named(
                    "hardware-scene-form",
                    label("hardware.scene.form"),
                    self.hardware.form.icon_name(),
                    13.,
                    Tone::Ghost,
                )
                .rounded_full()
                .px(px(6.))
                .tooltip(|window, cx| widgets::tooltip(label("hardware.scene.form"), window, cx))
                .when(is_test, |button| {
                    button.child(crate::frontend::layout::anchor_probe(
                        "hardware-scene-form",
                        anchors.clone(),
                    ))
                })
                .on_click(cx.listener(|this, _, _, cx| {
                    this.hardware.sync_form(this.snapshot.as_deref());
                    this.hardware.form = this.hardware.form.next();
                    this.hardware.form_manual = true;
                    this.hardware.selected = None;
                    this.hardware.hover = None;
                    this.hardware.selected_zone = None;
                    this.hardware.hover_zone = None;
                    this.hardware.selected_region = None;
                    this.hardware.hover_region = None;
                    cx.notify();
                }))
            })
            .child(
                self.btn_small_icon_named(
                    "hardware-model-import",
                    label("hardware.model.import"),
                    "FolderOpenIcon",
                    13.,
                    Tone::Ghost,
                )
                .rounded_full()
                .px(px(6.))
                .tooltip(|window, cx| widgets::tooltip(label("hardware.model.import"), window, cx))
                .when(is_test, |button| {
                    button.child(crate::frontend::layout::anchor_probe(
                        "hardware-model-import",
                        anchors.clone(),
                    ))
                })
                .on_click(cx.listener(|this, _, window, cx| {
                    this.import_board_model(window, cx);
                })),
            )
            .when(
                self.hardware.custom_model.is_some() || self.hardware.mesh_model.is_some(),
                |toolbar| {
                    toolbar.child(
                        self.btn_small_icon_named(
                            "hardware-model-restore",
                            label("hardware.model.restore"),
                            "ResetIcon",
                            13.,
                            Tone::Plain,
                        )
                        .rounded_full()
                        .px(px(6.))
                        .tooltip(|window, cx| {
                            widgets::tooltip(label("hardware.model.restore"), window, cx)
                        })
                        .when(is_test, |button| {
                            button.child(crate::frontend::layout::anchor_probe(
                                "hardware-model-restore",
                                anchors.clone(),
                            ))
                        })
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.restore_board_model(cx);
                        })),
                    )
                },
            )
            .child(
                self.btn_small_icon_named(
                    "hardware-selfcheck-start",
                    label("hardware.selfcheck.start"),
                    "ShieldCheckIcon",
                    13.,
                    Tone::Accent,
                )
                .rounded_full()
                .px(px(6.))
                .tooltip(|window, cx| {
                    widgets::tooltip(label("hardware.selfcheck.start"), window, cx)
                })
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

        // --- Label category filter row ---------------------------------------
        // Shown only when labels are enabled so category changes remain
        // visible in the scene.
        use crate::frontend::widgets::Tone;
        use argus_view_logic::hardware_scene::PartCategory;
        let labels_on = self.hardware.labels;
        let cur = self.hardware.labels_filter;
        let labels_all = self.hardware.labels_all;

        let make_cat = |cat: PartCategory| -> gpui_kit::base::Button {
            let tone = if cur == Some(cat) {
                Tone::Accent
            } else {
                Tone::Ghost
            };
            let key = cat.locale_key();
            self.btn_small(key, label(key), None, tone)
                .rounded_full()
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.hardware.labels_filter = if this.hardware.labels_filter == Some(cat) {
                        this.hardware.labels_all = false;
                        None
                    } else {
                        this.hardware.labels_all = false;
                        Some(cat)
                    };
                    cx.stop_propagation();
                    cx.notify();
                }))
        };

        let cat_row = if labels_on {
            let tone_all = if labels_all {
                Tone::Accent
            } else {
                Tone::Ghost
            };
            div()
                .absolute()
                .top(px(42.))
                .right(px(10.))
                .flex()
                .flex_row()
                .gap(px(2.))
                .items_center()
                .child(
                    self.btn_small(
                        "hardware.scene.labelFilterAll",
                        label("hardware.scene.labelFilterAll"),
                        None,
                        tone_all,
                    )
                    .rounded_full()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.hardware.labels_filter = None;
                        this.hardware.labels_all = true;
                        cx.stop_propagation();
                        cx.notify();
                    })),
                )
                .child(make_cat(PartCategory::Cpu))
                .child(make_cat(PartCategory::Memory))
                .child(make_cat(PartCategory::Storage))
                .child(make_cat(PartCategory::Expansion))
                .child(make_cat(PartCategory::Network))
                .child(make_cat(PartCategory::RearIo))
                .child(make_cat(PartCategory::FrontIo))
                .child(make_cat(PartCategory::Onboard))
        } else {
            div()
        };

        // The selected circuit zone's detail card, with its status and a
        // one-click self-check for that block.
        let zone_card = self
            .hardware
            .selected_zone
            .and_then(|id| model.zones.iter().find(|zone| zone.id == id).copied())
            .map(|zone| {
                let visual = zone
                    .id
                    .part()
                    .and_then(|part| model.visuals.get(&part).copied())
                    .unwrap_or_else(PartVisual::unknown);
                let tint = scene::status_tint(visual.status, &p);
                let reading = zone
                    .id
                    .part()
                    .and_then(|part| scene::part_readings(part, self.snapshot.as_deref()))
                    .unwrap_or_default();
                let target = AppearanceTarget::Part(zone.id.part().unwrap_or(PartId::Board).key());
                let look = self.look_for(&target);
                div()
                    .absolute()
                    .top(px(40.))
                    .left(px(0.))
                    .right(px(0.))
                    .flex()
                    .justify_center()
                    .child(
                        div()
                            .id("hardware-zone-detail")
                            .w(px(256.))
                            .p(px(10.))
                            .rounded(px(8.))
                            .bg(p.tip.opacity(0.96))
                            .border_1()
                            .border_color(p.stroke)
                            .flex()
                            .flex_col()
                            .gap(px(6.))
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(6.))
                                    .child(icon(zone.id.icon_name(), tint).size(px(13.)))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .truncate()
                                            .text_size(theme::font(12.))
                                            .font_weight(theme::LABEL_WEIGHT)
                                            .text_color(p.ink)
                                            .child(label(zone.id.label_key())),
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
                                            "hardware-zone-close",
                                            label("hardware.detail.close"),
                                            "CloseIcon",
                                            12.,
                                            Tone::Ghost,
                                        )
                                        .when(is_test, |button| {
                                            button.child(crate::frontend::layout::anchor_probe(
                                                "hardware-zone-close",
                                                anchors.clone(),
                                            ))
                                        })
                                        .on_click(
                                            cx.listener(|this, _, _, cx| {
                                                this.hardware.selected_zone = None;
                                                cx.stop_propagation();
                                                cx.notify();
                                            }),
                                        ),
                                    ),
                            )
                            .when(!reading.is_empty(), |card| {
                                card.child(
                                    div()
                                        .text_size(theme::font(11.))
                                        .text_color(p.ink)
                                        .font_features(theme::tabular())
                                        .child(reading),
                                )
                            })
                            .child(self.appearance_editor(target, look, cx))
                            .child(
                                self.btn_small(
                                    "hardware-zone-selfcheck",
                                    label("hardware.zone.selfcheck"),
                                    Some("ShieldCheckIcon"),
                                    Tone::Accent,
                                )
                                .when(is_test, |button| {
                                    button.child(crate::frontend::layout::anchor_probe(
                                        "hardware-zone-selfcheck",
                                        anchors.clone(),
                                    ))
                                })
                                .on_click(cx.listener(
                                    move |this, _, window, cx| {
                                        this.hardware_selfcheck_zone(zone, window, cx);
                                    },
                                )),
                            ),
                    )
                    .into_any_element()
            });

        // The selected imported-mesh region's detail card with its appearance
        // editor.
        let mesh_region_card = self.hardware.mesh_model.clone().and_then(|mesh| {
            let index = self.hardware.selected_region?;
            let region = mesh.regions.get(index)?;
            let target = AppearanceTarget::Region(region.name.clone());
            let look = self.look_for(&target);
            let title = if region.name.is_empty() {
                label("hardware.mesh.region")
            } else {
                region.name.clone()
            };
            Some(
                div()
                    .absolute()
                    .top(px(40.))
                    .left(px(0.))
                    .right(px(0.))
                    .flex()
                    .justify_center()
                    .child(
                        div()
                            .id("hardware-mesh-region-detail")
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
                                            .child(title),
                                    )
                                    .child(
                                        div()
                                            .flex_shrink_0()
                                            .text_size(theme::font(10.))
                                            .text_color(p.faint)
                                            .child(label("hardware.mesh.region")),
                                    )
                                    .child(
                                        self.btn_small_icon_named(
                                            "hardware-mesh-region-close",
                                            label("hardware.detail.close"),
                                            "CloseIcon",
                                            12.,
                                            Tone::Ghost,
                                        )
                                        .when(is_test, |button| {
                                            button.child(crate::frontend::layout::anchor_probe(
                                                "hardware-mesh-region-close",
                                                anchors.clone(),
                                            ))
                                        })
                                        .on_click(
                                            cx.listener(|this, _, _, cx| {
                                                this.hardware.selected_region = None;
                                                cx.stop_propagation();
                                                cx.notify();
                                            }),
                                        ),
                                    ),
                            )
                            .when_some(region.part, |card, part| {
                                card.child(
                                    div()
                                        .text_size(theme::font(10.5))
                                        .text_color(p.muted)
                                        .child(label(part.label_key())),
                                )
                            })
                            .child(self.appearance_editor(target, look, cx)),
                    )
                    .into_any_element(),
            )
        });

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
                let target = AppearanceTarget::Part(part.key());
                let look = self.look_for(&target);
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
                                                cx.stop_propagation();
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
                            .child(self.appearance_editor(target, look, cx))
                            .child(
                                // Kept compact and left-aligned in a row: as a
                                // bare column child the button stretched to the
                                // card's width and read like a search field.
                                div().flex().flex_row().items_center().child(
                                    self.btn_small_glyph(
                                        "hardware-detail-locate",
                                        label("hardware.detail.locate"),
                                        "ExternalLinkIcon",
                                        12.,
                                        Tone::Plain,
                                    )
                                    .text_size(theme::font(11.))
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
                            ),
                    )
                    .into_any_element()
            })
            .or(zone_card)
            .or(mesh_region_card);

        let scene_height = self.hardware.scene_height;
        let model_name = self.hardware.display_model();
        let scene_surface = div()
            .id("hardware-scene-surface")
            .relative()
            .w_full()
            .h(px(scene_height))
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
                        this.hardware.selected_zone = None;
                        this.hardware.hover_zone = None;
                        this.hardware.selected_region = None;
                        this.hardware.hover_region = None;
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
                        pan: false,
                    });
                    cx.notify();
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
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
                        pan: true,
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
                    let mut delta: Option<(f32, f32)> = None;
                    let pan = this.hardware.drag.as_ref().map(|d| d.pan).unwrap_or(false);
                    if let Some(drag) = this.hardware.drag.as_mut() {
                        let dx = x - drag.last_x;
                        let dy = y - drag.last_y;
                        if !drag.moved
                            && ((x - drag.start_x).powi(2) + (y - drag.start_y).powi(2)).sqrt()
                                > CLICK_SLOP
                        {
                            drag.moved = true;
                            delta = Some((x - drag.start_x, y - drag.start_y));
                        } else if drag.moved {
                            delta = Some((dx, dy));
                        }
                        drag.last_x = x;
                        drag.last_y = y;
                    }
                    if let Some((dx, dy)) = delta {
                        if pan {
                            this.hardware.camera.drag_pan(dx, dy);
                        } else {
                            this.hardware.camera.drag(dx, dy);
                        }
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
                let mesh = this.hardware.mesh_model.clone();
                if let Some(mesh) = mesh {
                    let hover_region =
                        pick_mesh_region(&mesh, &this.hardware.camera, width, height, screen);
                    if hover_region != this.hardware.hover_region
                        || this.hardware.hover.is_some()
                        || this.hardware.hover_zone.is_some()
                    {
                        this.hardware.hover_region = hover_region;
                        this.hardware.hover = None;
                        this.hardware.hover_zone = None;
                        cx.notify();
                    }
                    return;
                }
                let model = scene::scene_model(
                    this.snapshot.as_deref(),
                    &this.hardware.status_overrides,
                    this.hardware.custom_model.as_ref(),
                    this.hardware.effective_form(this.snapshot.as_deref()),
                );
                let hover = pick_at(&model.parts, &this.hardware.camera, width, height, screen)
                    .filter(|part| *part != PartId::Board);
                let hover_zone = if this.hardware.zones_visible {
                    zone_at(&model.zones, &this.hardware.camera, width, height, screen)
                } else {
                    None
                };
                if hover != this.hardware.hover || hover_zone != this.hardware.hover_zone {
                    this.hardware.hover = hover;
                    this.hardware.hover_zone = hover_zone;
                    cx.notify();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    let Some(drag) = this.hardware.drag.take() else {
                        return;
                    };
                    if drag.moved {
                        cx.notify();
                        return;
                    }
                    let bounds = *this.hardware.scene_bounds.borrow();
                    if let Some(bounds) = bounds {
                        let width = f32::from(bounds.size.width);
                        let height = f32::from(bounds.size.height);
                        let screen = ScreenPoint {
                            x: drag.last_x - f32::from(bounds.origin.x),
                            y: drag.last_y - f32::from(bounds.origin.y),
                        };
                        let mesh = this.hardware.mesh_model.clone();
                        if let Some(mesh) = mesh {
                            let region = pick_mesh_region(
                                &mesh,
                                &this.hardware.camera,
                                width,
                                height,
                                screen,
                            );
                            this.hardware.selected_region = region;
                            this.hardware.hover_region = region;
                            this.hardware.selected = None;
                            this.hardware.selected_zone = None;
                            cx.notify();
                            return;
                        }
                        let model = scene::scene_model(
                            this.snapshot.as_deref(),
                            &this.hardware.status_overrides,
                            this.hardware.custom_model.as_ref(),
                            this.hardware.effective_form(this.snapshot.as_deref()),
                        );
                        let zone = if this.hardware.zones_visible {
                            zone_at(&model.zones, &this.hardware.camera, width, height, screen)
                                .and_then(|id| {
                                    model.zones.iter().find(|zone| zone.id == id).copied()
                                })
                        } else {
                            None
                        };
                        if let Some(zone) = zone {
                            this.hardware_selfcheck_zone(zone, window, cx);
                        } else {
                            let hit =
                                pick_at(&model.parts, &this.hardware.camera, width, height, screen);
                            if hit == Some(PartId::SelfCheck) {
                                this.hardware.selfcheck.open = true;
                            }
                            this.hardware.selected = hit;
                            this.hardware.selected_zone = None;
                            this.hardware.selected_region = None;
                        }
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
            .children(thermal_tag_nodes)
            .children(zone_badges)
            .child(toolbar)
            .child(cat_row)
            .when_some(detail_card, |surface, card| surface.child(card))
            .when(!model_name.is_empty(), |surface| {
                surface.child(
                    div()
                        .id("hardware-scene-model")
                        .absolute()
                        .bottom(px(10.))
                        .left(px(12.))
                        .right(px(12.))
                        .flex()
                        .justify_center()
                        .child(
                            div()
                                .max_w_full()
                                .px(px(10.))
                                .py(px(3.))
                                .rounded(px(10.))
                                .bg(p.tip.opacity(0.82))
                                .border_1()
                                .border_color(p.stroke.opacity(0.6))
                                .text_size(theme::font(11.))
                                .text_color(p.ink)
                                .text_center()
                                .child(SharedString::from(model_name)),
                        ),
                )
            })
            .child(bounds_probe);

        let selfcheck_body = self.hardware_selfcheck_body(window, cx);
        let devices_body = self.hardware_devices_body(window, cx);

        // The privileged service's state, introduction and install shortcut
        // sit at the top while it is not connected.
        let service_banner = {
            use argus_service::{ManageServiceAction, ServiceState};
            self.held
                .privilege
                .get()
                .filter(|status| !widgets::service_connected(status))
                .map(|status| {
                    let status_text = widgets::service_state(Some(status));
                    let (service_action, action_key) = match status.state {
                        ServiceState::NotInstalled => (
                            Some(ManageServiceAction::Install),
                            "hardware.deviceActions.installService",
                        ),
                        ServiceState::Running if status.incompatible => (
                            Some(ManageServiceAction::Update),
                            "hardware.deviceActions.updateService",
                        ),
                        ServiceState::Stopped => (
                            Some(ManageServiceAction::Start),
                            "hardware.deviceActions.startService",
                        ),
                        ServiceState::Broken => (
                            Some(ManageServiceAction::Repair),
                            "hardware.deviceActions.repairService",
                        ),
                        _ => (None, "hardware.deviceActions.openPrivilegeSettings"),
                    };
                    let mut buttons = div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap(px(6.));
                    if let Some(action) = service_action {
                        buttons = buttons.child(
                            self.btn_small(
                                "hardware-service-install",
                                label(action_key),
                                Some("ShieldCheckIcon"),
                                Tone::Accent,
                            )
                            .when(is_test, |button| {
                                button.child(crate::frontend::layout::anchor_probe(
                                    "hardware-service-install",
                                    anchors.clone(),
                                ))
                            })
                            .on_click(cx.listener(
                                move |this, _, window, cx| {
                                    this.manage_service(action, window, cx);
                                },
                            )),
                        );
                    }
                    buttons = buttons.child(
                        self.btn_small(
                            "hardware-service-settings",
                            label("hardware.deviceActions.openPrivilegeSettings"),
                            None,
                            Tone::Plain,
                        )
                        .when(is_test, |button| {
                            button.child(crate::frontend::layout::anchor_probe(
                                "hardware-service-settings",
                                anchors.clone(),
                            ))
                        })
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.locate_setting("privilege", "privilegedService", window, cx);
                        })),
                    );
                    div()
                        .id("hardware-service-banner")
                        .w_full()
                        .p(px(10.))
                        .border_1()
                        .border_color(p.stroke)
                        .rounded(px(8.))
                        .bg(p.layer)
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(10.))
                        .child(icon("ShieldAlertIcon", p.io).size(px(16.)).flex_shrink_0())
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(px(2.))
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(6.))
                                        .child(
                                            div()
                                                .text_size(theme::font(12.))
                                                .font_weight(theme::LABEL_WEIGHT)
                                                .text_color(p.ink)
                                                .child(label("hardware.check.service")),
                                        )
                                        .child(
                                            div()
                                                .text_size(theme::font(10.5))
                                                .text_color(p.io)
                                                .child(status_text),
                                        ),
                                )
                                .child(
                                    div()
                                        .text_size(theme::font(10.5))
                                        .text_color(p.muted)
                                        .child(format!(
                                            "{} {}",
                                            label("settings.privilege.desc"),
                                            label("settings.privilege.statusDesc")
                                        )),
                                ),
                        )
                        .child(buttons)
                        .when(is_test, |banner| {
                            banner.child(crate::frontend::layout::anchor_probe(
                                "hardware-service-banner",
                                anchors.clone(),
                            ))
                        })
                })
        };

        let scene_section = section(
            "hardware-scene",
            label("hardware.scene.title"),
            label("hardware.scene.hint"),
            true,
            scene_surface.into_any_element(),
        );
        // The hardware self-check lives in the detail column on the right of
        // the board model, at the same height as the scene card, scrolling
        // inside when its report is long.
        let sidebar_width = self.hardware.sidebar_width;
        let selfcheck_section = div()
            .id("hardware-selfcheck")
            .absolute()
            .top(px(0.))
            .right(px(0.))
            .bottom(px(0.))
            .w(px(sidebar_width))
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
                            .child(label("hardware.selfcheck.title")),
                    )
                    .child(
                        div()
                            .text_size(theme::font(11.))
                            .text_color(p.faint)
                            .child(label("hardware.selfcheck.hint")),
                    ),
            )
            .child(
                div()
                    .id("hardware-selfcheck-body")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.hardware.selfcheck_scroll)
                    .flex()
                    .flex_col()
                    .child(selfcheck_body),
            );
        let hw_splitter = {
            let p = self.nav.palette;
            let is_test = self.options.test;
            let anchors = self.nav.anchors.clone();
            let focus = window
                .use_keyed_state("hw-splitter-focus", cx, |_, cx| {
                    cx.focus_handle().tab_stop(true)
                })
                .read(cx)
                .clone();
            let dragging = self
                .nav
                .drag
                .as_ref()
                .is_some_and(|(kind, _, _)| kind == "hw-sidebar");
            let shown = dragging || focus.is_focused(window);
            // HW vertical splitter grip: 2 × 32 stroke_strong, slightly
            // dimmer than the default to stay distinct from the accent line.
            let v_style = splitter::Style {
                grip_thickness: 2.,
                grip_length: 32.,
                grip_color: Some(p.stroke_strong),
                grip_default_opacity: 0.85,
                ..Default::default()
            };
            let line = splitter::line(
                &p,
                true,
                shown,
                "hw-splitter".into(),
                splitter::Style::default(),
            );
            let grip = splitter::grip(&p, true, shown, "hw-splitter".into(), v_style);
            div()
                .id("hw-splitter")
                .group("hw-splitter")
                .absolute()
                .top_0()
                .bottom_0()
                // Centered on the gap between the scene and self-check cards,
                // overlapping each edge so the border itself is grabbable.
                .right(px(
                    sidebar_width - (HW_SPLITTER_WIDTH - HW_SPLITTER_GAP) / 2.
                ))
                .w(px(HW_SPLITTER_WIDTH))
                .cursor_col_resize()
                .track_focus(&focus)
                .role(Role::Splitter)
                .aria_label(label("hardware.scene.resize"))
                .when(is_test, |splitter| {
                    splitter.child(crate::frontend::layout::anchor_probe(
                        "hardware-scene-splitter",
                        anchors.clone(),
                    ))
                })
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, event: &MouseDownEvent, _window, cx| {
                        if event.click_count >= 2 {
                            this.hardware.sidebar_width = HW_SIDEBAR_DEFAULT;
                            this.prefs.set("hwSideWidth", HW_SIDEBAR_DEFAULT);
                            this.nav.drag = None;
                        } else {
                            this.nav.drag = Some((
                                "hw-sidebar".into(),
                                event.position,
                                this.hardware.sidebar_width,
                            ));
                        }
                        cx.stop_propagation();
                        cx.notify();
                    }),
                )
                .on_key_down(cx.listener(|this, event: &KeyDownEvent, _window, cx| {
                    // Pane is right of the handle: moving handle left widens it.
                    let width = match mirror::logical_key(event.keystroke.key.as_str()) {
                        "left" => this.hardware.sidebar_width + KEY_STEP,
                        "right" => this.hardware.sidebar_width - KEY_STEP,
                        "home" => HW_SIDEBAR_MIN,
                        "end" => HW_SIDEBAR_MAX,
                        _ => return,
                    };
                    this.hardware.sidebar_width = width.clamp(HW_SIDEBAR_MIN, HW_SIDEBAR_MAX);
                    this.prefs.set("hwSideWidth", this.hardware.sidebar_width);
                    cx.stop_propagation();
                    cx.notify();
                }))
                .child(line)
                .child(grip)
                .into_any_element()
        };
        // The handle along the bottom edge of the scene row: dragged up or
        // down, it resizes the 3D viewport and the self-check card beside it.
        let hw_h_splitter = {
            let p = self.nav.palette;
            let is_test = self.options.test;
            let anchors = self.nav.anchors.clone();
            let focus = window
                .use_keyed_state("hw-scene-height-focus", cx, |_, cx| {
                    cx.focus_handle().tab_stop(true)
                })
                .read(cx)
                .clone();
            let dragging = self
                .nav
                .drag
                .as_ref()
                .is_some_and(|(kind, _, _)| kind == "hw-scene-height");
            let shown = dragging || focus.is_focused(window);
            // HW horizontal splitter grip: 40 × 3 pill in stroke_strong so
            // it reads well on the tall gap between cards.
            let h_style = splitter::Style {
                grip_thickness: 3.,
                grip_length: 40.,
                grip_color: Some(p.stroke_strong),
                ..Default::default()
            };
            let line = splitter::line(
                &p,
                false,
                shown,
                "hw-h-splitter".into(),
                splitter::Style::default(),
            );
            let grip = splitter::grip(&p, false, shown, "hw-h-splitter".into(), h_style);
            div()
                .id("hw-h-splitter")
                .group("hw-h-splitter")
                .absolute()
                .left_0()
                .right_0()
                // Centered in the gap between the scene cards and the device
                // manager, clear of both cards' outer borders.
                .bottom(px(-(HW_CONTENT_GAP / 2. + HW_H_SPLITTER_HEIGHT / 2.)))
                .h(px(HW_H_SPLITTER_HEIGHT))
                .cursor_row_resize()
                .track_focus(&focus)
                .role(Role::Splitter)
                .aria_label(label("hardware.scene.resizeHeight"))
                .when(is_test, |splitter| {
                    splitter.child(crate::frontend::layout::anchor_probe(
                        "hardware-scene-height-splitter",
                        anchors.clone(),
                    ))
                })
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, event: &MouseDownEvent, _window, cx| {
                        if event.click_count >= 2 {
                            this.hardware.scene_height = HW_SCENE_DEFAULT;
                            this.prefs.set("hwSceneHeight", HW_SCENE_DEFAULT);
                            this.nav.drag = None;
                        } else {
                            this.nav.drag = Some((
                                "hw-scene-height".into(),
                                event.position,
                                this.hardware.scene_height,
                            ));
                        }
                        cx.stop_propagation();
                        cx.notify();
                    }),
                )
                .on_key_down(cx.listener(|this, event: &KeyDownEvent, _window, cx| {
                    // The scene is above the handle: moving the handle down
                    // makes it taller.
                    let height = match mirror::logical_key(event.keystroke.key.as_str()) {
                        "up" => this.hardware.scene_height - KEY_STEP,
                        "down" => this.hardware.scene_height + KEY_STEP,
                        "home" => HW_SCENE_MIN,
                        "end" => HW_SCENE_MAX,
                        _ => return,
                    };
                    this.hardware.scene_height = height.clamp(HW_SCENE_MIN, HW_SCENE_MAX);
                    this.prefs.set("hwSceneHeight", this.hardware.scene_height);
                    cx.stop_propagation();
                    cx.notify();
                }))
                .child(line)
                .child(grip)
                .into_any_element()
        };
        let scene_row = div()
            .relative()
            .w_full()
            .child(
                div()
                    .w_full()
                    .pr(px(sidebar_width + HW_SPLITTER_GAP))
                    .child(scene_section),
            )
            .child(selfcheck_section)
            // Above both cards so the handles' overlap of their borders is
            // hit first; the vertical handle wins their corner junction.
            .child(hw_h_splitter)
            .child(hw_splitter);

        let screen_overlay = self.hardware_screen_overlay(cx);
        div()
            .relative()
            .size_full()
            .min_h_0()
            .px(px(12.))
            .child(
                div()
                    .id("hardware-content")
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.hardware.content_scroll)
                    .flex()
                    .flex_col()
                    .gap(px(HW_CONTENT_GAP))
                    .pt(px(4.))
                    .pb(px(32.))
                    .when_some(service_banner, |panel, banner| panel.child(banner))
                    .child(scene_row)
                    .child(section(
                        "hardware-devices",
                        label("hardware.devices.title"),
                        label("hardware.devices.hint"),
                        false,
                        devices_body,
                    )),
            )
            .when_some(screen_overlay, |page, overlay| page.child(overlay))
            .into_any_element()
    }
}
