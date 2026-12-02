use argus_core::monitors::{
    DeskGrouping, DeskLayout, DeskStyle, DesktopMonitor, MONITOR_OPACITIES, Metric, Reading,
    TaskbarMonitor, TaskbarPlace, TaskbarSize, TaskbarStyle,
};
use serde::{Deserialize, Serialize};

/// Kept in the order given, each entry at most once.
fn distinct<T: PartialEq>(items: Vec<T>) -> Vec<T> {
    let mut kept = Vec::with_capacity(items.len());
    for item in items {
        if !kept.contains(&item) {
            kept.push(item);
        }
    }
    kept
}

/// Partial update to [`DesktopMonitor`].
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct DesktopMonitorPatch {
    pub enabled: Option<bool>,
    pub metrics: Option<Vec<Reading>>,
    pub order: Option<Vec<Metric>>,
    pub layout: Option<DeskLayout>,
    pub style: Option<DeskStyle>,
    pub grouping: Option<DeskGrouping>,
    pub topmost: Option<bool>,
    pub locked: Option<bool>,
    pub click_through: Option<bool>,
    pub opacity: Option<u8>,
    pub position: Option<[i32; 2]>,
}

impl DesktopMonitorPatch {
    pub fn valid(&self) -> bool {
        self.opacity
            .is_none_or(|value| MONITOR_OPACITIES.contains(&value))
    }

    pub fn merge(&mut self, newer: Self) {
        if newer.enabled.is_some() {
            self.enabled = newer.enabled;
        }
        if newer.metrics.is_some() {
            self.metrics = newer.metrics;
        }
        if newer.order.is_some() {
            self.order = newer.order;
        }
        if newer.layout.is_some() {
            self.layout = newer.layout;
        }
        if newer.style.is_some() {
            self.style = newer.style;
        }
        if newer.grouping.is_some() {
            self.grouping = newer.grouping;
        }
        if newer.topmost.is_some() {
            self.topmost = newer.topmost;
        }
        if newer.locked.is_some() {
            self.locked = newer.locked;
        }
        if newer.click_through.is_some() {
            self.click_through = newer.click_through;
        }
        if newer.opacity.is_some() {
            self.opacity = newer.opacity;
        }
        if newer.position.is_some() {
            self.position = newer.position;
        }
    }

    pub fn apply(self, monitor: &mut DesktopMonitor) {
        if let Some(enabled) = self.enabled {
            monitor.enabled = enabled;
        }
        if let Some(metrics) = self.metrics {
            monitor.metrics = distinct(metrics);
        }
        if let Some(order) = self.order {
            monitor.order = distinct(order);
        }
        if let Some(layout) = self.layout {
            monitor.layout = layout;
        }
        if let Some(style) = self.style {
            monitor.style = style;
        }
        if let Some(grouping) = self.grouping {
            monitor.grouping = grouping;
        }
        if let Some(topmost) = self.topmost {
            monitor.topmost = topmost;
        }
        if let Some(locked) = self.locked {
            monitor.locked = locked;
        }
        if let Some(click_through) = self.click_through {
            monitor.click_through = click_through;
        }
        if let Some(opacity) = self.opacity {
            monitor.opacity = opacity;
        }
        if let Some(position) = self.position {
            monitor.position = Some(position);
        }
    }
}

/// Partial update to [`TaskbarMonitor`].
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct TaskbarMonitorPatch {
    pub enabled: Option<bool>,
    pub metrics: Option<Vec<Reading>>,
    pub order: Option<Vec<Metric>>,
    pub place: Option<TaskbarPlace>,
    pub style: Option<TaskbarStyle>,
    pub size: Option<TaskbarSize>,
    pub rows: Option<u8>,
    pub colored: Option<bool>,
    pub opacity: Option<u8>,
    pub display: Option<String>,
}

impl TaskbarMonitorPatch {
    pub fn valid(&self) -> bool {
        self.opacity
            .is_none_or(|value| MONITOR_OPACITIES.contains(&value))
    }

    pub fn merge(&mut self, newer: Self) {
        if newer.enabled.is_some() {
            self.enabled = newer.enabled;
        }
        if newer.metrics.is_some() {
            self.metrics = newer.metrics;
        }
        if newer.order.is_some() {
            self.order = newer.order;
        }
        if newer.place.is_some() {
            self.place = newer.place;
        }
        if newer.style.is_some() {
            self.style = newer.style;
        }
        if newer.size.is_some() {
            self.size = newer.size;
        }
        if newer.rows.is_some() {
            self.rows = newer.rows;
        }
        if newer.colored.is_some() {
            self.colored = newer.colored;
        }
        if newer.opacity.is_some() {
            self.opacity = newer.opacity;
        }
        if newer.display.is_some() {
            self.display = newer.display;
        }
    }

    pub fn apply(self, monitor: &mut TaskbarMonitor) {
        if let Some(enabled) = self.enabled {
            monitor.enabled = enabled;
        }
        if let Some(metrics) = self.metrics {
            monitor.metrics = distinct(metrics);
        }
        if let Some(order) = self.order {
            monitor.order = distinct(order);
        }
        if let Some(place) = self.place {
            monitor.place = place;
        }
        if let Some(style) = self.style {
            monitor.style = style;
        }
        if let Some(size) = self.size {
            monitor.size = size;
        }
        if let Some(rows) = self.rows {
            monitor.rows = rows.clamp(1, 2);
        }
        if let Some(colored) = self.colored {
            monitor.colored = colored;
        }
        if let Some(opacity) = self.opacity {
            monitor.opacity = opacity;
        }
        if let Some(display) = self.display {
            monitor.display = display;
        }
    }
}
