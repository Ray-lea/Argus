//! The device manager embedded under the hardware center: the device tree
//! (by class or by connection), filtering and hidden-device toggles, and the
//! details pane with its tabs. Writes (enable, disable, remove, rescan) go
//! through the privileged service and ask for confirmation first.
use super::*;
use crate::frontend::held::Heard;
use argus_core::devices::{DeviceNode, DeviceState, DeviceTree, class_presentation, device_glyph};
use argus_core::tr;
use gpui_kit::gpui::ScrollHandle;
use std::collections::{BTreeMap, HashMap, HashSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum DeviceView {
    ByClass,
    ByConnection,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum DeviceTab {
    General,
    Driver,
    Details,
    Resources,
    Events,
    Power,
}

impl DeviceTab {
    pub(super) const ALL: [DeviceTab; 6] = [
        DeviceTab::General,
        DeviceTab::Driver,
        DeviceTab::Details,
        DeviceTab::Resources,
        DeviceTab::Events,
        DeviceTab::Power,
    ];

    pub(super) fn key(self) -> &'static str {
        match self {
            DeviceTab::General => "general",
            DeviceTab::Driver => "driver",
            DeviceTab::Details => "details",
            DeviceTab::Resources => "resources",
            DeviceTab::Events => "events",
            DeviceTab::Power => "power",
        }
    }

    fn title_key(self) -> &'static str {
        match self {
            DeviceTab::General => "hardware.deviceTab.general",
            DeviceTab::Driver => "hardware.deviceTab.driver",
            DeviceTab::Details => "hardware.deviceTab.details",
            DeviceTab::Resources => "hardware.deviceTab.resources",
            DeviceTab::Events => "hardware.deviceTab.events",
            DeviceTab::Power => "hardware.deviceTab.power",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum DeviceActionKind {
    Enable,
    Disable,
    Remove,
    Rescan,
    InstallDriver,
    RollbackDriver,
    WakeEnable,
    WakeDisable,
}

impl DeviceActionKind {
    pub(super) fn key(self) -> &'static str {
        match self {
            Self::Enable => "enable",
            Self::Disable => "disable",
            Self::Remove => "remove",
            Self::Rescan => "rescan",
            Self::InstallDriver => "installDriver",
            Self::RollbackDriver => "rollbackDriver",
            Self::WakeEnable => "wakeEnable",
            Self::WakeDisable => "wakeDisable",
        }
    }
}

/// A device write waiting for the user's confirmation or running now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct PendingDeviceAction {
    pub kind: DeviceActionKind,
    pub instance_id: String,
    pub name: String,
    pub critical: bool,
    pub delete_driver: bool,
    /// The INF file an install action was given; empty otherwise.
    pub inf_path: String,
}

/// The action that resolves a rights or service-version failure.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum DeviceGuide {
    /// Pick the action that fits the service's current state.
    Resolve,
    /// Offer updating an incompatible service.
    Update,
}

/// The result of the last device write, shown under the details pane.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct DeviceActionFeedback {
    pub kind: DeviceActionKind,
    pub ok: bool,
    pub reboot_required: bool,
    pub code: Option<u32>,
    /// Why the command failed before it produced a device outcome, if it did.
    pub failure: Option<String>,
    /// The way to resolve a rights or service-version failure, if any.
    pub guide: Option<DeviceGuide>,
}

/// The device manager's view state.
pub(super) struct DeviceManagerState {
    pub include_hidden: bool,
    pub view: DeviceView,
    pub selected: Option<String>,
    pub tab: DeviceTab,
    pub query: String,
    pub collapsed_classes: HashSet<String>,
    pub expanded_nodes: HashSet<String>,
    pub pending_action: Option<PendingDeviceAction>,
    pub in_flight: Option<PendingDeviceAction>,
    pub action_feedback: Option<DeviceActionFeedback>,
    /// Whether the driver manager panel is open.
    pub drivers_open: bool,
    /// Whether an online driver search was asked for in this visit.
    pub updates_requested: bool,
    /// The device tree's scroll handle, so locating a device can reveal its row.
    pub tree_scroll: ScrollHandle,
    /// Width of the device details pane on the right, in px.
    pub detail_width: f32,
    /// Whether a locate-problem request is waiting for the device tree.
    pub pending_locate_problem: bool,
}

impl Default for DeviceManagerState {
    fn default() -> DeviceManagerState {
        DeviceManagerState {
            include_hidden: false,
            view: DeviceView::ByClass,
            selected: None,
            tab: DeviceTab::General,
            query: String::new(),
            collapsed_classes: HashSet::new(),
            expanded_nodes: HashSet::new(),
            pending_action: None,
            in_flight: None,
            action_feedback: None,
            drivers_open: false,
            updates_requested: false,
            tree_scroll: ScrollHandle::new(),
            detail_width: DEVICE_DETAIL_DEFAULT,
            pending_locate_problem: false,
        }
    }
}

/// The row index of `target` in the device tree's direct children for the
/// current view and expansion state, mirroring `device_tree_rows`.
fn device_row_index(
    view: DeviceView,
    devices: &[DeviceNode],
    include_hidden: bool,
    collapsed_classes: &HashSet<String>,
    expanded_nodes: &HashSet<String>,
    target: &str,
) -> Option<usize> {
    let filtered: Vec<&DeviceNode> = devices
        .iter()
        .filter(|node| include_hidden || node.present)
        .collect();
    match view {
        DeviceView::ByClass => {
            let mut groups: BTreeMap<String, Vec<&DeviceNode>> = BTreeMap::new();
            for node in filtered {
                groups.entry(node.class_key.clone()).or_default().push(node);
            }
            let mut groups: Vec<(String, Vec<&DeviceNode>)> = groups.into_iter().collect();
            groups.sort_by(|left, right| {
                class_name(&left.0)
                    .to_lowercase()
                    .cmp(&class_name(&right.0).to_lowercase())
            });
            let mut index = 0usize;
            for (class_key, nodes) in groups {
                index += 1;
                if collapsed_classes.contains(&class_key) {
                    continue;
                }
                for node in nodes {
                    if node.id == target {
                        return Some(index);
                    }
                    index += 1;
                }
            }
            None
        }
        DeviceView::ByConnection => {
            fn visit(
                node: &DeviceNode,
                children: &HashMap<String, Vec<&DeviceNode>>,
                expanded: &HashSet<String>,
                target: &str,
                index: &mut usize,
            ) -> bool {
                if node.id == target {
                    return true;
                }
                *index += 1;
                if expanded.contains(&node.id)
                    && let Some(list) = children.get(&node.id)
                {
                    for child in list {
                        if visit(child, children, expanded, target, index) {
                            return true;
                        }
                    }
                }
                false
            }
            let ids: HashSet<&str> = filtered.iter().map(|node| node.id.as_str()).collect();
            let mut children: HashMap<String, Vec<&DeviceNode>> = HashMap::new();
            let mut roots: Vec<&DeviceNode> = Vec::new();
            for node in filtered {
                match node.parent.as_deref().filter(|parent| ids.contains(parent)) {
                    Some(parent) => children.entry(parent.to_owned()).or_default().push(node),
                    None => roots.push(node),
                }
            }
            let mut index = 0usize;
            for root in roots {
                if visit(root, &children, expanded_nodes, target, &mut index) {
                    return Some(index);
                }
            }
            None
        }
    }
}

/// Device classes whose disable or removal can cut input, storage, display
/// or networking; the confirmation says so.
fn is_critical_class(class_key: &str) -> bool {
    matches!(
        class_key,
        "Mouse"
            | "Keyboard"
            | "HIDClass"
            | "Net"
            | "DiskDrive"
            | "SCSIAdapter"
            | "System"
            | "Display"
    )
}

fn action_feedback_text(feedback: &DeviceActionFeedback) -> String {
    if let Some(failure) = &feedback.failure {
        return failure.clone();
    }
    if !feedback.ok {
        let code = feedback.code.unwrap_or(0);
        if feedback.kind == DeviceActionKind::RollbackDriver && code == 259 {
            return label("hardware.deviceActions.errorNoRollback");
        }
        return match code {
            51 | 5 => label("hardware.deviceActions.errorAccessDenied"),
            23 => label("hardware.deviceActions.errorVetoed"),
            32 => label("hardware.deviceActions.errorBusy"),
            _ => tr!("hardware.deviceActions.errorFailed", code = code),
        };
    }
    if feedback.kind == DeviceActionKind::Remove
        && let Some(code) = feedback.code
    {
        return tr!("hardware.deviceActions.doneRemoveIncomplete", code = code);
    }
    if feedback.reboot_required {
        return label("hardware.deviceActions.needReboot");
    }
    label(match feedback.kind {
        DeviceActionKind::Enable => "hardware.deviceActions.doneEnable",
        DeviceActionKind::Disable => "hardware.deviceActions.doneDisable",
        DeviceActionKind::Remove => "hardware.deviceActions.doneRemove",
        DeviceActionKind::Rescan => "hardware.deviceActions.doneRescan",
        DeviceActionKind::InstallDriver => "hardware.deviceActions.doneInstallDriver",
        DeviceActionKind::RollbackDriver => "hardware.deviceActions.doneRollbackDriver",
        DeviceActionKind::WakeEnable => "hardware.deviceActions.doneWakeEnable",
        DeviceActionKind::WakeDisable => "hardware.deviceActions.doneWakeDisable",
    })
}

