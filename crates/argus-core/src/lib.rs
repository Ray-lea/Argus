//! Argus core: system data collection and process control for Windows.
//!
//! This crate is deliberately UI-agnostic. Everything here can later move into
//! a privileged service process and be driven over IPC without changes to the
//! data model.

#![cfg(windows)]

pub mod actions;
pub mod app_windows;
pub mod collector;
pub mod connections;
mod cpu;
pub mod debugger;
pub mod details;
pub mod diagnostics;
pub mod disk_process;
pub mod dump;
pub mod filelock;
pub mod gpu_process;
pub mod handles;
pub mod hardware;
pub mod history;
pub mod i18n;
pub mod identity;
pub mod leaks;
pub mod meta;
pub mod net_process;
mod nt;
mod package;
mod paths;
mod pdh;
pub mod power;
pub mod privilege;
pub mod process;
pub mod rules;
mod serde_intern;
pub mod services;
pub mod sessions;
pub mod startup;
pub mod system;
pub mod theme;
mod util;
pub mod watch;
mod webview;

pub use collector::{Collector, Snapshot, SnapshotBuilder};
pub use identity::{BirthTime, NtBirthTicks, ProcessBirthMs, UnixBirthMs};
pub use meta::MetaStore;
pub use process::{ExtraCounters, ProcessExtra, ProcessRow};
pub use system::SystemStats;
pub use webview::{WebViewInfo, WebViewRole};
