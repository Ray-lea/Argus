//! The interface's logic that needs no GPUI: process rows and their grouping,
//! the process columns, display filtering, picking several rows, the
//! preference store, regional formats, sort keys, the history page's series,
//! the desktop monitor's blocks, the taskbar monitor's layout and where an
//! update is announced.
//!
//! It lives outside the interface crate (`argus`, `src-gpui`) so that a
//! change here, and its tests, compile in seconds instead of rebuilding the
//! whole interface. For some of the modules the interface has one of the same
//! name that only re-exports the items (`src-gpui/src/frontend/model.rs`), so
//! that its callers name them as before; the others are named here directly.
//! Nothing here may depend on GPUI; what needs it stays in the interface.

pub mod catalog;
pub mod collation;
pub mod columns;
pub mod cores;
pub mod desk_blocks;
pub mod desk_spacing;
pub mod disk_health_sheet;
pub mod featured;
pub mod fonts;
pub mod gpu_usage;
pub mod hardware_report;
pub mod heat;
pub mod held_order;
pub mod history_presets;
pub mod history_series;
pub mod inspector;
pub mod model;
pub mod monitor_drop;
pub mod monitor_groups;
pub mod monitor_projection;
pub mod monitor_seams;
pub mod name_marks;
pub mod page;
pub mod plugins;
pub mod prefs;
pub mod process_icon;
pub mod rate_scale;
pub mod reading_card;
pub mod reading_sets;
pub mod regional;
pub mod report_text;
pub mod rules;
pub mod search_filter;
pub mod search_fold;
pub mod section_search;
pub mod selection;
pub mod sensor_gap;
pub mod side_nav;
pub mod signatures;
pub mod startup_place;
pub mod status;
pub mod task_identity;
pub mod taskbar_layout;
pub mod treemap;
pub mod type_ahead;
pub mod units;
pub mod update_notice;
pub mod value_format;
pub mod views;
pub mod visibility;
pub mod vitals;

#[cfg(test)]
mod fuzz;