fn confirm_prompt(action: &PendingDeviceAction) -> String {
    match action.kind {
        DeviceActionKind::Enable => tr!(
            "hardware.deviceActions.confirmEnable",
            name = action.name.clone()
        ),
        DeviceActionKind::Disable => tr!(
            "hardware.deviceActions.confirmDisable",
            name = action.name.clone()
        ),
        DeviceActionKind::Remove => tr!(
            "hardware.deviceActions.confirmRemove",
            name = action.name.clone()
        ),
        DeviceActionKind::Rescan => String::new(),
        DeviceActionKind::InstallDriver => tr!(
            "hardware.deviceActions.confirmInstallDriver",
            name = action.name.clone()
        ),
        DeviceActionKind::RollbackDriver => tr!(
            "hardware.deviceActions.confirmRollbackDriver",
            name = action.name.clone()
        ),
        DeviceActionKind::WakeEnable => tr!(
            "hardware.deviceActions.confirmWakeEnable",
            name = action.name.clone()
        ),
        DeviceActionKind::WakeDisable => tr!(
            "hardware.deviceActions.confirmWakeDisable",
            name = action.name.clone()
        ),
    }
}

fn confirm_warning_key(kind: DeviceActionKind) -> &'static str {
    match kind {
        DeviceActionKind::Remove => "hardware.deviceActions.removeWarning",
        DeviceActionKind::InstallDriver => "hardware.deviceActions.installWarning",
        DeviceActionKind::RollbackDriver => "hardware.deviceActions.rollbackWarning",
        DeviceActionKind::WakeEnable | DeviceActionKind::WakeDisable => {
            "hardware.deviceActions.wakeWarning"
        }
        _ => "hardware.deviceActions.toggleWarning",
    }
}

fn matches_query(node: &DeviceNode, query: &str) -> bool {
    if query.is_empty() {
        return true;
    }
    let needle = query.to_lowercase();
    node.name.to_lowercase().contains(&needle)
        || node.description.to_lowercase().contains(&needle)
        || node.class_key.to_lowercase().contains(&needle)
        || node.id.to_lowercase().contains(&needle)
        || node.manufacturer.to_lowercase().contains(&needle)
}

/// The localized class name: the class presentation key's locale entry, or
/// the system class name for classes without one.
fn class_name(class_key: &str) -> String {
    let (_, key) = class_presentation(class_key);
    let locale_key = format!("hardware.deviceClass.{key}");
    let localized = argus_core::i18n::text(&locale_key);
    if localized != locale_key {
        localized
    } else if class_key.is_empty() {
        argus_core::i18n::text("hardware.deviceClass.other")
    } else {
        class_key.to_owned()
    }
}

/// What the events tab shows under an event's header: a known Kernel-PnP
/// event's localized description, the log's own message, or a generic line
/// with the event id.
fn event_text(event: &argus_core::devices::DeviceEvent) -> String {
    if event.event_id != 0 {
        let key = format!("hardware.deviceEvents.event{}", event.event_id);
        let localized = argus_core::i18n::text(&key);
        if localized != key {
            return localized;
        }
    }
    if !event.message.is_empty() {
        return event.message.clone();
    }
    if event.event_id != 0 {
        return tr!("hardware.deviceEvents.generic", id = event.event_id);
    }
    String::new()
}

fn format_size(bytes: u64) -> String {
    if bytes >= 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    } else if bytes >= 1024 {
        format!("{:.0} KB", bytes as f64 / 1024.0)
    } else {
        format!("{bytes} B")
    }
}

fn state_title(state: DeviceState) -> String {
    label(match state {
        DeviceState::Started => "hardware.deviceState.started",
        DeviceState::Disabled => "hardware.deviceState.disabled",
        DeviceState::Problem => "hardware.deviceState.problem",
        DeviceState::NotPresent => "hardware.deviceState.notPresent",
        DeviceState::Unknown => "hardware.deviceState.unknown",
    })
}

fn state_color(state: DeviceState, palette: &Palette) -> Hsla {
    match state {
        DeviceState::Started => palette.network,
        DeviceState::Disabled | DeviceState::Problem => palette.danger,
        DeviceState::NotPresent | DeviceState::Unknown => palette.faint,
    }
}

fn problem_key(code: u32) -> &'static str {
    match code {
        22 => "hardware.problem.disabled",
        1 | 10 | 24 | 31 => "hardware.problem.cannotStart",
        3 | 28 | 39 => "hardware.problem.driverMissing",
        43 => "hardware.problem.stopped",
        45 => "hardware.problem.notConnected",
        52 => "hardware.problem.signature",
        12 | 13 | 14 | 16 => "hardware.problem.resources",
        _ => "hardware.problem.other",
    }
}

fn info_row(title: String, value: String, palette: &Palette) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap(px(1.))
        .child(
            div()
                .text_size(theme::font(10.))
                .text_color(palette.faint)
                .child(title),
        )
        .child(
            div()
                .text_size(theme::font(10.5))
                .text_color(palette.ink)
                .child(value),
        )
        .into_any_element()
}

impl Desktop {
    /// Asks for a fresh device tree with the current hidden-device setting,
    /// keeping the one shown until the answer arrives.
    pub(in crate::frontend) fn request_devices(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.request(
            crate::app_command::AppCommand::ListDevices {
                include_hidden: self.hardware.devices.include_hidden,
            },
            Some(Answer::Devices),
            crate::app_command::RequestMeta::default(),
            window,
            cx,
        );
    }

    /// Opens or closes the driver manager panel, reading the installed
    /// packages the first time it opens.
    pub(super) fn toggle_driver_manager(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.hardware.devices.drivers_open = !self.hardware.devices.drivers_open;
        if self.hardware.devices.drivers_open && !self.held.driver_packages.came() {
            self.request(
                crate::app_command::AppCommand::ListDriverPackages,
                Some(Answer::DriverPackages),
                crate::app_command::RequestMeta::default(),
                window,
                cx,
            );
        }
        cx.notify();
    }

    /// Opens the driver manager panel, reading the packages if it was not
    /// read yet.
    pub(super) fn open_driver_manager(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.hardware.devices.drivers_open {
            self.toggle_driver_manager(window, cx);
        } else if !self.held.driver_packages.came() {
            self.request(
                crate::app_command::AppCommand::ListDriverPackages,
                Some(Answer::DriverPackages),
                crate::app_command::RequestMeta::default(),
                window,
                cx,
            );
        }
        cx.notify();
    }

    /// A picked INF file becomes an install action waiting for confirmation.
    pub(in crate::frontend) fn driver_inf_picked(&mut self, path: String) {
        let name = path
            .rsplit(['\\', '/'])
            .next()
            .filter(|part| !part.is_empty())
            .unwrap_or(path.as_str())
            .to_owned();
        self.hardware.devices.pending_action = Some(PendingDeviceAction {
            kind: DeviceActionKind::InstallDriver,
            instance_id: String::new(),
            name,
            critical: false,
            delete_driver: false,
            inf_path: path,
        });
        self.hardware.devices.action_feedback = None;
    }

    /// Collects a finished device write from the held outcome and applies it.
    pub(super) fn sync_device_action(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.hardware.devices.in_flight.is_none() || self.awaits(&Answer::DeviceOp) {
            return;
        }
        let Some(action) = self.hardware.devices.in_flight.take() else {
            return;
        };
        // A failure without an outcome was recorded by `device_action_failed`;
        // reaching here without one means the request never answered.
        let Some(outcome) = self.held.device_op.get().cloned() else {
            self.hardware.devices.action_feedback = Some(DeviceActionFeedback {
                kind: action.kind,
                ok: false,
                reboot_required: false,
                code: None,
                failure: Some(label("hardware.deviceActions.errorUnknown")),
                guide: None,
            });
            return;
        };
        self.finish_device_action(action, outcome, false, window, cx);
        cx.notify();
    }

    /// Records a device write that failed before producing a device outcome,
    /// keeping the host's reason and the privilege route that can resolve it.
    pub(in crate::frontend) fn device_action_failed(
        &mut self,
        error: &crate::app_command::HostActionError,
        message: &str,
    ) {
        use crate::app_command::HostActionError;
        let kind = self
            .hardware
            .devices
            .in_flight
            .take()
            .map(|action| action.kind)
            .unwrap_or(DeviceActionKind::Rescan);
        let (text, guide) = match error {
            HostActionError::ServiceOutdated => (
                label("hardware.deviceActions.errorServiceOutdated"),
                Some(DeviceGuide::Update),
            ),
            HostActionError::Action(argus_core::actions::ActionError::AccessDenied)
            | HostActionError::AccessDeniedPrivileged => (
                label("hardware.deviceActions.errorAccessDenied"),
                Some(DeviceGuide::Resolve),
            ),
            HostActionError::Routing(_) => (
                label("hardware.deviceActions.errorServiceUnavailable"),
                Some(DeviceGuide::Resolve),
            ),
            _ => (message.to_owned(), None),
        };
        self.hardware.devices.pending_action = None;
        self.held.device_op = Heard::NotYet;
        self.hardware.devices.action_feedback = Some(DeviceActionFeedback {
            kind,
            ok: false,
            reboot_required: false,
            code: None,
            failure: Some(text),
            guide,
        });
    }

