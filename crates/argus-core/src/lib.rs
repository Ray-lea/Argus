//! Argus core: system data collection and process control for Windows.
//!
//! This crate is deliberately UI-agnostic. Everything here can later move into
//! a privileged service process and be driven over IPC without changes to the
//! data model.

pub mod actions;
pub mod app_windows;
pub mod collector;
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
pub mod handles;
pub mod hardware;
pub mod history;
pub mod i18n;
pub mod identity;
pub mod leaks;
#[cfg(target_os = "macos")]
pub mod mac;
#[cfg(target_os = "macos")]
pub mod mac_proc;
pub mod meta;
pub mod monitors;
#[cfg(windows)]
pub mod net_process;
#[cfg(windows)]
mod nt;
pub mod os_message;
#[cfg(windows)]
mod package;
#[cfg(windows)]
mod paths;
#[cfg(windows)]
mod pdh;
pub mod power;
#[cfg(any(windows, target_os = "macos"))]
pub mod privilege;
pub mod process;
pub mod rules;
mod serde_intern;
pub mod services;
pub mod sessions;
pub mod startup;
pub mod system;
pub mod theme;
pub mod units;
#[cfg(windows)]
mod util;
pub mod watch;
mod webview;

#[cfg(windows)]
pub use collector::Collector;
pub use collector::{
    CollectorWith, GpuSource, HardwareSource, ProcessSource, Snapshot, SnapshotBuilder,
    SystemSource,
};
pub use identity::{BirthTime, NtBirthTicks, ProcessBirthMs, UnixBirthMs};
#[cfg(target_os = "macos")]
pub use mac::Collector;
pub use meta::MetaStore;
pub use process::{ExtraCounters, ProcessExtra, ProcessRow};
pub use system::SystemStats;
pub use webview::{WebViewInfo, WebViewRole};
