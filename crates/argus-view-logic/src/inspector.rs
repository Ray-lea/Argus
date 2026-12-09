//! Text projection shared by virtualized inspection rows and clipboard output.
use argus_core::inspector::{Entry, Kind};

pub fn headings(kind: Kind) -> &'static [&'static str] {
    match kind {
        Kind::Handles => &[
            "details.inspector.value",
            "details.inspector.type",
            "details.inspector.name",
            "details.inspector.access",
        ],
        Kind::Modules => &[
            "details.inspector.address",
            "details.inspector.size",
            "details.inspector.path",
        ],
        Kind::Threads => &[
            "details.inspector.tid",
            "details.inspector.address",
            "details.inspector.priority",
            "details.inspector.state",
            "details.inspector.wait",
            "details.inspector.cpu",
            "details.inspector.switches",
        ],
    }
}

pub fn cells(entry: &Entry) -> Vec<String> {
    let missing = || "—".to_owned();
    match entry {
        Entry::Handle {
            value,
            object_type,
            name,
            access,
        } => vec![
            format!("0x{value:X}"),
            object_type.clone().unwrap_or_else(missing),
            name.clone().unwrap_or_else(missing),
            format!("0x{access:X}"),
        ],
        Entry::Module { base, size, path } => vec![
            format!("0x{base:X}"),
            size.map(|n| n.to_string()).unwrap_or_else(missing),
            path.clone().unwrap_or_else(missing),
        ],
        Entry::Thread {
            tid,
            start,
            priority,
            state,
            wait_reason,
            cpu_ms,
            switches,
        } => vec![
            tid.to_string(),
            format!("0x{start:X}"),
            priority.to_string(),
            state.to_string(),
            wait_reason.to_string(),
            cpu_ms.to_string(),
            switches.to_string(),
        ],
    }
}