    /// Runs a device write: a fixture plays back a successful result and
    /// updates its tree locally; a live run asks the privileged service.
    pub(super) fn start_device_action(
        &mut self,
        action: PendingDeviceAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.hardware.devices.pending_action = None;
        self.hardware.devices.action_feedback = None;
        if self.options.fixture.is_some() {
            let outcome = argus_service::DeviceOpOutcome {
                ok: true,
                ..Default::default()
            };
            self.finish_device_action(action, outcome, true, window, cx);
            cx.notify();
            return;
        }
        self.hardware.devices.in_flight = Some(action.clone());
        self.held.device_op = Heard::NotYet;
        let command = match action.kind {
            DeviceActionKind::Enable => crate::app_command::AppCommand::SetDeviceState {
                instance_id: action.instance_id.clone(),
                enable: true,
            },
            DeviceActionKind::Disable => crate::app_command::AppCommand::SetDeviceState {
                instance_id: action.instance_id.clone(),
                enable: false,
            },
            DeviceActionKind::Remove => crate::app_command::AppCommand::RemoveDevice {
                instance_id: action.instance_id.clone(),
                delete_driver: action.delete_driver,
            },
            DeviceActionKind::Rescan => {
                crate::app_command::AppCommand::RescanDevices { synchronous: true }
            }
            DeviceActionKind::InstallDriver => crate::app_command::AppCommand::InstallDriver {
                inf_path: action.inf_path.clone(),
            },
            DeviceActionKind::RollbackDriver => crate::app_command::AppCommand::RollbackDriver {
                instance_id: action.instance_id.clone(),
            },
            DeviceActionKind::WakeEnable => crate::app_command::AppCommand::SetWakeArmed {
                instance_id: action.instance_id.clone(),
                enable: true,
            },
            DeviceActionKind::WakeDisable => crate::app_command::AppCommand::SetWakeArmed {
                instance_id: action.instance_id.clone(),
                enable: false,
            },
        };
        self.request(
            command,
            Some(Answer::DeviceOp),
            crate::app_command::RequestMeta::default(),
            window,
            cx,
        );
        cx.notify();
    }

    fn finish_device_action(
        &mut self,
        action: PendingDeviceAction,
        outcome: argus_service::DeviceOpOutcome,
        fixture: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let code = outcome.configret.or(outcome.win32_error);
        let denied = !outcome.ok && matches!(code, Some(5 | 51));
        self.hardware.devices.action_feedback = Some(DeviceActionFeedback {
            kind: action.kind,
            ok: outcome.ok,
            reboot_required: outcome.reboot_required,
            code,
            failure: None,
            guide: denied.then_some(DeviceGuide::Resolve),
        });
        if !outcome.ok {
            return;
        }
        if fixture {
            if matches!(
                action.kind,
                DeviceActionKind::WakeEnable | DeviceActionKind::WakeDisable
            ) {
                if let Some(details) = self.held.device_details.get_mut(&action.instance_id) {
                    details.power.wake_armed = Some(action.kind == DeviceActionKind::WakeEnable);
                }
                return;
            }
            if let Some(mut tree) = self.held.devices.get().cloned() {
                match action.kind {
                    DeviceActionKind::Enable | DeviceActionKind::Disable => {
                        if let Some(node) = tree
                            .devices
                            .iter_mut()
                            .find(|node| node.id == action.instance_id)
                        {
                            if action.kind == DeviceActionKind::Enable {
                                node.status = DeviceState::Started;
                                node.problem_code = 0;
                            } else {
                                node.status = DeviceState::Disabled;
                                node.problem_code = 22;
                            }
                        }
                    }
                    DeviceActionKind::Remove => {
                        if let Some(node) = tree
                            .devices
                            .iter_mut()
                            .find(|node| node.id == action.instance_id)
                        {
                            node.present = false;
                            node.status = DeviceState::NotPresent;
                        }
                    }
                    DeviceActionKind::Rescan
                    | DeviceActionKind::InstallDriver
                    | DeviceActionKind::RollbackDriver => {}
                    DeviceActionKind::WakeEnable | DeviceActionKind::WakeDisable => {}
                }
                self.held.devices = Heard::Told(tree);
            }
            if action.kind != DeviceActionKind::Rescan {
                self.held.device_details.remove(&action.instance_id);
            }
            if action.kind == DeviceActionKind::Remove
                && self.hardware.devices.selected.as_deref() == Some(action.instance_id.as_str())
            {
                self.hardware.devices.selected = None;
            }
            return;
        }
        self.held.devices = Heard::NotYet;
        self.request_devices(window, cx);
        if action.kind != DeviceActionKind::Rescan {
            self.held.device_details.remove(&action.instance_id);
            if action.kind != DeviceActionKind::Remove
                && self.hardware.devices.selected.as_deref() == Some(action.instance_id.as_str())
            {
                self.select_device(action.instance_id.clone(), window, cx);
            }
        }
    }

    /// Selects a device and asks for its details when they are not held.
    pub(super) fn select_device(
        &mut self,
        id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.hardware.devices.selected = Some(id.clone());
        if !self.held.device_details.contains_key(&id) {
            self.request(
                crate::app_command::AppCommand::DeviceDetails { id: id.clone() },
                Some(Answer::DeviceDetails(id)),
                crate::app_command::RequestMeta::default(),
                window,
                cx,
            );
        }
    }

    /// Selects the first present device of the class a scene part belongs to,
    /// for the detail card's "locate in device manager" action. Clears the
    /// search, expands the class (and its ancestors in the connection view),
    /// reveals the row in the tree and scrolls the page to the device manager.
    pub(super) fn locate_device_for_part(
        &mut self,
        part: PartId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let keyword = match part {
            PartId::Cpu(_) => "processor",
            PartId::Ram(_) => "system",
            PartId::M2(_) | PartId::Sata(_) => "diskdrive",
            PartId::Gpu(_) => "display",
            PartId::Nic(_) => "net",
            _ => return,
        };
        let Some(tree) = self.held.devices.get().cloned() else {
            self.request_devices(window, cx);
            return;
        };
        let found = tree
            .devices
            .iter()
            .find(|node| node.present && node.class_key.to_lowercase().contains(keyword))
            .cloned();
        let Some(node) = found else {
            return;
        };
        self.reveal_device_in_tree(&node, &tree, window, cx);
    }

    /// Selects `node` in the tree, clears the filter, opens the class or
    /// connection ancestors that hide its row and scrolls the page to the
    /// device manager.
    fn reveal_device_in_tree(
        &mut self,
        node: &DeviceNode,
        tree: &DeviceTree,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Clear the filter so the located device is not hidden by an old query.
        self.hardware.devices.query.clear();
        if let Some(input) = self.overlay.inputs.get("hardwareDeviceSearch").cloned() {
            input.update(cx, |state, cx| state.set_value("", window, cx));
        }
        self.hardware
            .devices
            .collapsed_classes
            .remove(&node.class_key);
        if self.hardware.devices.view == DeviceView::ByConnection {
            let mut parent = node.parent.clone();
            while let Some(id) = parent {
                self.hardware.devices.expanded_nodes.insert(id.clone());
                parent = tree
                    .devices
                    .iter()
                    .find(|candidate| candidate.id == id)
                    .and_then(|candidate| candidate.parent.clone());
            }
        }
        let row = device_row_index(
            self.hardware.devices.view,
            &tree.devices,
            self.hardware.devices.include_hidden,
            &self.hardware.devices.collapsed_classes,
            &self.hardware.devices.expanded_nodes,
            &node.id,
        );
        self.select_device(node.id.clone(), window, cx);
        if let Some(row) = row {
            self.hardware.devices.tree_scroll.scroll_to_item(row);
        }
        self.scroll_to_device_manager(cx);
    }

    /// Scrolls the hardware page to the device manager section.
    fn scroll_to_device_manager(&mut self, cx: &mut Context<Self>) {
        // The device manager is the last child of the page; the service
        // banner above the scene shifts its index when it is shown.
        let devices_index = if self
            .held
            .privilege
            .get()
            .is_some_and(|status| !widgets::service_connected(status))
        {
            2
        } else {
            1
        };
        self.hardware.content_scroll.scroll_to_item(devices_index);
        cx.notify();
    }

