//! Host/platform ports inverted out of the application layer (`argus-app`).

use std::path::Path;

use argus_core::ProcessBirthMs;
use argus_core::actions::{ActionError, CpuSets, IoPriority, MemoryPriority, Priority};
use argus_core::handles::HandleReport;
use argus_core::services::{ServiceAction, StartType};

use crate::settings::{SelectedAdapter, Settings, TaskbarMonitor, Theme};

/// Visual tone & button layout for modal confirmation dialogs requested by
/// pre-window application flows (such as installer preflight prompts).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PromptKind {
    YesNoWarningDefaultNo,
    RetryCancelWarning,
}

/// Port for showing synchronous modal confirmation prompts on a host window.
pub trait DialogPromptPort {
    /// Returns `true` when the positive/affirmative button (`Yes` / `Retry`) was selected.
    fn confirm(&self, owner_window: usize, title: &str, message: &str, kind: PromptKind) -> bool;
}

/// Port for applying renderer graphics configuration and enumerating adapters.
pub trait GraphicsPort: Send + Sync {
    fn apply(&self, settings: &Settings);
    fn list_adapters(&self, refresh: bool) -> Vec<SelectedAdapter>;
}

/// Port for desktop shell integration, URL/folder opening, file dialogs, and
/// main-window/tray visual synchronization.
pub trait ShellPort: Send + Sync {
    fn open_url(&self, url: &str) -> Result<(), String>;
    fn open_folder(&self, dir: &Path) -> Result<(), String>;
    fn reveal_in_explorer(&self, path: &str) -> Result<(), String>;
    fn open_services_console(&self) -> Result<(), String>;
    fn pick_path(&self, folder: bool, task: Option<bool>) -> Option<String>;
    fn apply_language(&self);
    fn apply_theme(&self, theme: Theme);
    fn apply_tray(&self, settings: &Settings);
    fn apply_taskbar_monitor(&self, monitor: &TaskbarMonitor);
    fn show_main(&self);
    fn quit(&self);
    fn windows_system_pointer_ignored(&self) -> bool;
}

/// Operations that may be routed to the privileged background service when the
/// current process lacks administrator rights.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PrivilegedOperation {
    Terminate {
        pid: u32,
        create_time: ProcessBirthMs,
    },
    Priority {
        pid: u32,
        create_time: ProcessBirthMs,
        priority: Priority,
    },
    Efficiency {
        pid: u32,
        create_time: ProcessBirthMs,
        on: bool,
    },
    IoPriority {
        pid: u32,
        create_time: ProcessBirthMs,
        priority: IoPriority,
    },
    MemoryPriority {
        pid: u32,
        create_time: ProcessBirthMs,
        priority: MemoryPriority,
    },
    CpuSets {
        pid: u32,
        create_time: ProcessBirthMs,
        sets: CpuSets,
    },
    Suspend {
        pid: u32,
        create_time: ProcessBirthMs,
        suspend: bool,
    },
    ControlService {
        name: String,
        action: ServiceAction,
    },
    ServiceStartType {
        name: String,
        start_type: StartType,
    },
    DeleteService {
        name: String,
    },
    ServiceStartTypeRegistry {
        name: String,
        start_type: StartType,
    },
    CloseConnection {
        local_address: String,
        local_port: u16,
        remote_address: String,
        remote_port: u16,
    },
    SetDeviceState {
        instance_id: String,
        enable: bool,
    },
    RemoveDevice {
        instance_id: String,
        delete_driver: bool,
    },
    RescanDevices {
        synchronous: bool,
    },
    InstallDriver {
        inf_path: String,
    },
    RollbackDriver {
        instance_id: String,
    },
    SetWakeArmed {
        instance_id: String,
        enable: bool,
    },
}

/// Reply returned by a privileged service execution.
#[derive(Debug, Clone)]
pub enum PrivilegedReply {
    Done,
    Priority(Priority),
    #[cfg(windows)]
    DeviceOp(argus_service::DeviceOpOutcome),
    Error(ActionError),
}

/// Why the kernel sensors could not be prepared.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KernelSensorError {
    pub message: String,
    /// Setup stopped for a Windows restart. Only explicit user action can resume it.
    pub reboot_required: bool,
    /// Other software registered the shared driver outside its official
    /// folders: asked first, the official setup may replace it.
    pub replaceable: bool,
    /// The name the interface gives the guide's section that tells how to
    /// resolve the error, where there is one.
    pub help: Option<&'static str>,
}

impl From<String> for KernelSensorError {
    fn from(message: String) -> Self {
        Self {
            message,
            reboot_required: false,
            replaceable: false,
            help: None,
        }
    }
}

/// Routing outcome returned by [`PrivilegeRouter::route`].
#[derive(Debug, Clone)]
pub enum PrivilegedRoute {
    Absent,
    Outdated,
    Replied(Box<PrivilegedReply>),
}

/// Port abstracting privilege escalation routing, service identity/driver setup,
/// and privileged handle scans.
pub trait PrivilegeRouter: Send + Sync {
    fn is_own_service(&self, name: &str) -> bool;
    fn validate_operation(&self, op: &PrivilegedOperation) -> Result<(), ActionError>;
    fn route(&self, op: &PrivilegedOperation) -> Result<PrivilegedRoute, String>;
    /// `replace` only after the user agreed to replace what a replaceable
    /// [`KernelSensorError`] reported.
    fn ensure_kernel_sensors_ready(&self, replace: bool) -> Result<(), KernelSensorError>;
    fn kernel_sensors_diagnostic_status(&self) -> String;
    fn find_handle_lockers(&self, paths: Vec<String>) -> HandleReport;
}
