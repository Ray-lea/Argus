//! Process column catalog and validated preferences
//! (`argus_view_logic::columns`, no GPUI), and the selection dialog.

use super::*;
pub(super) use argus_view_logic::columns::{
    CATEGORIES, DEFINITIONS, Definition, Format, PREFERENCE, Preferences, ProcessColumn,
    ResourceScale, ResourceValues, Sources, byte_count, definition, disk, disk_requests, matching,
    power_label, power_level, shown,
};

mod dialog;
