//! The hardware center's self-check: a fixed catalog of checks, pure rules
//! over plain inputs, and a report with localized detail keys and sanitized
//! text/JSON exports. Nothing here depends on GPUI or the Windows API.
pub mod catalog;
pub mod inputs;
pub mod report;
pub mod rules;

pub use catalog::{CHECK_DEFS, CheckDef, CheckGroup, def};
pub use inputs::{
    CheckInputs, CleanupCheckInput, CpuCheckInput, DeviceCheckInput, DiskCheckInput, GpuCheckInput,
    MemoryCheckInput, NicCheckInput, SensorCheckInput, ServiceCheckInput, StartupCheckInput,
    StartupEntryFacts, VolumeSpace,
};
pub use report::{CheckCounts, CheckItem, CheckReport, CheckStatus, pending_report};
pub use rules::{evaluate, run};
