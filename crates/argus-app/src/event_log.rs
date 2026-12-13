//! The event page's reads of the Application and System event logs.
//!
//! One reader serves the host, so that a read reuses the descriptions the
//! previous read formatted (`argus_core::eventlog::EventReader`).

use argus_core::eventlog::{EventList, EventQuery};

#[cfg(windows)]
static READER: std::sync::LazyLock<std::sync::Mutex<argus_core::eventlog::EventReader>> =
    std::sync::LazyLock::new(Default::default);

/// Both logs' records written within `query`'s window, the newest first.
pub fn list_events(query: EventQuery) -> EventList {
    #[cfg(windows)]
    {
        READER
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .read(query)
    }
    #[cfg(not(windows))]
    {
        // There are no Windows event logs to read: both say so, rather than
        // showing as empty.
        let _ = query;
        EventList {
            unreadable: argus_core::eventlog::EventLog::ALL.to_vec(),
            ..EventList::default()
        }
    }
}