    /// Selects the first device that reports a problem (or is disabled) for
    /// the self-check's "view problem devices" action, clearing the search
    /// so the device is not filtered out. When no such device exists the
    /// device manager is still brought into view and a notice is shown.
    pub(in crate::frontend) fn locate_problem_device(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tree) = self.held.devices.get().cloned() else {
            self.hardware.devices.pending_locate_problem = true;
            self.request_devices(window, cx);
            return;
        };
        self.hardware.devices.pending_locate_problem = false;
        let found = tree
            .devices
            .iter()
            .find(|node| node.present && node.problem_code != 0)
            .or_else(|| {
                tree.devices
                    .iter()
                    .find(|node| node.present && node.status == DeviceState::Disabled)
            })
            .cloned();
        if let Some(node) = found {
            self.reveal_device_in_tree(&node, &tree, window, cx);
            return;
        }
        // No problem device: still respond by scrolling to the device
        // manager and telling the user why nothing was selected.
        self.scroll_to_device_manager(cx);
        self.notify_toast(
            widgets::ToastKind::Info,
            label("hardware.devices.noProblems"),
        );
    }

    fn device_row(
        &self,
        node: &DeviceNode,
        row_index: usize,
        depth: usize,
        chevron: Option<bool>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.nav.palette;
        let selected = self.hardware.devices.selected.as_deref() == Some(node.id.as_str());
        let is_test = self.options.test;
        let anchors = self.nav.anchors.clone();
        let glyph = device_glyph(node);
        let state = node.status;
        let tint = state_color(state, &p);
        let mut row = div()
            .id(SharedString::from(format!("hardware-device-{}", node.id)))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(5.))
            .pl(px(6. + depth as f32 * 14.))
            .pr(px(8.))
            .py(px(3.))
            .rounded(px(4.))
            .bg(if selected { p.control_checked } else { p.layer })
            .hover(|style| style.bg(if selected { p.control_checked } else { p.hover }))
            .on_mouse_down(MouseButton::Left, {
                let id = node.id.clone();
                cx.listener(move |this, _, window, cx| {
                    this.select_device(id.clone(), window, cx);
                    cx.notify();
                })
            });
        if let Some(expanded) = chevron {
            let id = node.id.clone();
            row = row.child(
                div()
                    .flex()
                    .flex_shrink_0()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            if !this.hardware.devices.expanded_nodes.remove(&id) {
                                this.hardware.devices.expanded_nodes.insert(id.clone());
                            }
                            cx.stop_propagation();
                            cx.notify();
                        }),
                    )
                    .child(
                        icon(
                            if expanded {
                                "ChevronDown"
                            } else {
                                "ChevronRight"
                            },
                            p.muted,
                        )
                        .size(px(11.)),
                    ),
            );
        } else {
            row = row.child(div().w(px(11.)).flex_shrink_0());
        }
        row = row
            .child(
                icon(glyph, if node.present { p.accent } else { p.faint })
                    .size(px(12.))
                    .flex_shrink_0(),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(theme::font(11.))
                    .text_color(if node.present { p.ink } else { p.faint })
                    .child(node.name.clone()),
            )
            .child(
                icon(
                    match state {
                        DeviceState::Started => "CheckIcon",
                        DeviceState::Disabled | DeviceState::Problem => "WarningIcon",
                        DeviceState::NotPresent => "EyeOffIcon",
                        DeviceState::Unknown => "InfoIcon",
                    },
                    tint,
                )
                .size(px(11.))
                .flex_shrink_0(),
            )
            .when(is_test, |row| {
                row.child(crate::frontend::layout::anchor_probe(
                    SharedString::from(format!("hardware-device-row-{row_index}")),
                    anchors.clone(),
                ))
            });
        row.into_any_element()
    }

    fn push_connection_rows<'a>(
        &self,
        node: &'a DeviceNode,
        children: &HashMap<&'a str, Vec<&'a DeviceNode>>,
        depth: usize,
        rows: &mut Vec<AnyElement>,
        row_index: &mut usize,
        cx: &mut Context<Self>,
    ) {
        let child_list = children
            .get(node.id.as_str())
            .map(|list| list.as_slice())
            .unwrap_or(&[]);
        let has_children = !child_list.is_empty();
        let expanded = self.hardware.devices.expanded_nodes.contains(&node.id);
        rows.push(self.device_row(
            node,
            *row_index,
            depth,
            has_children.then_some(expanded),
            cx,
        ));
        *row_index += 1;
        if expanded {
            for child in child_list {
                self.push_connection_rows(child, children, depth + 1, rows, row_index, cx);
            }
        }
    }

    fn device_tree_rows(
        &self,
        filtered: &[&DeviceNode],
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let p = self.nav.palette;
        let anchors = self.nav.anchors.clone();
        let is_test = self.options.test;
        let mut rows: Vec<AnyElement> = Vec::new();
        let mut row_index = 0usize;
        if self.hardware.devices.view == DeviceView::ByClass {
            let mut groups: BTreeMap<String, Vec<&DeviceNode>> = BTreeMap::new();
            for node in filtered {
                groups
                    .entry(node.class_key.clone())
                    .or_default()
                    .push(*node);
            }
            let mut groups: Vec<(String, Vec<&DeviceNode>)> = groups.into_iter().collect();
            groups.sort_by(|left, right| {
                class_name(&left.0)
                    .to_lowercase()
                    .cmp(&class_name(&right.0).to_lowercase())
            });
            for (class_key, nodes) in groups {
                let collapsed = self.hardware.devices.collapsed_classes.contains(&class_key);
                let (glyph, _) = class_presentation(&class_key);
                let toggle_key = class_key.clone();
                let header = div()
                    .id(SharedString::from(format!(
                        "hardware-device-class-{}",
                        class_key
                    )))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(6.))
                    .px(px(6.))
                    .py(px(4.))
                    .rounded(px(4.))
                    .hover(|style| style.bg(p.hover))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            if !this.hardware.devices.collapsed_classes.remove(&toggle_key) {
                                this.hardware
                                    .devices
                                    .collapsed_classes
                                    .insert(toggle_key.clone());
                            }
                            cx.notify();
                        }),
                    )
                    .child(
                        icon(
                            if collapsed {
                                "ChevronRight"
                            } else {
                                "ChevronDown"
                            },
                            p.muted,
                        )
                        .size(px(12.)),
                    )
                    .child(icon(glyph, p.accent).size(px(13.)))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(theme::font(11.5))
                            .font_weight(theme::LABEL_WEIGHT)
                            .text_color(p.ink)
                            .child(class_name(&class_key)),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_size(theme::font(10.5))
                            .text_color(p.faint)
                            .child(nodes.len().to_string()),
                    )
                    .when(is_test, |header| {
                        header.child(crate::frontend::layout::anchor_probe(
                            SharedString::from(format!("hardware-device-class-{class_key}")),
                            anchors.clone(),
                        ))
                    });
                rows.push(header.into_any_element());
                if !collapsed {
                    for node in nodes {
                        rows.push(self.device_row(node, row_index, 1, None, cx));
                        row_index += 1;
                    }
                }
            }
        } else {
            let ids: HashSet<&str> = filtered.iter().map(|node| node.id.as_str()).collect();
            let mut children: HashMap<&str, Vec<&DeviceNode>> = HashMap::new();
            let mut roots: Vec<&DeviceNode> = Vec::new();
            for node in filtered {
                match node.parent.as_deref().filter(|parent| ids.contains(parent)) {
                    Some(parent) => children.entry(parent).or_default().push(*node),
                    None => roots.push(*node),
                }
            }
            for root in roots {
                self.push_connection_rows(root, &children, 0, &mut rows, &mut row_index, cx);
            }
        }
        rows
    }

    /// Confirmation and feedback shown in the detail pane when no device is
    /// selected, so driver installation, rescanning and their results stay
    /// visible without a selected device.
    fn device_action_inline(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let pending = self.hardware.devices.pending_action.clone();
        let feedback = self.hardware.devices.action_feedback.clone();
        if pending.is_none() && feedback.is_none() {
            return None;
        }
        let p = self.nav.palette;
        let is_test = self.options.test;
        let anchors = self.nav.anchors.clone();
        let mut boxed = div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .p(px(6.))
            .rounded(px(4.))
            .border_1()
            .border_color(p.stroke)
            .bg(p.chart_surface)
            .max_w(px(300.));
        if let Some(feedback) = feedback {
            let color = if !feedback.ok {
                p.danger
            } else if feedback.reboot_required {
                p.io
            } else {
                p.network
            };
            boxed = boxed.child(
                div()
                    .text_size(theme::font(10.5))
                    .text_color(color)
                    .child(action_feedback_text(&feedback)),
            );
            if let Some(guide) = feedback.guide
                && self.options.fixture.is_none()
            {
                use argus_service::{ManageServiceAction, ServiceState};
                let target = match guide {
                    DeviceGuide::Update => Some((
                        Some(ManageServiceAction::Update),
                        "hardware.deviceActions.updateService",
                    )),
                    DeviceGuide::Resolve if !self.privileged() => match self.held.privilege.get() {
                        Some(status) => Some(match status.state {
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
                        }),
                        None => Some((None, "hardware.deviceActions.openPrivilegeSettings")),
                    },
                    DeviceGuide::Resolve => None,
                };
                if let Some((service_action, key)) = target {
                    let button = match service_action {
                        Some(action) => self
                            .btn_small(
                                "hardware-device-privilege-fix",
                                label(key),
                                None,
                                Tone::Plain,
                            )
                            .when(is_test, |button| {
                                button.child(crate::frontend::layout::anchor_probe(
                                    "hardware-device-privilege-fix",
                                    anchors.clone(),
                                ))
                            })
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.manage_service(action, window, cx);
                            })),
                        None => self
                            .btn_small(
                                "hardware-device-open-settings",
                                label(key),
                                None,
                                Tone::Plain,
                            )
                            .when(is_test, |button| {
                                button.child(crate::frontend::layout::anchor_probe(
                                    "hardware-device-open-settings",
                                    anchors.clone(),
                                ))
                            })
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.act(
                                    crate::frontend::FrontendAction::Page(
                                        crate::frontend::Page::Settings,
                                    ),
                                    window,
                                    cx,
                                );
                            })),
                    };
                    boxed = boxed.child(button);
                }
            }
        }
        if let Some(action) = pending {
            let confirm_action = action.clone();
            boxed = boxed
                .child(
                    div()
                        .text_size(theme::font(10.5))
                        .text_color(p.ink)
                        .child(confirm_prompt(&action)),
                )
                .child(
                    div()
                        .text_size(theme::font(10.))
                        .text_color(p.faint)
                        .child(label(confirm_warning_key(action.kind))),
                )
                .when(action.critical, |confirm| {
                    confirm.child(
                        div()
                            .text_size(theme::font(10.))
                            .text_color(p.danger)
                            .child(label("hardware.deviceActions.criticalWarning")),
                    )
                })
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .gap(px(6.))
                        .child(
                            self.btn_small(
                                "hardware-device-action-confirm",
                                label("hardware.deviceActions.confirm"),
                                Some("CheckIcon"),
                                Tone::Danger,
                            )
                            .when(is_test, |button| {
                                button.child(crate::frontend::layout::anchor_probe(
                                    "hardware-device-action-confirm",
                                    anchors.clone(),
                                ))
                            })
                            .on_click(cx.listener(
                                move |this, _, window, cx| {
                                    this.start_device_action(confirm_action.clone(), window, cx);
                                },
                            )),
                        )
                        .child(
                            self.btn_small(
                                "hardware-device-action-cancel",
                                label("hardware.deviceActions.cancel"),
                                None,
                                Tone::Plain,
                            )
                            .when(is_test, |button| {
                                button.child(crate::frontend::layout::anchor_probe(
                                    "hardware-device-action-cancel",
                                    anchors.clone(),
                                ))
                            })
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.hardware.devices.pending_action = None;
                                cx.notify();
                            })),
                        ),
                );
        }
        Some(boxed.into_any_element())
    }

    fn device_detail_pane(&self, node: Option<&DeviceNode>, cx: &mut Context<Self>) -> AnyElement {
        let p = self.nav.palette;
        let is_test = self.options.test;
        let anchors = self.nav.anchors.clone();
        let Some(node) = node else {
            let notice = self.device_action_inline(cx);
            return div()
                .size_full()
                .p(px(10.))
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(8.))
                .text_size(theme::font(11.))
                .text_color(p.faint)
                .child(label("hardware.devices.selectHint"))
                .when_some(notice, |pane, notice| pane.child(notice))
                .into_any_element();
        };
        let state = node.status;
        let tint = state_color(state, &p);
        let mut header = div()
            .flex()
            .flex_col()
            .gap(px(3.))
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
                            .child(node.name.clone()),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_size(theme::font(10.5))
                            .text_color(tint)
                            .child(state_title(state)),
                    ),
            )
            .child(
                div()
                    .text_size(theme::font(10.))
                    .text_color(p.faint)
                    .child(format!("{} · {}", class_name(&node.class_key), node.id)),
            );
        if node.problem_code != 0 {
            header = header.child(
                div()
                    .text_size(theme::font(10.5))
                    .text_color(tint)
                    .child(tr!(
                        "hardware.deviceDetail.problem",
                        code = node.problem_code,
                        text = label(problem_key(node.problem_code))
                    )),
            );
        }
        let mut tabs = div().flex().flex_row().items_center().gap(px(2.));
        for tab in DeviceTab::ALL {
            let active = self.hardware.devices.tab == tab;
            let tab_key = tab.key();
            tabs = tabs.child(
                self.btn_small(
                    SharedString::from(format!("hardware-device-tab-{tab_key}")),
                    label(tab.title_key()),
                    None,
                    if active { Tone::Accent } else { Tone::Ghost },
                )
                .flex_shrink_0()
                .when(is_test, {
                    let anchor = SharedString::from(format!("hardware-device-tab-{tab_key}"));
                    let anchors = anchors.clone();
                    move |button| {
                        button.child(crate::frontend::layout::anchor_probe(
                            anchor.clone(),
                            anchors.clone(),
                        ))
                    }
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.hardware.devices.tab = tab;
                    cx.notify();
                })),
            );
        }
        let body: AnyElement = match self.hardware.devices.tab {
            DeviceTab::General => {
                let rows = vec![
                    info_row(
                        label("hardware.deviceDetail.description"),
                        node.description.clone(),
                        &p,
                    ),
                    info_row(
                        label("hardware.deviceDetail.manufacturer"),
                        node.manufacturer.clone(),
                        &p,
                    ),
                    info_row(
                        label("hardware.deviceDetail.location"),
                        node.location.clone(),
                        &p,
                    ),
                    info_row(label("hardware.deviceDetail.deviceId"), node.id.clone(), &p),
                    info_row(
                        label("hardware.deviceDetail.parent"),
                        node.parent.clone().unwrap_or_else(|| "—".into()),
                        &p,
                    ),
                ];
                div()
                    .flex()
                    .flex_col()
                    .gap(px(5.))
                    .children(rows)
                    .into_any_element()
            }
            DeviceTab::Driver => {
                let mut rows: Vec<AnyElement> = Vec::new();
                match &node.driver {
                    Some(driver) => {
                        rows.push(info_row(
                            label("hardware.deviceDetail.driverProvider"),
                            driver.provider.clone(),
                            &p,
                        ));
                        rows.push(info_row(
                            label("hardware.deviceDetail.driverVersion"),
                            driver.version.clone(),
                            &p,
                        ));
                        rows.push(info_row(
                            label("hardware.deviceDetail.driverDate"),
                            driver.date.clone(),
                            &p,
                        ));
                        rows.push(info_row(
                            label("hardware.deviceDetail.driverInf"),
                            driver.inf.clone(),
                            &p,
                        ));
                        rows.push(info_row(
                            label("hardware.deviceDetail.driverDescription"),
                            driver.description.clone(),
                            &p,
                        ));
                    }
                    None => rows.push(
                        div()
                            .text_size(theme::font(11.))
                            .text_color(p.faint)
                            .child(label("hardware.deviceDetail.noDriver"))
                            .into_any_element(),
                    ),
                }
                let rollback_action = PendingDeviceAction {
                    kind: DeviceActionKind::RollbackDriver,
                    instance_id: node.id.clone(),
                    name: node.name.clone(),
                    critical: false,
                    delete_driver: false,
                    inf_path: String::new(),
                };
                let rollback_button = self
                    .btn_small(
                        "hardware-device-rollback-driver",
                        label("hardware.deviceActions.rollbackDriver"),
                        None,
                        Tone::Plain,
                    )
                    .when(is_test, |button| {
                        button.child(crate::frontend::layout::anchor_probe(
                            "hardware-device-rollback-driver",
                            anchors.clone(),
                        ))
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.hardware.devices.pending_action = Some(rollback_action.clone());
                        this.hardware.devices.action_feedback = None;
                        cx.notify();
                    }));
                let update_button = self
                    .btn_small(
                        "hardware-device-update-driver",
                        label("hardware.deviceActions.updateDriver"),
                        None,
                        Tone::Plain,
                    )
                    .when(is_test, |button| {
                        button.child(crate::frontend::layout::anchor_probe(
                            "hardware-device-update-driver",
                            anchors.clone(),
                        ))
                    })
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.open_driver_manager(window, cx);
                    }));
                rows.push(
                    div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap(px(6.))
                        .child(rollback_button)
                        .child(update_button)
                        .into_any_element(),
                );
                div()
                    .flex()
                    .flex_col()
                    .gap(px(5.))
                    .children(rows)
                    .into_any_element()
            }
            DeviceTab::Details => match self.held.device_details.get(&node.id) {
                None => div()
                    .text_size(theme::font(11.))
                    .text_color(p.faint)
                    .child(label("hardware.deviceDetail.loading"))
                    .into_any_element(),
                Some(details) if details.properties.is_empty() => div()
                    .text_size(theme::font(11.))
                    .text_color(p.faint)
                    .child(label("hardware.deviceDetail.noProperties"))
                    .into_any_element(),
                Some(details) => {
                    let rows: Vec<AnyElement> = details
                        .properties
                        .iter()
                        .map(|property| {
                            let title = match &property.label_key {
                                Some(key) => label(key),
                                None => property.key.clone(),
                            };
                            info_row(title, property.value.clone(), &p)
                        })
                        .collect();
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(5.))
                        .children(rows)
                        .into_any_element()
                }
            },
            DeviceTab::Resources => match self.held.device_details.get(&node.id) {
                None => div()
                    .text_size(theme::font(11.))
                    .text_color(p.faint)
                    .child(label("hardware.deviceDetail.loading"))
                    .into_any_element(),
                Some(details)
                    if details.resources.memory.is_empty()
                        && details.resources.io.is_empty()
                        && details.resources.interrupts.is_empty()
                        && details.resources.dma.is_empty() =>
                {
                    div()
                        .text_size(theme::font(11.))
                        .text_color(p.faint)
                        .child(label("hardware.deviceDetail.noResources"))
                        .into_any_element()
                }
                Some(details) => {
                    let mut rows = Vec::new();
                    for range in &details.resources.memory {
                        rows.push(info_row(
                            label("hardware.deviceDetail.resourceMemory"),
                            format!(
                                "0x{:08X} – 0x{:08X}",
                                range.start,
                                range.start + range.length.saturating_sub(1)
                            ),
                            &p,
                        ));
                    }
                    for range in &details.resources.io {
                        rows.push(info_row(
                            label("hardware.deviceDetail.resourceIo"),
                            format!(
                                "0x{:04X} – 0x{:04X}",
                                range.start,
                                range.start + range.length.saturating_sub(1)
                            ),
                            &p,
                        ));
                    }
                    for irq in &details.resources.interrupts {
                        rows.push(info_row(
                            label("hardware.deviceDetail.resourceIrq"),
                            irq.to_string(),
                            &p,
                        ));
                    }
                    for dma in &details.resources.dma {
                        rows.push(info_row(
                            label("hardware.deviceDetail.resourceDma"),
                            dma.to_string(),
                            &p,
                        ));
                    }
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(5.))
                        .children(rows)
                        .into_any_element()
                }
            },
            DeviceTab::Events => match self.held.device_details.get(&node.id) {
                None => div()
                    .text_size(theme::font(11.))
                    .text_color(p.faint)
                    .child(label("hardware.deviceDetail.loading"))
                    .into_any_element(),
                Some(details) if details.events_unavailable => div()
                    .text_size(theme::font(11.))
                    .text_color(p.faint)
                    .child(label("hardware.deviceDetail.eventsUnavailable"))
                    .into_any_element(),
                Some(details) if details.events.is_empty() => div()
                    .text_size(theme::font(11.))
                    .text_color(p.faint)
                    .child(label("hardware.deviceDetail.noEvents"))
                    .into_any_element(),
                Some(details) => {
                    let rows: Vec<AnyElement> = details
                        .events
                        .iter()
                        .map(|event| {
                            let title = if event.event_id != 0 {
                                tr!(
                                    "hardware.deviceEvents.header",
                                    time = event.time.clone(),
                                    source = event.source.clone(),
                                    id = event.event_id
                                )
                            } else {
                                format!("{} · {}", event.time, event.source)
                            };
                            info_row(title, event_text(event), &p)
                        })
                        .collect();
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(5.))
                        .children(rows)
                        .into_any_element()
                }
            },
            DeviceTab::Power => match self.held.device_details.get(&node.id) {
                None => div()
                    .text_size(theme::font(11.))
                    .text_color(p.faint)
                    .child(label("hardware.deviceDetail.loading"))
                    .into_any_element(),
                Some(details) => match details.power.can_wake {
                    Some(can_wake) => {
                        let mut rows = vec![
                            info_row(
                                label("hardware.deviceDetail.canWake"),
                                if can_wake {
                                    label("hardware.deviceDetail.yes")
                                } else {
                                    label("hardware.deviceDetail.no")
                                },
                                &p,
                            ),
                            info_row(
                                label("hardware.deviceDetail.wakeArmed"),
                                match details.power.wake_armed {
                                    Some(true) => label("hardware.deviceDetail.yes"),
                                    Some(false) => label("hardware.deviceDetail.no"),
                                    None => "—".into(),
                                },
                                &p,
                            ),
                        ];
                        if can_wake {
                            let armed = details.power.wake_armed == Some(true);
                            let wake_action = PendingDeviceAction {
                                kind: if armed {
                                    DeviceActionKind::WakeDisable
                                } else {
                                    DeviceActionKind::WakeEnable
                                },
                                instance_id: node.id.clone(),
                                name: node.name.clone(),
                                critical: false,
                                delete_driver: false,
                                inf_path: String::new(),
                            };
                            rows.push(
                                self.btn_small(
                                    "hardware-device-wake-toggle",
                                    label(if armed {
                                        "hardware.deviceActions.disableWake"
                                    } else {
                                        "hardware.deviceActions.enableWake"
                                    }),
                                    None,
                                    Tone::Plain,
                                )
                                .when(is_test, |button| {
                                    button.child(crate::frontend::layout::anchor_probe(
                                        "hardware-device-wake-toggle",
                                        anchors.clone(),
                                    ))
                                })
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.hardware.devices.pending_action =
                                        Some(wake_action.clone());
                                    this.hardware.devices.action_feedback = None;
                                    cx.notify();
                                }))
                                .into_any_element(),
                            );
                        }
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(5.))
                            .children(rows)
                            .into_any_element()
                    }
                    None => div()
                        .text_size(theme::font(11.))
                        .text_color(p.faint)
                        .child(label("hardware.deviceDetail.noPower"))
                        .into_any_element(),
                },
            },
        };
        let disabled = state == DeviceState::Disabled;
        let critical = is_critical_class(&node.class_key);
        let node_id = node.id.clone();
        let node_name = node.name.clone();
        let busy = self.hardware.devices.in_flight.is_some();
        // The action bar sits at the bottom of the details pane: uninstall on
        // the left, disable (or enable) on the right.
        let mut actions = div()
            .w_full()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(6.));
        if busy {
            actions = actions.child(
                div()
                    .ml_auto()
                    .text_size(theme::font(10.5))
                    .text_color(p.faint)
                    .child(label("hardware.deviceActions.working")),
            );
        } else {
            let toggle_action = PendingDeviceAction {
                kind: if disabled {
                    DeviceActionKind::Enable
                } else {
                    DeviceActionKind::Disable
                },
                instance_id: node_id.clone(),
                name: node_name.clone(),
                critical,
                delete_driver: false,
                inf_path: String::new(),
            };
            let remove_action = PendingDeviceAction {
                kind: DeviceActionKind::Remove,
                instance_id: node_id.clone(),
                name: node_name.clone(),
                critical,
                delete_driver: false,
                inf_path: String::new(),
            };
            actions = actions
                .child(
                    self.btn_small(
                        "hardware-device-remove",
                        label("hardware.deviceActions.remove"),
                        Some("TrashIcon"),
                        Tone::Danger,
                    )
                    .when(is_test, |button| {
                        button.child(crate::frontend::layout::anchor_probe(
                            "hardware-device-remove",
                            anchors.clone(),
                        ))
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.hardware.devices.pending_action = Some(remove_action.clone());
                        this.hardware.devices.action_feedback = None;
                        cx.notify();
                    })),
                )
                .child(
                    self.btn_small(
                        "hardware-device-toggle-state",
                        label(if disabled {
                            "hardware.deviceActions.enable"
                        } else {
                            "hardware.deviceActions.disable"
                        }),
                        Some(if disabled { "PowerIcon" } else { "DisableIcon" }),
                        if disabled { Tone::Plain } else { Tone::Danger },
                    )
                    .when(is_test, |button| {
                        button.child(crate::frontend::layout::anchor_probe(
                            "hardware-device-toggle-state",
                            anchors.clone(),
                        ))
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.hardware.devices.pending_action = Some(toggle_action.clone());
                        this.hardware.devices.action_feedback = None;
                        cx.notify();
                    })),
                );
        }
        let confirm = self.hardware.devices.pending_action.clone().map(|action| {
            let text = confirm_prompt(&action);
            let warning_key = confirm_warning_key(action.kind);
            let mut boxed = div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .p(px(6.))
                .rounded(px(4.))
                .border_1()
                .border_color(p.io.opacity(0.6))
                .bg(p.tip)
                .child(
                    div()
                        .text_size(theme::font(10.5))
                        .text_color(p.ink)
                        .child(text),
                )
                .child(
                    div()
                        .text_size(theme::font(10.))
                        .text_color(p.faint)
                        .child(label(warning_key)),
                )
                .when(action.critical, |confirm| {
                    confirm.child(
                        div()
                            .text_size(theme::font(10.))
                            .text_color(p.danger)
                            .child(label("hardware.deviceActions.criticalWarning")),
                    )
                });
            if action.kind == DeviceActionKind::Remove {
                let checked = action.delete_driver;
                let check_mark = div()
                    .w(px(12.))
                    .h(px(12.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(3.))
                    .border_1()
                    .border_color(if checked { p.accent } else { p.stroke })
                    .when(checked, |mark| {
                        mark.child(icon("CheckIcon", p.accent).size(px(10.)))
                    })
                    .into_any_element();
                boxed = boxed.child(
                    div()
                        .id("hardware-device-delete-driver-row")
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(6.))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                if let Some(pending) = this.hardware.devices.pending_action.as_mut()
                                {
                                    pending.delete_driver = !pending.delete_driver;
                                }
                                cx.notify();
                            }),
                        )
                        .child(check_mark)
                        .child(
                            div()
                                .text_size(theme::font(10.5))
                                .text_color(p.ink)
                                .child(label("hardware.deviceActions.deleteDriver")),
                        )
                        .when(is_test, |row| {
                            row.child(crate::frontend::layout::anchor_probe(
                                "hardware-device-delete-driver",
                                anchors.clone(),
                            ))
                        }),
                );
            }
            let confirm_action = action.clone();
            boxed = boxed.child(
                div()
                    .flex()
                    .flex_row()
                    .gap(px(6.))
                    .child(
                        self.btn_small(
                            "hardware-device-action-confirm",
                            label("hardware.deviceActions.confirm"),
                            Some("CheckIcon"),
                            Tone::Danger,
                        )
                        .when(is_test, |button| {
                            button.child(crate::frontend::layout::anchor_probe(
                                "hardware-device-action-confirm",
                                anchors.clone(),
                            ))
                        })
                        .on_click(cx.listener(
                            move |this, _, window, cx| {
                                this.start_device_action(confirm_action.clone(), window, cx);
                            },
                        )),
                    )
                    .child(
                        self.btn_small(
                            "hardware-device-action-cancel",
                            label("hardware.deviceActions.cancel"),
                            None,
                            Tone::Plain,
                        )
                        .when(is_test, |button| {
                            button.child(crate::frontend::layout::anchor_probe(
                                "hardware-device-action-cancel",
                                anchors.clone(),
                            ))
                        })
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.hardware.devices.pending_action = None;
                            cx.notify();
                        })),
                    ),
            );
            boxed.into_any_element()
        });
        let feedback = self
            .hardware
            .devices
            .action_feedback
            .as_ref()
            .map(|feedback| {
                let color = if !feedback.ok {
                    p.danger
                } else if feedback.reboot_required {
                    p.io
                } else {
                    p.network
                };
                let mut boxed = div().flex().flex_col().gap(px(4.)).child(
                    div()
                        .text_size(theme::font(10.5))
                        .text_color(color)
                        .child(action_feedback_text(feedback)),
                );
                // A rights or service-version failure offers the action that
                // resolves it: the live run only, as fixtures carry no service.
                if let Some(guide) = feedback.guide
                    && self.options.fixture.is_none()
                {
                    use argus_service::{ManageServiceAction, ServiceState};
                    let target = match guide {
                        DeviceGuide::Update => Some((
                            Some(ManageServiceAction::Update),
                            "hardware.deviceActions.updateService",
                        )),
                        DeviceGuide::Resolve if !self.privileged() => {
                            match self.held.privilege.get() {
                                Some(status) => Some(match status.state {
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
                                }),
                                None => {
                                    Some((None, "hardware.deviceActions.openPrivilegeSettings"))
                                }
                            }
                        }
                        DeviceGuide::Resolve => None,
                    };
                    if let Some((service_action, key)) = target {
                        let button = match service_action {
                            Some(action) => self
                                .btn_small(
                                    "hardware-device-privilege-fix",
                                    label(key),
                                    None,
                                    Tone::Plain,
                                )
                                .when(is_test, |button| {
                                    button.child(crate::frontend::layout::anchor_probe(
                                        "hardware-device-privilege-fix",
                                        anchors.clone(),
                                    ))
                                })
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.manage_service(action, window, cx);
                                })),
                            None => self
                                .btn_small(
                                    "hardware-device-open-settings",
                                    label(key),
                                    None,
                                    Tone::Plain,
                                )
                                .when(is_test, |button| {
                                    button.child(crate::frontend::layout::anchor_probe(
                                        "hardware-device-open-settings",
                                        anchors.clone(),
                                    ))
                                })
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.act(
                                        crate::frontend::FrontendAction::Page(
                                            crate::frontend::Page::Settings,
                                        ),
                                        window,
                                        cx,
                                    );
                                })),
                        };
                        boxed = boxed.child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(6.))
                                .child(button),
                        );
                    }
                }
                boxed.into_any_element()
            });
        // Standard rights with no connected service: the actions below will
        // ask for rights, so the pane says so before they are tried.
        let elevation_hint = (!self.privileged() && self.options.fixture.is_none()).then(|| {
            div()
                .text_size(theme::font(10.))
                .text_color(p.faint)
                .child(label("hardware.deviceActions.needsElevation"))
                .into_any_element()
        });
        let content = div()
            .id("hardware-device-detail-scroll")
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_y_scroll()
            .p(px(10.))
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(header)
            .when_some(elevation_hint, |pane, hint| pane.child(hint))
            .child(tabs)
            .child(body);
        let footer = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(6.))
            .px(px(10.))
            .pt(px(6.))
            .pb(px(10.))
            .border_t_1()
            .border_color(p.stroke)
            .when_some(confirm, |footer, confirm| footer.child(confirm))
            .when_some(feedback, |footer, feedback| footer.child(feedback))
            .child(actions);
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(content)
            .child(footer)
            .into_any_element()
    }

    /// The device manager section's body: toolbar, tree and details pane.
    pub(super) fn hardware_devices_body(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.nav.palette;
        let anchors = self.nav.anchors.clone();
        let is_test = self.options.test;
        self.sync_device_action(window, cx);
        let view = self.hardware.devices.view;
        let include_hidden = self.hardware.devices.include_hidden;
        let search_input = self.inline_input("hardwareDeviceSearch", "", |_, _, _| {}, window, cx);
        let controls = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap(px(6.))
            .child(
                div()
                    .w(px(160.))
                    .when(is_test, |field| {
                        field.child(crate::frontend::layout::anchor_probe(
                            "hardware-device-search",
                            anchors.clone(),
                        ))
                    })
                    .child(self.text_field_small(
                        &search_input,
                        widgets::input(&search_input),
                        label("hardware.devices.search").into(),
                        true,
                        window,
                        cx,
                    )),
            )
            .child(
                self.btn_small(
                    "hardware-device-view-class",
                    label("hardware.devices.byClass"),
                    Some("TreeIcon"),
                    if view == DeviceView::ByClass {
                        Tone::Accent
                    } else {
                        Tone::Ghost
                    },
                )
                .when(is_test, |button| {
                    button.child(crate::frontend::layout::anchor_probe(
                        "hardware-device-view-class",
                        anchors.clone(),
                    ))
                })
                .on_click(cx.listener(|this, _, _, cx| {
                    this.hardware.devices.view = DeviceView::ByClass;
                    cx.notify();
                })),
            )
            .child(
                self.btn_small(
                    "hardware-device-view-connection",
                    label("hardware.devices.byConnection"),
                    Some("LayersIcon"),
                    if view == DeviceView::ByConnection {
                        Tone::Accent
                    } else {
                        Tone::Ghost
                    },
                )
                .when(is_test, |button| {
                    button.child(crate::frontend::layout::anchor_probe(
                        "hardware-device-view-connection",
                        anchors.clone(),
                    ))
                })
                .on_click(cx.listener(|this, _, _, cx| {
                    this.hardware.devices.view = DeviceView::ByConnection;
                    cx.notify();
                })),
            )
            .child(
                self.btn_small(
                    "hardware-device-show-hidden",
                    label("hardware.devices.showHidden"),
                    Some(if include_hidden {
                        "EyeIcon"
                    } else {
                        "EyeOffIcon"
                    }),
                    if include_hidden {
                        Tone::Accent
                    } else {
                        Tone::Ghost
                    },
                )
                .when(is_test, |button| {
                    button.child(crate::frontend::layout::anchor_probe(
                        "hardware-device-show-hidden",
                        anchors.clone(),
                    ))
                })
                .on_click(cx.listener(|this, _, window, cx| {
                    this.hardware.devices.include_hidden = !this.hardware.devices.include_hidden;
                    this.request_devices(window, cx);
                    cx.notify();
                })),
            )
            .child(
                self.btn_small(
                    "hardware-device-refresh",
                    label("hardware.devices.refresh"),
                    Some("RefreshIcon"),
                    Tone::Plain,
                )
                .when(is_test, |button| {
                    button.child(crate::frontend::layout::anchor_probe(
                        "hardware-device-refresh",
                        anchors.clone(),
                    ))
                })
                .on_click(cx.listener(|this, _, window, cx| {
                    this.request_devices(window, cx);
                    cx.notify();
                })),
            )
            .child(
                self.btn_small(
                    "hardware-device-rescan",
                    label("hardware.deviceActions.rescan"),
                    Some("SearchIcon"),
                    Tone::Plain,
                )
                .when(is_test, |button| {
                    button.child(crate::frontend::layout::anchor_probe(
                        "hardware-device-rescan",
                        anchors.clone(),
                    ))
                })
                .on_click(cx.listener(|this, _, window, cx| {
                    let action = PendingDeviceAction {
                        kind: DeviceActionKind::Rescan,
                        instance_id: String::new(),
                        name: String::new(),
                        critical: false,
                        delete_driver: false,
                        inf_path: String::new(),
                    };
                    this.start_device_action(action, window, cx);
                })),
            )
            .child(
                self.btn_small(
                    "hardware-driver-manager",
                    label("hardware.drivers.manage"),
                    None,
                    if self.hardware.devices.drivers_open {
                        Tone::Accent
                    } else {
                        Tone::Plain
                    },
                )
                .when(is_test, |button| {
                    button.child(crate::frontend::layout::anchor_probe(
                        "hardware-driver-manager",
                        anchors.clone(),
                    ))
                })
                .on_click(cx.listener(|this, _, window, cx| {
                    this.toggle_driver_manager(window, cx);
                })),
            );
        let driver_panel = self
            .hardware
            .devices
            .drivers_open
            .then(|| self.driver_panel(window, cx));

        let query = search_input.read(cx).value().trim().to_lowercase();
        self.hardware.devices.query = query.clone();
        let tree = self.held.devices.get().cloned();
        let visible_count = tree.as_ref().map_or(0, |tree| {
            tree.devices
                .iter()
                .filter(|node| (include_hidden || node.present) && matches_query(node, &query))
                .count()
        });
        let tree_area: AnyElement = match &tree {
            None => div()
                .w_full()
                .flex()
                .items_center()
                .justify_center()
                .h(px(220.))
                .text_size(theme::font(11.))
                .text_color(p.faint)
                .child(label("hardware.devices.loading"))
                .into_any_element(),
            Some(tree) => {
                let filtered: Vec<&DeviceNode> = tree
                    .devices
                    .iter()
                    .filter(|node| (include_hidden || node.present) && matches_query(node, &query))
                    .collect();
                if filtered.is_empty() {
                    div()
                        .w_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .h(px(220.))
                        .text_size(theme::font(11.))
                        .text_color(p.faint)
                        .child(label("hardware.devices.empty"))
                        .into_any_element()
                } else {
                    let rows = self.device_tree_rows(&filtered, cx);
                    div()
                        .id("hardware-device-tree")
                        .w_full()
                        .h(px(420.))
                        .overflow_y_scroll()
                        .track_scroll(&self.hardware.devices.tree_scroll)
                        .flex()
                        .flex_col()
                        .gap(px(1.))
                        .children(rows)
                        .into_any_element()
                }
            }
        };
        let selected_node = tree.as_ref().and_then(|tree| {
            tree.devices
                .iter()
                .find(|node| Some(node.id.as_str()) == self.hardware.devices.selected.as_deref())
        });
        let detail = self.device_detail_pane(selected_node, cx);
        let detail_width = self.hardware.devices.detail_width;
        // The handle between the device tree and the details pane, dragged
        // left or right to resize the details column.
        let device_splitter = {
            let focus = window
                .use_keyed_state("hardware-device-splitter-focus", cx, |_, cx| {
                    cx.focus_handle().tab_stop(true)
                })
                .read(cx)
                .clone();
            let dragging = self
                .nav
                .drag
                .as_ref()
                .is_some_and(|(kind, _, _)| kind == "device-detail");
            let shown = dragging || focus.is_focused(window);
            let line = div()
                .absolute()
                .top_0()
                .bottom_0()
                .left(relative(0.5))
                .ml(px(-1.))
                .w(px(2.))
                .rounded(px(1.))
                .bg(p.accent)
                .opacity(if shown { 1. } else { 0. })
                .when(!shown, move |line| {
                    line.group_hover("hardware-device-splitter", move |style| style.opacity(1.))
                });
            let grip = div()
                .absolute()
                .top(relative(0.5))
                .mt(px(-HW_GRIP_HEIGHT / 2.))
                .left(relative(0.5))
                .ml(px(-HW_GRIP_WIDTH / 2.))
                .w(px(HW_GRIP_WIDTH))
                .h(px(HW_GRIP_HEIGHT))
                .rounded(px(1.))
                .bg(p.stroke)
                .opacity(if shown { 1. } else { 0.8 })
                .when(!shown, move |grip| {
                    grip.group_hover("hardware-device-splitter", move |style| style.opacity(1.))
                });
            div()
                .id("hardware-device-splitter")
                .group("hardware-device-splitter")
                .relative()
                .w(px(10.))
                .h(px(420.))
                .flex_shrink_0()
                .cursor_col_resize()
                .track_focus(&focus)
                .role(Role::Splitter)
                .aria_label(label("hardware.devices.resize"))
                .when(is_test, |splitter| {
                    splitter.child(crate::frontend::layout::anchor_probe(
                        "hardware-device-splitter",
                        anchors.clone(),
                    ))
                })
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, event: &MouseDownEvent, _window, cx| {
                        if event.click_count >= 2 {
                            this.hardware.devices.detail_width = DEVICE_DETAIL_DEFAULT;
                            this.prefs.set("deviceDetailWidth", DEVICE_DETAIL_DEFAULT);
                            this.nav.drag = None;
                        } else {
                            this.nav.drag = Some((
                                "device-detail".into(),
                                event.position,
                                this.hardware.devices.detail_width,
                            ));
                        }
                        cx.stop_propagation();
                        cx.notify();
                    }),
                )
                .on_key_down(cx.listener(|this, event: &KeyDownEvent, _window, cx| {
                    // The details pane is right of the handle: moving the
                    // handle left widens it.
                    let width = match mirror::logical_key(event.keystroke.key.as_str()) {
                        "left" => this.hardware.devices.detail_width + KEY_STEP,
                        "right" => this.hardware.devices.detail_width - KEY_STEP,
                        "home" => DEVICE_DETAIL_MIN,
                        "end" => DEVICE_DETAIL_MAX,
                        _ => return,
                    };
                    this.hardware.devices.detail_width = Self::clamp_device_detail_width(width);
                    this.prefs
                        .set("deviceDetailWidth", this.hardware.devices.detail_width);
                    cx.stop_propagation();
                    cx.notify();
                }))
                .child(line)
                .child(grip)
                .into_any_element()
        };

        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(controls)
            .when_some(driver_panel, |body, panel| body.child(panel))
            .when(!query.is_empty(), |body| {
                body.child(
                    div()
                        .text_size(theme::font(10.5))
                        .text_color(p.faint)
                        .child(tr!("hardware.devices.filtered", count = visible_count)),
                )
            })
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_row()
                    .items_stretch()
                    .child(div().flex_1().min_w(px(0.)).child(tree_area))
                    .child(device_splitter)
                    .child(
                        div()
                            .id("hardware-device-detail")
                            .w(px(detail_width))
                            .flex_shrink_0()
                            .h(px(420.))
                            .overflow_hidden()
                            .rounded(px(6.))
                            .bg(p.chart_surface)
                            .border_1()
                            .border_color(p.stroke)
                            .child(detail),
                    ),
            )
            .into_any_element()
    }

    /// The driver manager panel: installed packages, the online search and
    /// the entry points into the system's own driver tools.
    fn driver_panel(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.nav.palette;
        let anchors = self.nav.anchors.clone();
        let is_test = self.options.test;
        let fixture = self.options.fixture.is_some();
        let header = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap(px(6.))
            .child(
                div()
                    .flex_1()
                    .min_w(px(120.))
                    .text_size(theme::font(11.))
                    .font_weight(theme::LABEL_WEIGHT)
                    .text_color(p.ink)
                    .child(label("hardware.drivers.title")),
            )
            .child(
                self.btn_small(
                    "hardware-driver-install",
                    label("hardware.drivers.install"),
                    None,
                    Tone::Plain,
                )
                .when(is_test, |button| {
                    button.child(crate::frontend::layout::anchor_probe(
                        "hardware-driver-install",
                        anchors.clone(),
                    ))
                })
                .on_click(cx.listener(move |this, _, window, cx| {
                    if fixture {
                        this.driver_inf_picked("C:\\Drivers\\contoso-test.inf".into());
                        cx.notify();
                    } else {
                        this.request(
                            crate::app_command::AppCommand::PickDriverInf,
                            None,
                            crate::app_command::RequestMeta::default(),
                            window,
                            cx,
                        );
                    }
                })),
            )
            .child(
                self.btn_small(
                    "hardware-driver-search-online",
                    label("hardware.drivers.searchOnline"),
                    None,
                    Tone::Plain,
                )
                .when(is_test, |button| {
                    button.child(crate::frontend::layout::anchor_probe(
                        "hardware-driver-search-online",
                        anchors.clone(),
                    ))
                })
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.hardware.devices.updates_requested = true;
                    if !fixture {
                        this.held.driver_updates = Heard::NotYet;
                        this.request(
                            crate::app_command::AppCommand::SearchDriverUpdates,
                            Some(Answer::DriverUpdates),
                            crate::app_command::RequestMeta::default(),
                            window,
                            cx,
                        );
                    }
                    cx.notify();
                })),
            )
            .child(
                self.btn_small(
                    "hardware-driver-open-devmgmt",
                    label("hardware.drivers.openDeviceManager"),
                    None,
                    Tone::Plain,
                )
                .when(is_test, |button| {
                    button.child(crate::frontend::layout::anchor_probe(
                        "hardware-driver-open-devmgmt",
                        anchors.clone(),
                    ))
                })
                .on_click(cx.listener(move |this, _, window, cx| {
                    if !fixture {
                        this.request(
                            crate::app_command::AppCommand::OpenDeviceManager,
                            None,
                            crate::app_command::RequestMeta::default(),
                            window,
                            cx,
                        );
                    }
                })),
            )
            .child(
                self.btn_small(
                    "hardware-driver-open-legacy",
                    label("hardware.drivers.openLegacyWizard"),
                    None,
                    Tone::Plain,
                )
                .when(is_test, |button| {
                    button.child(crate::frontend::layout::anchor_probe(
                        "hardware-driver-open-legacy",
                        anchors.clone(),
                    ))
                })
                .on_click(cx.listener(move |this, _, window, cx| {
                    if !fixture {
                        this.request(
                            crate::app_command::AppCommand::OpenAddHardwareWizard,
                            None,
                            crate::app_command::RequestMeta::default(),
                            window,
                            cx,
                        );
                    }
                })),
            );
        let packages: AnyElement = match self.held.driver_packages.get() {
            None => div()
                .text_size(theme::font(10.5))
                .text_color(p.faint)
                .child(label("hardware.drivers.loading"))
                .into_any_element(),
            Some(list) if list.is_empty() => div()
                .text_size(theme::font(10.5))
                .text_color(p.faint)
                .child(label("hardware.drivers.empty"))
                .into_any_element(),
            Some(list) => {
                let rows: Vec<AnyElement> = list
                    .iter()
                    .map(|package| {
                        let signer = if package.signer.is_empty() {
                            label("hardware.drivers.unsigned")
                        } else {
                            package.signer.clone()
                        };
                        let title =
                            format!("{} · {}", package.inf_name, format_size(package.size_bytes));
                        let meta = format!(
                            "{} · {} · {} · {} · {}",
                            package.provider, package.class, package.version, package.date, signer
                        );
                        info_row(title, meta, &p)
                    })
                    .collect();
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .children(rows)
                    .into_any_element()
            }
        };
        let updates: Option<AnyElement> = self.hardware.devices.updates_requested.then(|| {
            if self.awaits(&Answer::DriverUpdates) {
                return div()
                    .text_size(theme::font(10.5))
                    .text_color(p.faint)
                    .child(label("hardware.drivers.searching"))
                    .into_any_element();
            }
            let Some(search) = self.held.driver_updates.get() else {
                return div()
                    .text_size(theme::font(10.5))
                    .text_color(p.faint)
                    .child(label("hardware.drivers.searching"))
                    .into_any_element();
            };
            if search.unavailable {
                return div()
                    .text_size(theme::font(10.5))
                    .text_color(p.faint)
                    .child(label("hardware.drivers.unavailable"))
                    .into_any_element();
            }
            if search.updates.is_empty() {
                return div()
                    .text_size(theme::font(10.5))
                    .text_color(p.faint)
                    .child(label("hardware.drivers.noUpdates"))
                    .into_any_element();
            }
            let rows: Vec<AnyElement> = search
                .updates
                .iter()
                .map(|update| info_row(update.title.clone(), update.description.clone(), &p))
                .collect();
            div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .children(rows)
                .into_any_element()
        });
        div()
            .id("hardware-driver-panel")
            .w_full()
            .flex()
            .flex_col()
            .gap(px(6.))
            .p(px(8.))
            .rounded(px(6.))
            .bg(p.chart_surface)
            .border_1()
            .border_color(p.stroke)
            .when(is_test, |panel| {
                panel.child(crate::frontend::layout::anchor_probe(
                    "hardware-driver-panel",
                    anchors.clone(),
                ))
            })
            .child(header)
            .child(packages)
            .when_some(updates, |panel, body| panel.child(body))
            .into_any_element()
    }
}
