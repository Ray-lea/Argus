//! Argus core: system data collection and process control for Windows.
//!
//! This crate is deliberately UI-agnostic. Everything here can later move into
//! a privileged service process and be driven over IPC without changes to the
//! data model.

pub mod actions;
pub mod app_windows;
pub mod artwork;
#[cfg(windows)]
pub(crate) mod bounded_worker;
pub mod collector;
pub mod command_line;
pub mod connections;
#[cfg(windows)]
mod cpu;
mod cycles;
#[cfg(windows)]
pub mod debugger;
pub mod details;
pub mod diagnostics;
#[cfg(windows)]
pub mod disk_process;
#[cfg(windows)]
pub mod dump;
mod error;
pub mod filelock;
pub mod gpu_process;
mod handle_action;
pub mod handle_close;
pub mod handle_rules;
pub mod handles;
pub mod hardware;
pub mod history;
pub mod i18n;
pub mod identity;
pub mod inspector;
pub mod leaks;
pub mod meta;
pub mod monitors;
#[cfg(windows)]
pub mod net_process;
#[cfg(windows)]
mod nt;
pub mod os_message;
#[cfg(windows)]
mod package;
pub mod packed;
#[cfg(windows)]
mod paths;
#[cfg(windows)]
mod pdh;
pub mod power;
#[cfg(windows)]
pub mod privilege;
pub mod process;
pub mod rules;
mod serde_intern;
pub mod services;
pub mod sessions;
pub mod signatures;
#[cfg(windows)]
pub mod standby;
pub mod startup;
pub mod system;
pub mod theme;
pub mod units;
#[cfg(windows)]
mod util;
pub mod watch;
mod webview;
pub mod work_units;

#[cfg(windows)]
pub use collector::Collector;
pub use collector::{
    CollectorWith, GpuSource, HardwareSource, ProcessSource, Snapshot, SnapshotBuilder,
    SystemSource,
};
pub use identity::{BirthTime, NtBirthTicks, ProcessBirthMs, UnixBirthMs};
pub use meta::MetaStore;
pub use process::{ExtraCounters, ProcessExtra, ProcessRow};
pub use signatures::{Signature, SignatureStore};
pub use system::SystemStats;
pub use webview::{WebViewInfo, WebViewRole};
pub use work_units::{SubprocessInfo, SubprocessRole, WorkUnit};
