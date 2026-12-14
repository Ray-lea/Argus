//! Read-only, on-demand process inspection. Native queries run in a disposable
//! helper: resolving a foreign handle's name (or closing it) can block forever.
use crate::{ProcessBirthMs, actions::ActionError};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    #[default]
    Handles,
    Files,
    Modules,
    Threads,
}

impl Kind {
    pub const ALL: [Self; 4] = [Self::Handles, Self::Files, Self::Modules, Self::Threads];
    pub const fn key(self) -> &'static str {
        match self {
            Self::Handles => "handles",
            Self::Files => "files",
            Self::Modules => "modules",
            Self::Threads => "threads",
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct Request {
    pub pid: u32,
    pub create_time: ProcessBirthMs,
    pub kind: Kind,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Entry {
    File {
        value: u64,
        path: Option<String>,
        access: Option<u32>,
    },
    Handle {
        value: u64,
        object_type: Option<String>,
        name: Option<String>,
        access: u32,
    },
    Module {
        base: u64,
        size: Option<u32>,
        path: Option<String>,
    },
    Thread {
        tid: u32,
        start: u64,
        priority: i32,
        state: u32,
        wait_reason: u32,
        cpu_ms: u64,
        switches: u32,
    },
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Report {
    pub request: Request,
    pub entries: Vec<Entry>,
    pub error: Option<ActionError>,
    pub incomplete: bool,
}

#[derive(Debug, Serialize, Deserialize)]
pub enum Event {
    Entry(Entry),
    /// A name query is about to begin. The parent may skip it after a timeout.
    Progress(u64),
    Resolved(Entry),
    Partial,
    Done,
    Error(ActionError),
}

/// Bound output and memory even for a process leaking handles.
pub const MAX_ENTRIES: usize = 20_000;

#[cfg(windows)]
mod native;
#[cfg(windows)]
pub use native::{scan, scan_after};
