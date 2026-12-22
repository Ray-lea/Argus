//! The interface's logic that needs no GPUI: process rows and their grouping,
//! the process columns, display filtering, picking several rows, the
//! preference store, regional formats, sort keys, the history page's series,
//! the taskbar monitor's layout and where an update is announced.
//!
//! It lives outside the interface crate (`argus`, `src-gpui`) so that a
//! change here, and its tests, compile in seconds instead of rebuilding the
//! whole interface. The interface keeps each module at its old path as a
//! re-export (`src-gpui/src/frontend/model.rs` and so on), so its callers
//! name the items as before. Nothing here may depend on GPUI; what needs it
//! stays in the interface.

pub mod catalog;
pub mod collation;
pub mod columns;
pub mod disk_health_sheet;
pub mod featured;
pub mod fonts;
pub mod gpu_usage;
pub mod hardware_audit;
pub mod hardware_check;
pub mod hardware_diag;
pub mod hardware_scene;
pub mod heat;
pub mod history_series;
pub mod inspector;
pub mod model;
pub mod monitor_projection;
pub mod name_marks;
pub mod network_topology;
pub mod page;
pub mod prefs;
pub mod rate_scale;
pub mod reading_card;
pub mod regional;
pub mod search_fold;
pub mod section_search;
pub mod selection;
pub mod sensor_gap;
pub mod signatures;
pub mod task_charts;
pub mod task_order;
pub mod task_timeline;
pub mod taskbar_layout;
pub mod treemap;
pub mod type_ahead;
pub mod units;
pub mod update_notice;
pub mod value_format;
pub mod views;
pub mod visibility;
