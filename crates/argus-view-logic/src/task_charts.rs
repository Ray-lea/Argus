//! Configuration for the task timeline's resource charts.
//!
//! The preference stores a complete canonical order and the visible metrics.
//! Missing or newly introduced metrics are appended in their stable order;
//! unknown keys and duplicates never reach the UI.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TaskMetric {
    Cpu,
    Memory,
    Gpu,
    GpuMemory,
    Disk,
    Network,
    CpuPower,
    GpuPower,
    CpuTemperature,
    GpuTemperature,
}

impl TaskMetric {
    pub const ALL: [Self; 10] = [
        Self::Cpu,
        Self::Memory,
        Self::Gpu,
        Self::GpuMemory,
        Self::Disk,
        Self::Network,
        Self::CpuPower,
        Self::GpuPower,
        Self::CpuTemperature,
        Self::GpuTemperature,
    ];

    pub const fn key(self) -> &'static str {
        match self {
            Self::Cpu => "cpu",
            Self::Memory => "memory",
            Self::Gpu => "gpu",
            Self::GpuMemory => "gpuMemory",
            Self::Disk => "disk",
            Self::Network => "network",
            Self::CpuPower => "cpuPower",
            Self::GpuPower => "gpuPower",
            Self::CpuTemperature => "cpuTemperature",
            Self::GpuTemperature => "gpuTemperature",
        }
    }

    pub fn from_key(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|metric| metric.key() == value)
    }

    pub const fn default_shown(self) -> bool {
        matches!(self, Self::Cpu | Self::Memory | Self::Gpu | Self::Network)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct TaskChartPrefs {
    pub order: Vec<TaskMetric>,
    pub shown: Vec<TaskMetric>,
}

impl Default for TaskChartPrefs {
    fn default() -> Self {
        Self {
            order: TaskMetric::ALL.to_vec(),
            shown: default_shown(),
        }
    }
}

impl TaskChartPrefs {
    pub fn normalized(mut self) -> Self {
        self.order = normalize_metrics(self.order, TaskMetric::ALL);
        self.shown = normalize_shown(self.shown);
        self
    }

    pub fn parse(value: Option<&serde_json::Value>) -> Self {
        let Some(value) = value else {
            return Self::default().normalized();
        };
        let keys = |field: &str| {
            value
                .get(field)
                .and_then(|value| value.as_array())
                .map(|items| {
                    items
                        .iter()
                        .filter_map(|item| item.as_str().and_then(TaskMetric::from_key))
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default()
        };
        let has_shown = value.get("shown").is_some();
        let mut prefs = Self {
            order: keys("order"),
            shown: if has_shown {
                normalize_shown(keys("shown"))
            } else {
                Vec::new()
            },
        };
        if !has_shown {
            prefs.shown = default_shown();
        }
        prefs.normalized()
    }

    pub fn visible(&self) -> Vec<TaskMetric> {
        self.order
            .iter()
            .copied()
            .filter(|metric| self.shown.contains(metric))
            .collect()
    }

    pub fn is_shown(&self, metric: TaskMetric) -> bool {
        self.shown.contains(&metric)
    }

    pub fn set_shown(&mut self, metric: TaskMetric, shown: bool) {
        self.shown.retain(|item| *item != metric);
        if shown {
            self.shown.push(metric);
            self.shown = normalize_shown(self.shown.clone());
            // A newly added chart starts on its own row at the bottom rather
            // than jumping to its canonical category position among visible rows.
            self.order.retain(|item| *item != metric);
            self.order.push(metric);
        }
    }

    pub fn move_metric(&mut self, metric: TaskMetric, before: Option<TaskMetric>) {
        self.order.retain(|item| *item != metric);
        let index = before.and_then(|before| self.order.iter().position(|item| *item == before));
        self.order.insert(index.unwrap_or(self.order.len()), metric);
    }

    /// Moves a visible card past the next visible card. Hidden metrics stay in
    /// the canonical order and do not make a button appear to do nothing.
    pub fn move_visible_by(&mut self, metric: TaskMetric, delta: isize) {
        let visible = self.visible();
        let Some(index) = visible.iter().position(|item| *item == metric) else {
            return;
        };
        let target_index = (index as isize + delta).clamp(0, visible.len() as isize - 1);
        if target_index == index as isize {
            return;
        }
        let Some(target) = visible.get(target_index as usize).copied() else {
            return;
        };
        self.order.retain(|item| *item != metric);
        let Some(target_position) = self.order.iter().position(|item| *item == target) else {
            return;
        };
        let insert_at = if delta > 0 {
            target_position + 1
        } else {
            target_position
        };
        self.order.insert(insert_at.min(self.order.len()), metric);
    }
}

fn default_shown() -> Vec<TaskMetric> {
    TaskMetric::ALL
        .into_iter()
        .filter(|metric| metric.default_shown())
        .collect()
}

fn normalize_shown(input: Vec<TaskMetric>) -> Vec<TaskMetric> {
    let mut output = Vec::new();
    for metric in input {
        if TaskMetric::ALL.contains(&metric) && !output.contains(&metric) {
            output.push(metric);
        }
    }
    output
}

fn normalize_metrics(
    input: Vec<TaskMetric>,
    all: [TaskMetric; TaskMetric::ALL.len()],
) -> Vec<TaskMetric> {
    let mut output = Vec::with_capacity(all.len());
    for metric in input.into_iter().chain(all) {
        if all.contains(&metric) && !output.contains(&metric) {
            output.push(metric);
        }
    }
    output
}

/// Interpolates a known value at `at`. Unknown samples break the line instead
/// of being bridged by a fabricated reading.
pub fn value_at(points: &[(i64, Option<f64>)], at_ms: i64) -> Option<f64> {
    let marked = points
        .iter()
        .map(|(at, value)| (*at, *value, false))
        .collect::<Vec<_>>();
    value_at_marked(&marked, at_ms)
}

/// Reads a marked series. `gap_before` on the right endpoint breaks
/// interpolation across an invalid observation interval. Regular decimated
/// points may be far apart and remain connected.
pub fn value_at_marked(points: &[(i64, Option<f64>, bool)], at_ms: i64) -> Option<f64> {
    let right = points.partition_point(|(time, _, _)| *time < at_ms);
    let (left, right) = if right == 0 {
        (0, 1)
    } else if right >= points.len() {
        (
            points.len().saturating_sub(2),
            points.len().saturating_sub(1),
        )
    } else {
        (right - 1, right)
    };
    if at_ms < points.first()?.0 || at_ms > points.last()?.0 {
        return None;
    }
    let (left_at, left_value, _) = points.get(left)?;
    let (right_at, right_value, gap_before) = points.get(right)?;
    if *gap_before {
        return None;
    }
    let left_value = (*left_value)?;
    let right_value = (*right_value)?;
    let span = right_at.saturating_sub(*left_at);
    if span <= 0 {
        return None;
    }
    if at_ms <= *left_at {
        return Some(left_value);
    }
    if at_ms >= *right_at {
        return Some(right_value);
    }
    let fraction = (at_ms.saturating_sub(*left_at)) as f64 / span as f64;
    Some(left_value + (right_value - left_value) * fraction)
}

/// Horizontal placement of a chart's combined two-series readout. It flips to
/// the left of the cursor near the right edge and stays inside the plot.
pub fn readout_left(cursor_x: f32, plot_width: f32, readout_width: f32) -> f32 {
    let margin = 5.;
    let width = plot_width.max(1.);
    let readout_width = readout_width.min((width - 2. * margin).max(0.));
    let preferred = cursor_x + 12.;
    let left = if preferred + readout_width + margin > width {
        cursor_x - 12. - readout_width
    } else {
        preferred
    };
    left.clamp(margin, (width - readout_width - margin).max(margin))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn defaults_are_stable_and_include_new_metrics() {
        let prefs = TaskChartPrefs::default().normalized();
        assert_eq!(prefs.order, TaskMetric::ALL);
        assert_eq!(prefs.visible().len(), 4);
        assert!(prefs.is_shown(TaskMetric::Cpu));
        assert!(!prefs.is_shown(TaskMetric::CpuPower));
    }

    #[test]
    fn saved_order_and_visibility_survive_unknown_and_duplicate_keys() {
        let prefs = TaskChartPrefs::parse(Some(&json!({
            "order": ["network", "unknown", "cpu", "network"],
            "shown": ["network", "network", "disk"]
        })));
        assert_eq!(prefs.order[0], TaskMetric::Network);
        assert_eq!(prefs.order[1], TaskMetric::Cpu);
        assert_eq!(prefs.order.len(), TaskMetric::ALL.len());
        assert_eq!(prefs.shown, vec![TaskMetric::Network, TaskMetric::Disk]);
    }

    #[test]
    fn adding_removing_and_reordering_keep_a_complete_order() {
        let mut prefs = TaskChartPrefs::default().normalized();
        prefs.set_shown(TaskMetric::CpuPower, true);
        assert!(prefs.is_shown(TaskMetric::CpuPower));
        assert_eq!(*prefs.visible().last().unwrap(), TaskMetric::CpuPower);
        prefs.set_shown(TaskMetric::CpuPower, false);
        assert!(!prefs.is_shown(TaskMetric::CpuPower));
        prefs.move_metric(TaskMetric::Gpu, Some(TaskMetric::Cpu));
        assert_eq!(prefs.order[0], TaskMetric::Gpu);
        prefs.move_metric(TaskMetric::GpuPower, None);
        assert_eq!(*prefs.order.last().unwrap(), TaskMetric::GpuPower);

        let mut prefs = TaskChartPrefs::default().normalized();
        prefs.move_visible_by(TaskMetric::Cpu, -1);
        assert_eq!(prefs.order[0], TaskMetric::Cpu);
        prefs.move_visible_by(TaskMetric::Cpu, 1);
        assert_eq!(prefs.visible()[0], TaskMetric::Memory);
        assert_eq!(prefs.visible()[1], TaskMetric::Cpu);
        prefs.set_shown(TaskMetric::Gpu, false);
        prefs.move_visible_by(TaskMetric::Cpu, 1);
        assert_eq!(prefs.visible()[1], TaskMetric::Network);
        assert_eq!(prefs.visible()[2], TaskMetric::Cpu);
    }

    #[test]
    fn interpolation_does_not_cross_unknowns_or_marked_gaps() {
        let points = vec![
            (0, Some(10.)),
            (10_000, Some(20.)),
            (20_000, None),
            (30_000, Some(40.)),
            (100_000, Some(80.)),
        ];
        assert_eq!(value_at(&points, 5_000), Some(15.));
        assert_eq!(value_at(&points, 25_000), None);
        // A long span between regular decimated points is still one segment.
        assert_eq!(value_at(&points, 65_000), Some(60.));
        let marked = vec![(0, Some(10.), false), (100_000, Some(20.), true)];
        assert_eq!(value_at_marked(&marked, 50_000), None);
    }

    #[test]
    fn readout_flips_and_stays_inside_the_plot() {
        assert_eq!(readout_left(100., 500., 140.), 112.);
        assert_eq!(readout_left(470., 500., 140.), 318.);
        assert!(readout_left(490., 500., 400.) >= 5.);
        for width in [180., 280., 520.] {
            for cursor in [0., width / 2., width - 1.] {
                let label_width = 190f32.min(width - 10.);
                let left = readout_left(cursor, width, label_width);
                assert!(left >= 5.);
                assert!(left + label_width <= width - 5. + 0.001);
            }
        }
    }
}
