//! Task timelines: user-defined groups of engineering and AI processes,
//! their resource totals and the two distinct energy accounting scopes.

use super::*;
use crate::app_command::{AppCommand, RequestMeta};
use crate::frontend::layout::anchor_probe;
use argus_app::tasks_timeline::{
    ProcessInstance, TaskCategory, TaskKind, TaskOrigin, TaskOverview, TaskStatus, TaskView,
    TrackedProcess,
};
use argus_view_logic::task_timeline::TimeWindow;
use gpui_kit::gpui::{CursorStyle, linear_color_stop, linear_gradient};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use widgets::{ButtonExt, Tone};

#[derive(Clone, Debug, Default)]
struct ApplicationTotal {
    name: String,
    instances: usize,
    cpu_ms: u64,
    gpu_percent_seconds: f64,
    memory_peak_bytes: u64,
    disk_read_bytes: Option<u64>,
    disk_write_bytes: Option<u64>,
    network_received_bytes: Option<u64>,
    network_sent_bytes: Option<u64>,
    estimated_cpu_joules: f64,
    estimated_gpu_joules: f64,
    cpu_energy_measured: bool,
    gpu_energy_measured: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum TaskRangeMode {
    #[default]
    Auto,
    Manual,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RangeEnd {
    Start,
    End,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RangeDragKind {
    Left,
    Right,
    Move,
    Select,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::frontend) struct RangeDrag {
    kind: RangeDragKind,
    anchor_ms: i64,
    start_ms: i64,
    end_ms: i64,
    /// The right handle reached the latest edge; releasing may follow live time.
    follow_on_release: bool,
}

/// How close to the track's right end counts as dragging the right handle there.
const RANGE_FOLLOW_EDGE_FRACTION: f32 = 0.995;

/// A drag of the directory column's right-hand splitter.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::frontend) struct DirectoryDrag {
    origin_x: Pixels,
    start_width: f32,
}

const DIRECTORY_MIN_WIDTH: f32 = 120.;
const DIRECTORY_MAX_WIDTH: f32 = 440.;
const DIRECTORY_DEFAULT_WIDTH: f32 = 200.;
const DIRECTORY_NARROW_WIDTH: f32 = 150.;
const DIRECTORY_HANDLE_WIDTH: f32 = 6.;

/// The widest the directory column may be while keeping a usable plot.
fn directory_max_width(viewport_width: f32) -> f32 {
    (viewport_width - 24. - scrollbar::SIZE - tasks_charts::AXIS_WIDTH - 240.)
        .clamp(DIRECTORY_MIN_WIDTH, DIRECTORY_MAX_WIDTH)
}

/// A saved or dragged directory width within its limits.
fn clamp_directory_width(width: f32, viewport_width: f32) -> f32 {
    if width.is_finite() {
        width
            .round()
            .clamp(DIRECTORY_MIN_WIDTH, directory_max_width(viewport_width))
    } else {
        DIRECTORY_DEFAULT_WIDTH
    }
}

/// Window-space bounds of a task or process bar, collected while painting so
/// the lane's single pointer handler can pick the bar under the cursor without
/// per-bar enter/exit churn.
#[derive(Clone, Copy, Debug, PartialEq)]
struct BarHit {
    left: f32,
    top: f32,
    right: f32,
    bottom: f32,
    task_id: u64,
    process_key: Option<(u32, i64)>,
}

type BarHits = HashMap<(u64, Option<(u32, i64)>), BarHit>;
type ModeClick = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

#[derive(Clone, Debug, PartialEq)]
pub(in crate::frontend) enum TaskConfirm {
    /// Delete one task from the timeline (shows its name).
    RemoveTask { task_id: u64, name: String },
    /// Remove a detected program rule by which tasks auto-attach processes.
    RemoveTaskProgram { rule: String },
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(in crate::frontend) struct TasksState {
    pub selected: Option<u64>,
    pub picker_open: bool,
    pub timeline_start: Option<i64>,
    pub timeline_end: Option<i64>,
    pub follow_now: bool,
    /// Whether dragging the right range handle to the latest edge keeps following
    /// live time; `None` until preferences load, defaulting to on.
    pub(in crate::frontend) range_follow_latest: Option<bool>,
    pub selected_process: Option<(u32, i64)>,
    /// Pending destructive action awaiting user confirmation (shown as a bar
    /// above the affected list). Cleared whenever the user chooses.
    pub confirm: Option<TaskConfirm>,
    /// Time under the shared cursor, and the task/process whose bar was hit.
    pub hover_at: Option<i64>,
    pub hover_task: Option<u64>,
    pub hover_process: Option<(u32, i64)>,
    pub hover_fraction: Option<f32>,
    pub range_hover_fraction: Option<f32>,
    pub hover_in_range: bool,
    pub hover_bar: bool,
    pub chart_prefs: Option<argus_view_logic::task_charts::TaskChartPrefs>,
    pub arrange_charts: bool,
    pub dragging_metric: Option<argus_view_logic::task_charts::TaskMetric>,
    pub series_range: Option<(i64, i64)>,
    pub last_series_request_ms: i64,
    pub order_metric: argus_view_logic::task_order::TaskOrderMetric,
    pub order_descending: bool,
    order_prefs_loaded: bool,
    range_mode: TaskRangeMode,
    range_picker: Option<RangeEnd>,
    range_picker_month: Option<(i32, u8)>,
    surface_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    range_row_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    /// Last laid-out bounds of the timeline ruler and range strip, kept in
    /// state across frames solely so the cursor time pill (an overlay sibling
    /// constructed before layout) can anchor to the previous frame's rect.
    /// Construction-time geometry reads use per-frame local cells instead.
    cursor_ruler_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    cursor_range_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    pub(in crate::frontend) range_drag: Option<RangeDrag>,
    pub(in crate::frontend) directory_drag: Option<DirectoryDrag>,
    /// Last laid-out directory width, for test inspection and drag origins.
    pub(in crate::frontend) directory_width: f32,
    /// Saved directory width chosen by dragging the splitter, if any.
    track_directory_width: Option<f32>,
    range_picker_invalid: bool,
}

fn format_duration(ms: i64) -> String {
    let seconds = (ms.max(0) / 1000) as u64;
    let hours = seconds / 3600;
    let minutes = (seconds % 3600) / 60;
    let seconds = seconds % 60;
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

fn format_bytes(bytes: u64) -> String {
    argus_view_logic::units::ByteUnit::current().size(bytes as f64)
}

fn format_optional_bytes(bytes: Option<u64>) -> String {
    bytes.map_or_else(|| label("tasksTimeline.notMeasured"), format_bytes)
}

fn optional_sum(a: Option<u64>, b: Option<u64>) -> Option<u64> {
    match (a, b) {
        (Some(a), Some(b)) => Some(a.saturating_add(b)),
        _ => None,
    }
}

fn format_energy(joules: f64, measured: bool) -> String {
    if !measured {
        return label("tasksTimeline.notMeasured");
    }
    format_joules(joules)
}

fn format_joules(joules: f64) -> String {
    if joules >= 3_600_000.0 {
        format!("{:.3} kWh", joules / 3_600_000.0)
    } else if joules >= 1000.0 {
        format!("{:.2} kJ", joules / 1000.0)
    } else {
        format!("{:.1} J", joules)
    }
}

fn format_watts(watts: Option<f32>) -> String {
    watts.map_or_else(
        || label("tasksTimeline.notMeasured"),
        |watts| format!("{watts:.1} W"),
    )
}

fn clock_with_date(at: i64) -> String {
    let Ok(value) = time::OffsetDateTime::from_unix_timestamp(at.div_euclid(1000)) else {
        return label("format.missing");
    };
    let offset = time::UtcOffset::local_offset_at(value).unwrap_or(time::UtcOffset::UTC);
    let value = value.to_offset(offset);
    format!(
        "{:02}-{:02} {:02}:{:02}:{:02}",
        value.month() as u8,
        value.day(),
        value.hour(),
        value.minute(),
        value.second()
    )
}

fn chip_lines(at: i64) -> (String, String) {
    let Ok(value) = time::OffsetDateTime::from_unix_timestamp(at.div_euclid(1000)) else {
        return (label("format.missing"), String::new());
    };
    let offset = time::UtcOffset::local_offset_at(value).unwrap_or(time::UtcOffset::UTC);
    let value = value.to_offset(offset);
    (
        format!("{:02}-{:02}", value.month() as u8, value.day()),
        format!(
            "{:02}:{:02}:{:02}",
            value.hour(),
            value.minute(),
            value.second()
        ),
    )
}

fn local_parts(at: i64) -> Option<(i32, u8, u8, u8, u8, u8)> {
    let value = time::OffsetDateTime::from_unix_timestamp(at.div_euclid(1000)).ok()?;
    let offset = time::UtcOffset::local_offset_at(value).unwrap_or(time::UtcOffset::UTC);
    let value = value.to_offset(offset);
    Some((
        value.year(),
        value.month() as u8,
        value.day(),
        value.hour(),
        value.minute(),
        value.second(),
    ))
}

fn shift_month(year: i32, month: u8, delta: i32) -> (i32, u8) {
    let index = year * 12 + i32::from(month) - 1 + delta;
    (index.div_euclid(12), (index.rem_euclid(12) + 1) as u8)
}

fn days_in_month(year: i32, month: u8) -> u8 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if (year % 4 == 0 && year % 100 != 0) || year % 400 == 0 {
                29
            } else {
                28
            }
        }
        _ => 30,
    }
}

fn first_weekday_offset(year: i32, month: u8) -> usize {
    time::Date::from_calendar_date(
        year,
        time::Month::try_from(month).unwrap_or(time::Month::January),
        1,
    )
    .ok()
    .map_or(0, |date| date.weekday().number_days_from_monday() as usize)
}

const MINOR_TICK_STEPS: &[i64] = &[
    100,
    200,
    500,
    1_000,
    2_000,
    5_000,
    10_000,
    15_000,
    30_000,
    60_000,
    120_000,
    300_000,
    600_000,
    900_000,
    1_800_000,
    3_600_000,
    2 * 3_600_000,
    3 * 3_600_000,
    6 * 3_600_000,
    12 * 3_600_000,
    24 * 3_600_000,
];

fn minor_tick_step(major_step: i64) -> Option<i64> {
    MINOR_TICK_STEPS
        .iter()
        .copied()
        .rfind(|step| *step <= major_step / 4)
}

fn tick_color(p: Palette, minor: bool) -> Hsla {
    if minor {
        Hsla {
            h: 0.47,
            s: 0.58,
            l: if p.dark { 0.72 } else { 0.42 },
            a: 0.78,
        }
    } else {
        Hsla {
            h: 0.01,
            s: 0.86,
            l: if p.dark { 0.68 } else { 0.5 },
            a: 1.0,
        }
    }
}

/// Time labels use a neutral bright ink so they stay distinct from the red
/// major ticks and the cyan minor ticks.
fn tick_label_color(p: Palette) -> Hsla {
    Hsla {
        h: 0.55,
        s: if p.dark { 0.14 } else { 0.2 },
        l: if p.dark { 0.88 } else { 0.28 },
        a: 0.96,
    }
}

/// Times where the bars above start or end, used as gentle snap targets while
/// dragging the range handles.
fn timeline_snap_points(overview: &TaskOverview, full: TimeWindow) -> Vec<i64> {
    let mut points = Vec::new();
    let mut push = |at: i64| {
        if at >= full.start_ms && at <= full.end_ms {
            points.push(at);
        }
    };
    for task in &overview.tasks {
        let end = task
            .ended_at
            .unwrap_or_else(|| task.started_at.saturating_add(task.duration_ms));
        push(task.started_at);
        push(end);
        for phase in &task.phases {
            push(phase.started_at);
            push(phase.ended_at.unwrap_or(end));
        }
        for process in &task.processes {
            let process_end = if process.last_seen > process.first_seen {
                process.last_seen
            } else {
                process.first_seen
            };
            push(process.first_seen);
            push(process_end);
        }
    }
    points.sort_unstable();
    points.dedup();
    points
}

fn snap_to_points(at: i64, points: &[i64], tolerance: i64) -> i64 {
    if tolerance <= 0 {
        return at;
    }
    let mut best = at;
    let mut best_distance = tolerance.saturating_add(1);
    for &point in points {
        let distance = (point - at).abs();
        if distance <= tolerance && distance < best_distance {
            best = point;
            best_distance = distance;
        }
    }
    best
}

fn snap_range_move(start: i64, end: i64, points: &[i64], tolerance: i64) -> i64 {
    if tolerance <= 0 {
        return start;
    }
    let mut best_shift = 0i64;
    let mut best_distance = tolerance.saturating_add(1);
    for &point in points {
        for edge in [start, end] {
            let distance = (point - edge).abs();
            if distance <= tolerance && distance < best_distance {
                best_shift = point - edge;
                best_distance = distance;
            }
        }
    }
    start.saturating_add(best_shift)
}

fn cursor_clock(at: i64, span_ms: i64) -> String {
    if span_ms >= 24 * 3_600_000 {
        clock_with_date(at)
    } else {
        clock(at)
    }
}

fn tick_clock(at: i64, span_ms: i64) -> String {
    let Ok(value) = time::OffsetDateTime::from_unix_timestamp(at.div_euclid(1000)) else {
        return String::new();
    };
    let offset = time::UtcOffset::local_offset_at(value).unwrap_or(time::UtcOffset::UTC);
    let value = value.to_offset(offset);
    if span_ms >= 24 * 3_600_000 {
        format!("{:02}-{:02}", value.month() as u8, value.day())
    } else {
        format!(
            "{:02}:{:02}:{:02}",
            value.hour(),
            value.minute(),
            value.second()
        )
    }
}

fn clock(at: i64) -> String {
    let Ok(value) = time::OffsetDateTime::from_unix_timestamp(at.div_euclid(1000)) else {
        return label("format.missing");
    };
    let offset = time::UtcOffset::local_offset_at(value).unwrap_or(time::UtcOffset::UTC);
    let value = value.to_offset(offset);
    format!(
        "{:02}:{:02}:{:02}",
        value.hour(),
        value.minute(),
        value.second()
    )
}

/// Sky blue for automatic sessions, warm amber for engineering tasks and a
/// calm slate for their processes.
fn task_session_color(p: Palette) -> Hsla {
    if p.dark {
        Hsla {
            h: 0.565,
            s: 0.56,
            l: 0.65,
            a: 1.0,
        }
    } else {
        Hsla {
            h: 0.565,
            s: 0.58,
            l: 0.42,
            a: 1.0,
        }
    }
}

fn task_engineering_color(p: Palette) -> Hsla {
    if p.dark {
        Hsla {
            h: 0.09,
            s: 0.66,
            l: 0.64,
            a: 1.0,
        }
    } else {
        Hsla {
            h: 0.085,
            s: 0.62,
            l: 0.42,
            a: 1.0,
        }
    }
}

fn task_process_color(p: Palette) -> Hsla {
    if p.dark {
        Hsla {
            h: 0.55,
            s: 0.14,
            l: 0.64,
            a: 1.0,
        }
    } else {
        Hsla {
            h: 0.55,
            s: 0.14,
            l: 0.42,
            a: 1.0,
        }
    }
}

/// Bright purple indicator line shared by the ruler, lanes, range strip and charts.
/// The hue stays clear of the red major ticks and cyan minor ticks.
fn cursor_purple(p: Palette) -> Hsla {
    if p.dark {
        Hsla {
            h: 0.765,
            s: 0.85,
            l: 0.70,
            a: 1.0,
        }
    } else {
        Hsla {
            h: 0.765,
            s: 0.82,
            l: 0.52,
            a: 1.0,
        }
    }
}

fn format_local_seconds(ms: i64) -> String {
    let Ok(value) = time::OffsetDateTime::from_unix_timestamp(ms.div_euclid(1000)) else {
        return String::new();
    };
    let offset = time::UtcOffset::local_offset_at(value).unwrap_or(time::UtcOffset::UTC);
    let value = value.to_offset(offset);
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
        value.year(),
        value.month() as u8,
        value.day(),
        value.hour(),
        value.minute(),
        value.second()
    )
}

fn parse_local_seconds(text: &str) -> Option<i64> {
    let text = text.trim().replace('/', "-");
    let (date, clock) = text.split_once(' ')?;
    let mut date_parts = date.split('-');
    let year: i32 = date_parts.next()?.parse().ok()?;
    let month: u8 = date_parts.next()?.parse().ok()?;
    let day: u8 = date_parts.next()?.parse().ok()?;
    if date_parts.next().is_some() {
        return None;
    }
    let mut clock_parts = clock.split(':');
    let hour: u8 = clock_parts.next()?.parse().ok()?;
    let minute: u8 = clock_parts.next()?.parse().ok()?;
    let second: u8 = clock_parts
        .next()
        .map_or(Some(0), |part| part.parse().ok())?;
    if clock_parts.next().is_some() || hour > 23 || minute > 59 || second > 59 {
        return None;
    }
    let date =
        time::Date::from_calendar_date(year, time::Month::try_from(month).ok()?, day).ok()?;
    let naive = date.with_hms(hour, minute, second).ok()?;
    let utc = naive.assume_utc().unix_timestamp();
    let offset =
        time::UtcOffset::local_offset_at(time::OffsetDateTime::from_unix_timestamp(utc).ok()?)
            .ok()?;
    Some((utc - i64::from(offset.whole_seconds())) * 1000)
}

fn application_totals(processes: &[TrackedProcess]) -> Vec<ApplicationTotal> {
    let mut groups: HashMap<String, ApplicationTotal> = HashMap::new();
    for process in processes {
        let key = process
            .path
            .as_deref()
            .filter(|path| !path.is_empty())
            .map_or_else(
                || format!("name:{}", process.name),
                |path| format!("path:{path}"),
            );
        let group = groups.entry(key).or_insert_with(|| ApplicationTotal {
            name: if process.name.is_empty() {
                argus_core::tr!("history.table.pid", pid = process.pid)
            } else {
                process.name.clone()
            },
            ..ApplicationTotal::default()
        });
        group.instances += 1;
        group.cpu_ms = group.cpu_ms.saturating_add(process.cpu_ms);
        group.gpu_percent_seconds += process.gpu_percent_seconds;
        group.memory_peak_bytes = group.memory_peak_bytes.max(process.memory_peak_bytes);
        group.estimated_cpu_joules += process.estimated_cpu_joules;
        group.estimated_gpu_joules += process.estimated_gpu_joules;
        group.cpu_energy_measured |= process.cpu_energy_measured;
        group.gpu_energy_measured |= process.gpu_energy_measured;
        group.disk_read_bytes = optional_sum(group.disk_read_bytes, process.disk_read_bytes);
        group.disk_write_bytes = optional_sum(group.disk_write_bytes, process.disk_write_bytes);
        group.network_received_bytes =
            optional_sum(group.network_received_bytes, process.network_received_bytes);
        group.network_sent_bytes =
            optional_sum(group.network_sent_bytes, process.network_sent_bytes);
    }
    let mut totals: Vec<_> = groups.into_values().collect();
    totals.sort_by(|a, b| {
        b.cpu_ms
            .cmp(&a.cpu_ms)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    totals
}

fn lineage_depth(process: &TrackedProcess, processes: &[TrackedProcess]) -> f32 {
    let mut parent = process.parent;
    let mut seen = HashSet::new();
    let mut depth = 0.0f32;
    while let Some(instance) = parent.filter(|_| depth < 16.0) {
        if !seen.insert((instance.pid, instance.create_time)) {
            break;
        }
        let Some(parent_process) = processes.iter().find(|candidate| {
            candidate.pid == instance.pid && candidate.create_time == instance.create_time
        }) else {
            break;
        };
        depth += 1.0;
        parent = parent_process.parent;
    }
    depth * 14.0
}

fn paint_diagonal_hatch(window: &mut Window, bounds: Bounds<Pixels>, color: Hsla) {
    use gpui_kit::gpui::{PathBuilder, point};
    let width = f32::from(bounds.size.width);
    let height = f32::from(bounds.size.height);
    if width <= 4. || height <= 4. {
        return;
    }
    // Keep the strokes just inside the rounded border instead of letting
    // the rectangular content mask carry them into the corners.
    let clip_bounds = Bounds::from_corners(
        bounds.origin + point(px(1.5), px(1.)),
        bounds.bottom_right() - point(px(1.5), px(1.)),
    );
    let clip = gpui_kit::gpui::ContentMask {
        bounds: clip_bounds,
    };
    window.with_content_mask(Some(clip), |window| {
        let mut x = -height;
        while x < width + height {
            let mut path = PathBuilder::stroke(px(1.15));
            path.move_to(point(bounds.left() + px(x), bounds.bottom()));
            path.line_to(point(bounds.left() + px(x + height), bounds.top()));
            if let Ok(path) = path.build() {
                window.paint_path(path, color.opacity(0.2));
            }
            x += 7.;
        }
    });
}

fn status_text(status: TaskStatus) -> String {
    label(match status {
        TaskStatus::Active => "tasksTimeline.status.active",
        TaskStatus::Ended => "tasksTimeline.status.ended",
        TaskStatus::Interrupted => "tasksTimeline.status.interrupted",
    })
}

fn ordered_name(a: &str, b: &str, descending: bool) -> std::cmp::Ordering {
    let ordering = argus_view_logic::collation::compare(a, b);
    if descending {
        ordering.reverse()
    } else {
        ordering
    }
}

fn ordered_total(a: Option<f64>, b: Option<f64>, descending: bool) -> std::cmp::Ordering {
    let (a_known, a) = argus_view_logic::task_order::optional_total(a);
    let (b_known, b) = argus_view_logic::task_order::optional_total(b);
    a_known.cmp(&b_known).then_with(|| {
        if descending {
            b.total_cmp(&a)
        } else {
            a.total_cmp(&b)
        }
    })
}

fn sum_known(total: &mut Option<f64>, value: Option<f64>) {
    if let Some(value) = value.filter(|value| value.is_finite()) {
        *total = Some(total.unwrap_or(0.) + value);
    }
}

fn task_order_value(
    task: &TaskView,
    metric: argus_view_logic::task_order::TaskOrderMetric,
) -> Option<f64> {
    use argus_view_logic::task_order::TaskOrderMetric;
    let resources = &task.resources;
    match metric {
        TaskOrderMetric::Category | TaskOrderMetric::Name => None,
        TaskOrderMetric::Cpu => Some(resources.cpu_seconds),
        TaskOrderMetric::Memory => Some(resources.memory_peak_bytes as f64),
        TaskOrderMetric::Gpu => Some(resources.gpu_percent_seconds),
        TaskOrderMetric::Disk => resources
            .disk_read_bytes
            .zip(resources.disk_write_bytes)
            .map(|(read, write)| read.saturating_add(write) as f64),
        TaskOrderMetric::Network => resources
            .network_received_bytes
            .zip(resources.network_sent_bytes)
            .map(|(received, sent)| received.saturating_add(sent) as f64),
        TaskOrderMetric::Duration => Some(task.duration_ms as f64),
    }
}

fn process_order_value(
    process: &TrackedProcess,
    metric: argus_view_logic::task_order::TaskOrderMetric,
) -> Option<f64> {
    use argus_view_logic::task_order::TaskOrderMetric;
    match metric {
        TaskOrderMetric::Category | TaskOrderMetric::Name => None,
        TaskOrderMetric::Cpu => Some(process.cpu_ms as f64 / 1000.),
        TaskOrderMetric::Memory => Some(process.memory_peak_bytes as f64),
        TaskOrderMetric::Gpu => Some(process.gpu_percent_seconds),
        TaskOrderMetric::Disk => process
            .disk_read_bytes
            .zip(process.disk_write_bytes)
            .map(|(read, write)| read.saturating_add(write) as f64),
        TaskOrderMetric::Network => process
            .network_received_bytes
            .zip(process.network_sent_bytes)
            .map(|(received, sent)| received.saturating_add(sent) as f64),
        TaskOrderMetric::Duration => {
            Some(process.last_seen.saturating_sub(process.first_seen).max(0) as f64)
        }
    }
}

fn category_rank(category: TaskCategory) -> u8 {
    match category {
        TaskCategory::Conversation => 0,
        TaskCategory::Coding => 1,
        TaskCategory::Agent => 2,
        TaskCategory::Custom => 3,
        TaskCategory::Engineering => 4,
    }
}

fn category_color(category: TaskCategory, p: Palette) -> Hsla {
    let hue = match category {
        TaskCategory::Conversation => 0.53,
        TaskCategory::Coding => 0.68,
        TaskCategory::Agent => 0.43,
        TaskCategory::Engineering => 0.09,
        TaskCategory::Custom => 0.78,
    };
    Hsla {
        h: hue,
        s: if p.dark { 0.42 } else { 0.5 },
        l: if p.dark { 0.72 } else { 0.4 },
        a: 1.,
    }
}

fn category_text(category: TaskCategory) -> String {
    label(match category {
        TaskCategory::Conversation => "tasksTimeline.category.conversation",
        TaskCategory::Coding => "tasksTimeline.category.coding",
        TaskCategory::Agent => "tasksTimeline.category.agent",
        TaskCategory::Engineering => "tasksTimeline.kind.engineering",
        TaskCategory::Custom => "tasksTimeline.category.custom",
    })
}

fn kind_text(kind: TaskKind) -> String {
    label(match kind {
        TaskKind::Manual => "tasksTimeline.kind.manual",
        TaskKind::Engineering => "tasksTimeline.kind.engineering",
        TaskKind::Ai => "tasksTimeline.kind.ai",
        TaskKind::Custom => "tasksTimeline.category.custom",
    })
}

impl Desktop {
    pub(in crate::frontend) fn load_tasks(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.request(
            AppCommand::TaskOverview,
            Some(Answer::TaskOverview),
            RequestMeta::default(),
            window,
            cx,
        );
    }

    fn task_command(&mut self, command: AppCommand, window: &mut Window, cx: &mut Context<Self>) {
        self.request(
            command,
            Some(Answer::TaskOverview),
            RequestMeta::default(),
            window,
            cx,
        );
    }

    pub(in crate::frontend) fn tasks_view(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let overview = self.held.task_overview.get().cloned();
        if self.tasks.chart_prefs.is_none() {
            self.tasks.chart_prefs = Some(argus_view_logic::task_charts::TaskChartPrefs::parse(
                self.prefs.values().get("taskCharts"),
            ));
        }
        if !self.tasks.order_prefs_loaded {
            self.tasks.order_metric = argus_view_logic::task_order::TaskOrderMetric::parse(
                self.prefs.values().get("taskTrackOrder"),
            );
            self.tasks.order_descending = self.prefs.get::<bool>("taskTrackOrderDescending", false);
            self.tasks.range_follow_latest =
                Some(self.prefs.get::<bool>("taskRangeFollowLatest", true));
            self.tasks.track_directory_width = self
                .prefs
                .values()
                .get("taskTrackDirectoryWidth")
                .and_then(serde_json::Value::as_f64)
                .map(|width| width as f32)
                .filter(|width| width.is_finite() && *width > 0.);
            self.tasks.order_prefs_loaded = true;
        }
        if let Some(overview) = overview {
            if self.tasks.selected.is_none() {
                self.tasks.selected = overview
                    .tasks
                    .iter()
                    .find(|task| {
                        task.status == TaskStatus::Active && task.origin == TaskOrigin::Automatic
                    })
                    .or_else(|| {
                        overview
                            .tasks
                            .iter()
                            .find(|task| task.status == TaskStatus::Active)
                    })
                    .or_else(|| overview.tasks.first())
                    .map(|task| task.id);
            } else if !overview
                .tasks
                .iter()
                .any(|task| Some(task.id) == self.tasks.selected)
            {
                self.tasks.selected = overview.tasks.first().map(|task| task.id);
            }
            let range = self.timeline_window(&overview);
            if let Some(range) = range {
                let changed = self.tasks.series_range != Some((range.start_ms, range.end_ms));
                let stale = self.held.task_series.came()
                    && argus_app::tasks_timeline::now_ms()
                        .saturating_sub(self.tasks.last_series_request_ms)
                        > 5_000;
                if (changed || stale) && !self.awaits(&Answer::TaskSeries) {
                    self.tasks.series_range = Some((range.start_ms, range.end_ms));
                    self.tasks.last_series_request_ms = argus_app::tasks_timeline::now_ms();
                    self.load_task_series(window, cx, range);
                }
            }
            self.tasks_content(overview, window, cx)
        } else {
            div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .child(label("tasksTimeline.loading"))
                .into_any_element()
        }
    }

    fn tasks_content(
        &mut self,
        overview: TaskOverview,
        native_window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.nav.palette;
        let scroll = native_window
            .use_keyed_state("tasks-scroll", cx, |_, _| ScrollHandle::new())
            .read(cx)
            .clone();
        let selected = overview
            .tasks
            .iter()
            .find(|task| Some(task.id) == self.tasks.selected)
            .cloned();
        let mut column = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(self.power_strip(&overview))
            .child(self.automatic_tracks(&overview, native_window, cx))
            .child(self.task_toolbar(&overview, cx))
            .when(self.tasks.confirm.is_some(), |column| {
                column.child(self.task_confirm_bar(cx))
            });

        if overview.tasks.is_empty() {
            column = column.child(self.empty_tasks());
        }
        if let Some(task) = selected {
            if let Some(key) = self.tasks.selected_process {
                if let Some(process) = task
                    .processes
                    .iter()
                    .find(|process| (process.pid, process.create_time) == key)
                {
                    column = column.child(self.process_inspector(&task, process));
                } else {
                    column = column.child(self.task_detail(task, cx));
                }
            } else {
                column = column.child(self.task_detail(task, cx));
            }
        }
        column = column.child(self.automation_panel(&overview, native_window, cx));

        div()
            .id("tasks-content")
            .track_scroll(&scroll)
            .size_full()
            .min_h_0()
            .overflow_y_scroll()
            .pl(px(12.))
            .pr(px(12. + scrollbar::SIZE))
            .pb(px(12.))
            .flex()
            .flex_col()
            .child(column)
            .child(scrollbar::scrollbar("tasks-scrollbar", &scroll, p.dark))
            .into_any_element()
    }

    fn task_surface(&self) -> Div {
        let p = self.nav.palette;
        div()
            .w_full()
            .p(px(14.))
            .border_1()
            .border_color(p.stroke)
            .rounded(px(8.))
            .bg(p.layer)
    }

    fn power_strip(&self, overview: &TaskOverview) -> AnyElement {
        let power = &overview.power;
        let gpu = power
            .gpus
            .iter()
            .filter(|gpu| gpu.watts.is_some())
            .map(|gpu| format!("{} {}", gpu.name, format_watts(gpu.watts)))
            .collect::<Vec<_>>()
            .join(" · ");
        self.task_surface()
            .py(px(9.))
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap_x(px(22.))
            .gap_y(px(6.))
            .child(self.power_metric(
                "CPU",
                format_watts(power.cpu_package_watts),
                label("tasksTimeline.cpuPackage"),
            ))
            .child(self.power_metric(
                "GPU",
                if gpu.is_empty() {
                    format_watts(None)
                } else {
                    gpu
                },
                label("tasksTimeline.gpuBoard"),
            ))
            .child(self.power_metric(
                label("tasksTimeline.battery"),
                power.battery_rate_mw.map_or_else(
                    || label("tasksTimeline.notMeasured"),
                    |mw| format!("{:.1} W", -(mw as f64) / 1000.0),
                ),
                label("tasksTimeline.batteryHint"),
            ))
            .into_any_element()
    }

    fn power_metric(
        &self,
        name: impl Into<SharedString>,
        value: String,
        hint: String,
    ) -> AnyElement {
        let name: SharedString = name.into();
        let p = self.nav.palette;
        div()
            .id(SharedString::from(format!("task-power-{name}")))
            .flex()
            .flex_row()
            .items_baseline()
            .gap(px(7.))
            .min_w(px(150.))
            .tooltip(move |window, cx| widgets::tooltip(hint.clone(), window, cx))
            .child(
                div()
                    .text_size(theme::font(11.))
                    .text_color(p.faint)
                    .child(name),
            )
            .child(
                div()
                    .text_size(theme::font(14.))
                    .font_weight(theme::LABEL_WEIGHT)
                    .text_color(p.ink)
                    .child(value),
            )
            .into_any_element()
    }

    fn add_program_rule(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(input) = self.overlay.inputs.get("taskProgramDraft").cloned() else {
            return;
        };
        let rule = input.read(cx).value().trim().to_owned();
        if rule.is_empty() {
            return;
        }
        self.task_command(AppCommand::AddTaskProgram { rule }, window, cx);
        input.update(cx, |state, cx| state.set_value("", window, cx));
    }

    fn automation_panel(
        &mut self,
        overview: &TaskOverview,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.nav.palette;
        let enabled = overview.automation.enabled;
        let input = self.inline_input(
            "taskProgramDraft",
            "",
            |this, window, cx| this.add_program_rule(window, cx),
            window,
            cx,
        );
        let draft = input.read(cx).value().trim().to_owned();
        let toggle = self.toggle(
            "taskAutomation",
            label("tasksTimeline.autoTitle"),
            enabled,
            false,
            |this, on, window, cx| {
                this.task_command(AppCommand::SetTaskAutomation { enabled: on }, window, cx);
            },
            window,
            cx,
        );
        let rules = overview.automation.custom_programs.iter().map(|rule| {
            let value = rule.clone();
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6.))
                .px(px(8.))
                .py(px(4.))
                .rounded(px(5.))
                .bg(p.background.opacity(0.45))
                .child(
                    div()
                        .max_w(px(430.))
                        .truncate()
                        .text_size(theme::font(11.))
                        .text_color(p.muted)
                        .child(rule.clone()),
                )
                .child(
                    self.btn_small_glyph(
                        SharedString::from(format!("task-rule-remove-{rule}")),
                        String::new(),
                        "CloseIcon",
                        12.,
                        Tone::Ghost,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.tasks.confirm = Some(TaskConfirm::RemoveTaskProgram {
                            rule: value.clone(),
                        });
                        cx.notify();
                    })),
                )
        });
        self.task_surface()
            .flex()
            .flex_col()
            .gap(px(9.))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(12.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(3.))
                            .child(self.section_title(label("tasksTimeline.autoTitle")))
                            .child(
                                div()
                                    .text_size(theme::font(11.))
                                    .text_color(p.faint)
                                    .child(label("tasksTimeline.autoHint")),
                            ),
                    )
                    .child(toggle),
            )
            .child(self.section_title(label("tasksTimeline.customTitle")))
            .child(
                div()
                    .text_size(theme::font(11.))
                    .text_color(p.faint)
                    .child(label("tasksTimeline.customHint")),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.))
                    .child(div().w(px(300.)).child(self.text_field(
                        &input,
                        widgets::input(&input),
                        label("tasksTimeline.programPlaceholder").into(),
                        true,
                        window,
                        cx,
                    )))
                    .child(
                        self.btn(
                            "task-program-add",
                            label("tasksTimeline.addProgram"),
                            Some("PlusIcon"),
                            Tone::Plain,
                        )
                        .inert(draft.is_empty())
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.add_program_rule(window, cx);
                        })),
                    ),
            )
            .children((!overview.automation.custom_programs.is_empty()).then(|| {
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .gap(px(6.))
                    .children(rules)
            }))
            .into_any_element()
    }

    fn fit_task_window(&mut self, overview: &TaskOverview) {
        Self::fit_all_tasks(&mut self.tasks, overview);
    }

    /// The whole monitored extent, with a little room at both ends so
    /// zero-length observations and the current-time marker remain visible.
    pub(in crate::frontend) fn full_task_window(overview: &TaskOverview) -> Option<TimeWindow> {
        let mut start = overview.monitor_range.map(|(start, _)| start);
        let mut end = overview.monitor_range.map(|(_, end)| end);
        for task in &overview.tasks {
            let task_end = task
                .ended_at
                .unwrap_or_else(|| task.started_at.saturating_add(task.duration_ms));
            start = Some(start.map_or(task.started_at, |current| current.min(task.started_at)));
            end = Some(end.map_or(task_end, |current| current.max(task_end)));
        }
        let (Some(start), Some(end)) = (start, end) else {
            return None;
        };
        let padding = ((end.saturating_sub(start)) / 40).clamp(2_000, 60_000);
        Some(TimeWindow::new(
            start.saturating_sub(padding),
            end.saturating_add(padding),
        ))
    }

    fn fit_all_tasks(state: &mut TasksState, overview: &TaskOverview) {
        if let Some(window) = Self::full_task_window(overview) {
            state.timeline_start = Some(window.start_ms);
            state.timeline_end = Some(window.end_ms);
            state.follow_now = false;
            state.range_mode = TaskRangeMode::Auto;
        }
    }

    fn zoom_timeline(&mut self, factor: f64, overview: &TaskOverview, cx: &mut Context<Self>) {
        let Some(window) = self.timeline_window(overview) else {
            return;
        };
        let focus = if self.tasks.follow_now {
            window.end_ms
        } else {
            window.start_ms.saturating_add(window.span_ms() / 2)
        };
        let zoomed = window.zoomed(factor, focus);
        let zoomed =
            Self::full_task_window(overview).map_or(zoomed, |full| zoomed.clamped_within(&full));
        self.tasks.timeline_start = Some(zoomed.start_ms);
        self.tasks.timeline_end = Some(zoomed.end_ms);
        self.tasks.follow_now = false;
        self.tasks.range_mode = TaskRangeMode::Manual;
        cx.notify();
    }

    fn pan_timeline(&mut self, direction: i64, overview: &TaskOverview, cx: &mut Context<Self>) {
        let Some(window) = self.timeline_window(overview) else {
            return;
        };
        let delta = direction.saturating_mul(window.span_ms() / 4);
        let panned = window.panned(delta);
        let panned =
            Self::full_task_window(overview).map_or(panned, |full| panned.clamped_within(&full));
        self.tasks.timeline_start = Some(panned.start_ms);
        self.tasks.timeline_end = Some(panned.end_ms);
        self.tasks.follow_now = false;
        self.tasks.range_mode = TaskRangeMode::Manual;
        cx.notify();
    }

    fn follow_latest(&mut self, overview: &TaskOverview, cx: &mut Context<Self>) {
        let span = self
            .timeline_window(overview)
            .map_or(60_000, |window| window.span_ms());
        let latest = overview
            .tasks
            .iter()
            .map(|task| {
                task.ended_at
                    .unwrap_or_else(|| task.started_at.saturating_add(task.duration_ms))
            })
            .max()
            .unwrap_or_else(argus_app::tasks_timeline::now_ms);
        let end = latest.saturating_add(5_000);
        let window = TimeWindow::new(end.saturating_sub(span), end);
        let window =
            Self::full_task_window(overview).map_or(window, |full| window.clamped_within(&full));
        self.tasks.timeline_start = Some(window.start_ms);
        self.tasks.timeline_end = Some(window.end_ms);
        self.tasks.follow_now = true;
        self.tasks.range_mode = TaskRangeMode::Manual;
        cx.notify();
    }

    fn advance_follow_now(&mut self, overview: &TaskOverview) {
        if !self.tasks.follow_now {
            return;
        }
        let Some(window) = self.timeline_window(overview) else {
            return;
        };
        let latest = overview
            .tasks
            .iter()
            .filter(|task| task.status == TaskStatus::Active)
            .map(|task| task.started_at.saturating_add(task.duration_ms))
            .max();
        let Some(latest) = latest else {
            return;
        };
        let end = latest.saturating_add(5_000);
        let start = end.saturating_sub(window.span_ms());
        let next = TimeWindow::new(start, end);
        let next = Self::full_task_window(overview).map_or(next, |full| next.clamped_within(&full));
        self.tasks.timeline_start = Some(next.start_ms);
        self.tasks.timeline_end = Some(next.end_ms);
    }

    pub(in crate::frontend) fn timeline_window(
        &self,
        overview: &TaskOverview,
    ) -> Option<argus_view_logic::task_timeline::TimeWindow> {
        if let (Some(start), Some(end)) = (self.tasks.timeline_start, self.tasks.timeline_end) {
            return Some(argus_view_logic::task_timeline::TimeWindow::new(start, end));
        }
        let start = overview.tasks.iter().map(|task| task.started_at).min()?;
        let end = overview
            .tasks
            .iter()
            .map(|task| {
                task.ended_at
                    .unwrap_or_else(|| task.started_at.saturating_add(task.duration_ms))
            })
            .max()?;
        Some(argus_view_logic::task_timeline::TimeWindow::new(start, end))
    }

    #[allow(clippy::too_many_arguments)]
    fn update_timeline_cursor(
        &mut self,
        position: gpui_kit::gpui::Point<Pixels>,
        plot: Option<Bounds<Pixels>>,
        plot_window: TimeWindow,
        visible_window: TimeWindow,
        bar_hits: &BarHits,
        preserve_target_below: bool,
        in_range_strip: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(plot) = plot else {
            return;
        };
        let x = f32::from(position.x);
        let left = f32::from(plot.left());
        let width = f32::from(plot.size.width).max(1.);
        let in_plot = x >= left && x <= left + width;
        let fraction = ((x - left) / width).clamp(0., 1.);
        let raw_hover_at = in_plot.then(|| plot_window.at_fraction(fraction));
        let hover_at = raw_hover_at.map(|at| {
            if !in_range_strip {
                return at;
            }
            let raw_start = plot_window
                .fraction_at(visible_window.start_ms)
                .clamp(0., 1.);
            let raw_end = plot_window.fraction_at(visible_window.end_ms).clamp(0., 1.);
            let start_fraction = raw_start.min(0.996);
            let end_fraction = raw_end.max(start_fraction + 0.004).min(1.);
            if fraction >= start_fraction
                && fraction <= end_fraction
                && end_fraction > start_fraction
            {
                let local =
                    ((fraction - start_fraction) / (end_fraction - start_fraction)).clamp(0., 1.);
                visible_window.at_fraction(local)
            } else {
                at
            }
        });
        let range_hover_fraction = in_range_strip.then_some(fraction);
        // The crosshair spans the whole surface for every hover source. While
        // hovering the range strip, `hover_at` was already mapped into the
        // visible window when the pointer is inside the selected range; when it
        // falls outside the visible window there is no detail fraction and only
        // the strip segment is drawn.
        let next_fraction = hover_at.and_then(|at| {
            (at >= visible_window.start_ms && at <= visible_window.end_ms)
                .then(|| visible_window.fraction_at(at))
        });
        let hovered = if in_plot {
            let px = f32::from(position.x);
            let py = f32::from(position.y);
            bar_hits
                .values()
                .copied()
                .find(|hit| px >= hit.left && px <= hit.right && py >= hit.top && py <= hit.bottom)
        } else {
            None
        };
        let (hover_bar, hover_task, hover_process) = match hovered {
            Some(hit) => (true, Some(hit.task_id), hit.process_key),
            None if preserve_target_below => (
                self.tasks.hover_bar,
                self.tasks.hover_task,
                self.tasks.hover_process,
            ),
            None => (false, None, None),
        };
        let fraction_changed = match (self.tasks.hover_fraction, next_fraction) {
            (Some(previous), Some(next)) => (previous - next).abs() > 0.0002,
            (None, None) => false,
            _ => true,
        };
        let at_changed = self.tasks.hover_at != hover_at;
        let range_changed = self.tasks.range_hover_fraction != range_hover_fraction;
        let target_changed = self.tasks.hover_bar != hover_bar
            || self.tasks.hover_task != hover_task
            || self.tasks.hover_process != hover_process;
        let region_changed = self.tasks.hover_in_range != in_range_strip;
        if !fraction_changed && !at_changed && !range_changed && !target_changed && !region_changed
        {
            return;
        }
        self.tasks.hover_fraction = next_fraction;
        self.tasks.range_hover_fraction = range_hover_fraction;
        self.tasks.hover_at = hover_at;
        self.tasks.hover_in_range = in_range_strip;
        self.tasks.hover_bar = hover_bar;
        self.tasks.hover_task = hover_task;
        self.tasks.hover_process = hover_process;
        cx.notify();
    }

    fn begin_range_drag(
        &mut self,
        kind: RangeDragKind,
        at_ms: i64,
        full: TimeWindow,
        min_span: i64,
        cx: &mut Context<Self>,
    ) {
        let overview = self.held.task_overview.get().cloned().unwrap_or_default();
        let current = self
            .timeline_window(&overview)
            .unwrap_or(full)
            .clamped_within(&full);
        let (start_ms, end_ms) = match kind {
            RangeDragKind::Select => {
                let start = at_ms
                    .min(full.end_ms.saturating_sub(min_span))
                    .max(full.start_ms);
                (start, start.saturating_add(min_span).min(full.end_ms))
            }
            _ => (current.start_ms, current.end_ms),
        };
        self.tasks.range_drag = Some(RangeDrag {
            kind,
            anchor_ms: at_ms,
            start_ms,
            end_ms,
            follow_on_release: false,
        });
        self.tasks.timeline_start = Some(start_ms);
        self.tasks.timeline_end = Some(end_ms);
        self.tasks.range_mode = TaskRangeMode::Manual;
        self.tasks.follow_now = false;
        self.tasks.range_picker = None;
        self.tasks.range_picker_invalid = false;
        self.clear_timeline_cursor(cx);
        cx.notify();
    }

    fn range_drag_move(
        &mut self,
        at: gpui_kit::gpui::Point<Pixels>,
        full: TimeWindow,
        bounds: Option<Bounds<Pixels>>,
        min_span: i64,
        snap_points: &[i64],
        cx: &mut Context<Self>,
    ) {
        let Some(drag) = self.tasks.range_drag else {
            return;
        };
        let Some(bounds) = bounds else {
            return;
        };
        let x = f32::from(at.x - bounds.left());
        let width = f32::from(bounds.size.width).max(1.);
        let fraction = (x / width).clamp(0., 1.);
        let raw_at_ms = full.at_fraction(fraction);
        let snap_tolerance =
            ((full.span_ms().max(1) as f64) * 6.0 / f64::from(width)).round() as i64;
        let at_ms = snap_to_points(raw_at_ms, snap_points, snap_tolerance);
        let (start, end) = match drag.kind {
            RangeDragKind::Left => {
                let end = drag.end_ms.min(full.end_ms).max(full.start_ms + min_span);
                let start = at_ms.min(end.saturating_sub(min_span)).max(full.start_ms);
                (start, end)
            }
            RangeDragKind::Right => {
                let start = drag
                    .start_ms
                    .max(full.start_ms)
                    .min(full.end_ms.saturating_sub(min_span));
                let end = at_ms.max(start.saturating_add(min_span)).min(full.end_ms);
                (start, end)
            }
            RangeDragKind::Move => {
                let span = drag.end_ms.saturating_sub(drag.start_ms);
                let raw_start = drag
                    .start_ms
                    .saturating_add(raw_at_ms.saturating_sub(drag.anchor_ms));
                let snapped_start = snap_range_move(
                    raw_start,
                    raw_start.saturating_add(span),
                    snap_points,
                    snap_tolerance,
                );
                let new_start = snapped_start.clamp(
                    full.start_ms,
                    full.end_ms.saturating_sub(span).max(full.start_ms),
                );
                (new_start, new_start.saturating_add(span))
            }
            RangeDragKind::Select => {
                let low = drag.anchor_ms.min(at_ms).clamp(full.start_ms, full.end_ms);
                let high = drag.anchor_ms.max(at_ms).clamp(full.start_ms, full.end_ms);
                let start = low.min(full.end_ms.saturating_sub(min_span));
                let end = high.max(start.saturating_add(min_span)).min(full.end_ms);
                (start, end)
            }
        };
        let reaches_latest =
            drag.kind == RangeDragKind::Right && fraction >= RANGE_FOLLOW_EDGE_FRACTION;
        if let Some(active) = self.tasks.range_drag.as_mut() {
            active.follow_on_release = reaches_latest;
        }
        if self.tasks.timeline_start != Some(start) || self.tasks.timeline_end != Some(end) {
            self.tasks.timeline_start = Some(start);
            self.tasks.timeline_end = Some(end);
            self.tasks.range_mode = TaskRangeMode::Manual;
            self.tasks.follow_now = false;
            cx.notify();
        }
    }

    /// Finishes a range drag; releasing the right handle at the latest edge
    /// resumes following live time when the setting is on.
    fn end_range_drag(&mut self, cx: &mut Context<Self>) {
        let Some(drag) = self.tasks.range_drag.take() else {
            return;
        };
        if drag.kind == RangeDragKind::Right
            && drag.follow_on_release
            && self.tasks.range_follow_latest.unwrap_or(true)
        {
            if let Some(overview) = self.held.task_overview.get().cloned() {
                self.follow_latest(&overview, cx);
            } else {
                self.tasks.follow_now = true;
            }
        }
        cx.notify();
    }

    /// Follows the pointer while the directory splitter is dragged and clamps
    /// the column width to the room left for the plot.
    fn directory_drag_move(
        &mut self,
        pointer_x: Pixels,
        viewport_width: f32,
        cx: &mut Context<Self>,
    ) {
        let Some(drag) = self.tasks.directory_drag else {
            return;
        };
        let width = clamp_directory_width(
            drag.start_width + f32::from(pointer_x - drag.origin_x),
            viewport_width,
        );
        if self.tasks.track_directory_width != Some(width)
            || (self.tasks.directory_width - width).abs() > 0.01
        {
            self.tasks.track_directory_width = Some(width);
            self.tasks.directory_width = width;
            cx.notify();
        }
    }

    /// Ends a directory splitter drag and saves the chosen width.
    fn end_directory_drag(&mut self, cx: &mut Context<Self>) {
        if self.tasks.directory_drag.take().is_some() {
            if let Some(width) = self.tasks.track_directory_width {
                self.prefs.set("taskTrackDirectoryWidth", width);
            }
            cx.notify();
        }
    }

    fn clear_timeline_cursor(&mut self, cx: &mut Context<Self>) {
        if self.tasks.hover_at.is_none()
            && self.tasks.hover_fraction.is_none()
            && self.tasks.range_hover_fraction.is_none()
            && !self.tasks.hover_in_range
            && !self.tasks.hover_bar
            && self.tasks.hover_task.is_none()
            && self.tasks.hover_process.is_none()
        {
            return;
        }
        self.tasks.hover_at = None;
        self.tasks.hover_fraction = None;
        self.tasks.range_hover_fraction = None;
        self.tasks.hover_in_range = false;
        self.tasks.hover_bar = false;
        self.tasks.hover_task = None;
        self.tasks.hover_process = None;
        cx.notify();
    }

    fn load_task_series(&mut self, window: &mut Window, cx: &mut Context<Self>, range: TimeWindow) {
        self.request(
            AppCommand::TaskSeries {
                start_ms: range.start_ms,
                end_ms: range.end_ms,
            },
            Some(Answer::TaskSeries),
            RequestMeta::default(),
            window,
            cx,
        );
    }

    fn automatic_tracks(
        &mut self,
        overview: &TaskOverview,
        native_window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.nav.palette;
        let viewport_width = f32::from(native_window.viewport_size().width);
        if overview.tasks.is_empty() {
            return div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .px(px(4.))
                .py(px(8.))
                .child(self.section_title(label("tasksTimeline.automaticSession")))
                .child(
                    div()
                        .text_size(theme::font(11.))
                        .text_color(p.faint)
                        .child(label("tasksTimeline.noAutomaticSessions")),
                )
                .into_any_element();
        }
        if self.tasks.timeline_start.is_none() {
            self.fit_task_window(overview);
        }
        if self.tasks.range_mode == TaskRangeMode::Auto
            && let Some(full) = Self::full_task_window(overview)
        {
            self.tasks.timeline_start = Some(full.start_ms);
            self.tasks.timeline_end = Some(full.end_ms);
            self.tasks.follow_now = false;
        }
        self.advance_follow_now(overview);
        let Some(window_time) = self.timeline_window(overview) else {
            return div().into_any_element();
        };
        let window = window_time;
        let order_metric = self.tasks.order_metric;
        let order_descending = self.tasks.order_descending;
        let grouped = order_metric == argus_view_logic::task_order::TaskOrderMetric::Category;
        let global_stats =
            !grouped && order_metric != argus_view_logic::task_order::TaskOrderMetric::Name;
        let mut program_totals: HashMap<(TaskCategory, String), Option<f64>> = HashMap::new();
        if global_stats {
            for task in &overview.tasks {
                let total = program_totals
                    .entry((task.category, task.title.clone()))
                    .or_insert(None);
                sum_known(total, task_order_value(task, order_metric));
            }
        }
        let mut tasks: Vec<&TaskView> = overview.tasks.iter().collect();
        tasks.sort_by(|a, b| {
            if order_metric == argus_view_logic::task_order::TaskOrderMetric::Name {
                ordered_name(&a.title, &b.title, order_descending)
                    .then_with(|| category_rank(a.category).cmp(&category_rank(b.category)))
                    .then_with(|| a.started_at.cmp(&b.started_at))
                    .then(a.id.cmp(&b.id))
            } else if grouped {
                let same_program = a.category == b.category && a.title == b.title;
                category_rank(a.category)
                    .cmp(&category_rank(b.category))
                    .then_with(|| {
                        if same_program {
                            std::cmp::Ordering::Equal
                        } else {
                            ordered_name(&a.title, &b.title, order_descending)
                        }
                    })
                    .then_with(|| {
                        if same_program && order_descending {
                            b.started_at.cmp(&a.started_at)
                        } else {
                            std::cmp::Ordering::Equal
                        }
                    })
                    .then_with(|| a.started_at.cmp(&b.started_at))
                    .then(a.id.cmp(&b.id))
            } else {
                // Programs are ordered by the sum of all their sessions;
                // sessions inside one program are ordered by their own total.
                let same_program = a.category == b.category && a.title == b.title;
                let a_program = program_totals
                    .get(&(a.category, a.title.clone()))
                    .copied()
                    .flatten();
                let b_program = program_totals
                    .get(&(b.category, b.title.clone()))
                    .copied()
                    .flatten();
                ordered_total(a_program, b_program, order_descending)
                    .then_with(|| {
                        if same_program {
                            ordered_total(
                                task_order_value(a, order_metric),
                                task_order_value(b, order_metric),
                                order_descending,
                            )
                        } else {
                            std::cmp::Ordering::Equal
                        }
                    })
                    .then_with(|| category_rank(a.category).cmp(&category_rank(b.category)))
                    .then_with(|| ordered_name(&a.title, &b.title, false))
                    .then_with(|| b.started_at.cmp(&a.started_at))
                    .then(a.id.cmp(&b.id))
            }
        });
        let selected_id = self.tasks.selected;
        let selected_process = self.tasks.selected_process;
        let narrow = viewport_width < 820.;
        let preferred_directory = self.tasks.track_directory_width.unwrap_or(if narrow {
            DIRECTORY_NARROW_WIDTH
        } else {
            DIRECTORY_DEFAULT_WIDTH
        });
        let directory_width = clamp_directory_width(preferred_directory, viewport_width);
        self.tasks.directory_width = directory_width;
        let timeline_plot_width =
            (viewport_width - 24. - scrollbar::SIZE - directory_width - tasks_charts::AXIS_WIDTH)
                .max(240.);
        let full_window = Self::full_task_window(overview).unwrap_or(window);
        let estimated_plot_width =
            (viewport_width - 100. - directory_width - tasks_charts::AXIS_WIDTH).max(240.);
        let ticks = window.ticks();
        // Per-frame layout cells: empty while the element tree is built, so
        // construction-time width reads keep their estimated fallbacks. The
        // layout canvases fill them during prepaint and paint/mouse handlers
        // read the current frame's rects.
        let ruler_bounds = Rc::new(Cell::new(None));
        let ruler_bounds_reader = ruler_bounds.clone();
        let range_bounds = Rc::new(Cell::new(None));
        let range_bounds_reader = range_bounds.clone();
        // Cross-frame rects for the cursor pill, which is constructed before
        // the layout canvases run. Refreshed from the overlay paint callback.
        let cursor_ruler_bounds = self.tasks.cursor_ruler_bounds.clone();
        let cursor_range_bounds = self.tasks.cursor_range_bounds.clone();
        let charts_bounds = Rc::new(Cell::new(None));
        let charts_bounds_reader = charts_bounds.clone();
        let mut ruler = div()
            .relative()
            .flex_1()
            .h(px(34.))
            .min_w_0()
            .bg(linear_gradient(
                180.,
                linear_color_stop(p.background.opacity(0.1), 0.),
                linear_color_stop(p.hover.opacity(0.18), 1.),
            ));
        let major_step = window.tick_step_ms();
        if let Some(minor_step) = minor_tick_step(major_step) {
            let first_minor = window
                .start_ms
                .div_euclid(minor_step)
                .saturating_mul(minor_step);
            let mut at = first_minor;
            let mut minor_count = 0;
            while at <= window.end_ms && minor_count < 160 {
                let left = window.fraction_at(at);
                let major = at.div_euclid(major_step) * major_step == at;
                if !major && left > 0.002 && left < 0.998 {
                    ruler = ruler.child(
                        div()
                            .absolute()
                            .top(px(27.))
                            .h(px(7.))
                            .left(relative(left))
                            .w(px(1.))
                            .rounded_full()
                            .bg(tick_color(p, true)),
                    );
                }
                at = at.saturating_add(minor_step);
                minor_count += 1;
            }
        }
        for (at, left) in ticks {
            let label_width = if window.span_ms() >= 24 * 3_600_000 {
                48.
            } else {
                72.
            };
            let ruler_width = ruler_bounds_reader
                .get()
                .map_or(timeline_plot_width, |bounds: Bounds<Pixels>| {
                    f32::from(bounds.size.width)
                });
            let tick_x = left * ruler_width;
            let label_center = tick_x.clamp(
                label_width / 2.,
                (ruler_width - label_width / 2.).max(label_width / 2.),
            );
            let label_left = label_center - tick_x - label_width / 2.;
            ruler = ruler.child(
                div()
                    .absolute()
                    .top(px(18.))
                    .h(px(16.))
                    .left(relative(left))
                    .w(px(2.))
                    .ml(px(-1.))
                    .rounded_full()
                    .bg(tick_color(p, false))
                    .child(anchor_probe(
                        SharedString::from(format!("task-tick-line-{at}")),
                        self.nav.anchors.clone(),
                    ))
                    .child(
                        div()
                            .absolute()
                            .top(px(-13.))
                            .left(px(label_left))
                            .w(px(label_width))
                            .text_center()
                            .text_size(theme::font(9.5))
                            .font_family(theme::mono_font())
                            .text_color(tick_label_color(p))
                            .font_features(theme::tabular())
                            .whitespace_nowrap()
                            .child(anchor_probe(
                                SharedString::from(format!("task-tick-label-{at}")),
                                self.nav.anchors.clone(),
                            ))
                            .child(tick_clock(at, window.span_ms())),
                    ),
            );
        }
        ruler = ruler
            .child(
                canvas(
                    move |bounds, _, _| {
                        ruler_bounds.set(Some(bounds));
                        bounds
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0(),
            )
            .child(anchor_probe("task-time-ruler", self.nav.anchors.clone()));
        let bar_hits: Rc<RefCell<BarHits>> = Rc::new(RefCell::new(HashMap::new()));
        bar_hits.borrow_mut().clear();
        let bar_hits_reader = bar_hits.clone();
        let mut lanes = div().relative().flex().flex_col().gap(px(1.));
        let mut current_category = None;
        let mut current_program: Option<(TaskCategory, String)> = None;
        for task in tasks {
            if grouped && current_category != Some(task.category) {
                current_category = Some(task.category);
                lanes = lanes.child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .h(px(20.))
                        .pl(px(8.))
                        .text_size(theme::font(10.))
                        .font_family(theme::display_font())
                        .font_weight(theme::LABEL_WEIGHT)
                        .text_color(category_color(task.category, p))
                        .child(category_text(task.category)),
                );
            }
            let program_key = (task.category, task.title.clone());
            if grouped && task.origin == TaskOrigin::Automatic {
                if current_program.as_ref() != Some(&program_key) {
                    current_program = Some(program_key);
                    lanes = lanes.child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .h(px(20.))
                            .text_size(theme::font(10.5))
                            .font_family(theme::display_font())
                            .text_color(category_color(task.category, p).opacity(0.82))
                            .child(
                                div()
                                    .w(px(directory_width))
                                    .flex_shrink_0()
                                    .truncate()
                                    .pl(px(12.))
                                    .child(task.title.clone()),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .border_b_1()
                                    .border_color(p.stroke.opacity(0.25)),
                            ),
                    );
                }
            } else if grouped {
                current_program = None;
            }
            let chosen = selected_id == Some(task.id);
            let end = task
                .ended_at
                .unwrap_or_else(|| task.started_at.saturating_add(task.duration_ms));
            let geometry = window.interval(task.started_at, end);
            let phase_segments = task
                .phases
                .iter()
                .filter_map(|phase| {
                    window.interval(phase.started_at, phase.ended_at.unwrap_or(end))
                })
                .collect();
            let task_id = task.id;
            let name = task.title.clone();
            let session_label = if task.origin == TaskOrigin::Automatic {
                status_text(task.status)
            } else {
                format!("{} · {}", kind_text(task.kind), status_text(task.status))
            };
            let started = if narrow {
                clock(task.started_at)
            } else {
                clock_with_date(task.started_at)
            };
            let session_tip = format!(
                "{}\n{} — {}\n{}",
                task.title,
                clock_with_date(task.started_at),
                clock_with_date(end),
                status_text(task.status)
            );
            lanes = lanes.child(
                self.timeline_row(
                    SharedString::from(format!("timeline-session-{task_id}")),
                    if task.origin == TaskOrigin::Automatic {
                        12.
                    } else {
                        0.
                    },
                    if task.origin == TaskOrigin::Automatic {
                        if grouped {
                            label("tasksTimeline.automaticSession")
                        } else {
                            task.title.clone()
                        }
                    } else {
                        name
                    },
                    if grouped {
                        format!(
                            "{session_label} · {started} · {}",
                            format_duration(task.duration_ms)
                        )
                    } else {
                        format!(
                            "{} · {session_label} · {started} · {}",
                            category_text(task.category),
                            format_duration(task.duration_ms)
                        )
                    },
                    geometry,
                    phase_segments,
                    chosen,
                    if task.origin == TaskOrigin::Automatic {
                        task_session_color(p)
                    } else {
                        task_engineering_color(p)
                    },
                    directory_width,
                    f32::from(
                        ruler_bounds_reader
                            .get()
                            .map_or(px(estimated_plot_width), |b| b.size.width),
                    ),
                    task_id,
                    None,
                    Some((task.started_at, end)),
                    Some(session_tip),
                    bar_hits.clone(),
                    cx.listener(move |this, _, _, cx| {
                        this.tasks.selected = Some(task_id);
                        this.tasks.selected_process = None;
                        this.tasks.picker_open = false;
                        cx.notify();
                    }),
                ),
            );
            if chosen {
                let mut processes: Vec<&TrackedProcess> = task.processes.iter().collect();
                processes.sort_by(|a, b| {
                    let name_a = if a.name.is_empty() {
                        format!("PID {}", a.pid)
                    } else {
                        a.name.clone()
                    };
                    let name_b = if b.name.is_empty() {
                        format!("PID {}", b.pid)
                    } else {
                        b.name.clone()
                    };
                    let ordering = if matches!(
                        order_metric,
                        argus_view_logic::task_order::TaskOrderMetric::Category
                            | argus_view_logic::task_order::TaskOrderMetric::Name
                    ) {
                        ordered_name(&name_a, &name_b, order_descending)
                    } else {
                        ordered_total(
                            process_order_value(a, order_metric),
                            process_order_value(b, order_metric),
                            order_descending,
                        )
                        .then_with(|| ordered_name(&name_a, &name_b, false))
                    };
                    ordering
                        .then(a.pid.cmp(&b.pid))
                        .then(a.create_time.cmp(&b.create_time))
                });
                for process in processes.into_iter().take(80) {
                    let process_end = if process.last_seen > process.first_seen {
                        process.last_seen
                    } else {
                        process.first_seen
                    };
                    let geometry = window.interval(process.first_seen, process_end);
                    let process_key = (process.pid, process.create_time);
                    let process_chosen = selected_process == Some(process_key);
                    let process_name = if process.name.is_empty() {
                        argus_core::tr!("history.table.pid", pid = process.pid)
                    } else {
                        format!("{} · {}", process.name, process.pid)
                    };
                    let tip = format!(
                        "{}\n{} — {}\n{}",
                        process_name,
                        clock_with_date(process.first_seen),
                        clock_with_date(process_end),
                        label("tasksTimeline.processAttribution")
                    );
                    lanes = lanes.child(
                        self.timeline_row(
                            SharedString::from(format!(
                                "timeline-process-{}-{}",
                                process.pid, process.create_time
                            )),
                            26. + lineage_depth(process, &task.processes).min(28.),
                            process.name.clone(),
                            format!("PID {}", process.pid),
                            geometry,
                            Vec::new(),
                            process_chosen,
                            task_process_color(p),
                            directory_width,
                            f32::from(
                                ruler_bounds_reader
                                    .get()
                                    .map_or(px(estimated_plot_width), |b| b.size.width),
                            ),
                            task_id,
                            Some(process_key),
                            Some((process.first_seen, process_end)),
                            Some(tip),
                            bar_hits.clone(),
                            cx.listener(move |this, _, _, cx| {
                                this.tasks.selected = Some(task_id);
                                this.tasks.selected_process = Some(process_key);
                                cx.notify();
                            }),
                        ),
                    );
                }
            }
        }
        let start_text = clock_with_date(window.start_ms);
        let end_text = clock_with_date(window.end_ms);
        let hover_stats = self
            .tasks
            .hover_bar
            .then_some(self.tasks.hover_task)
            .flatten()
            .and_then(|id| {
                overview
                    .tasks
                    .iter()
                    .find(|task| task.id == id)
                    .map(|task| {
                        let processes = self.tasks.hover_process.and_then(|(pid, create_time)| {
                            task.processes.iter().find(|process| {
                                process.pid == pid && process.create_time == create_time
                            })
                        });
                        let disk = match processes {
                            Some(process) => {
                                optional_sum(process.disk_read_bytes, process.disk_write_bytes)
                            }
                            None => optional_sum(
                                task.resources.disk_read_bytes,
                                task.resources.disk_write_bytes,
                            ),
                        };
                        let network = match processes {
                            Some(process) => optional_sum(
                                process.network_received_bytes,
                                process.network_sent_bytes,
                            ),
                            None => optional_sum(
                                task.resources.network_received_bytes,
                                task.resources.network_sent_bytes,
                            ),
                        };
                        let cpu = processes.map_or(task.resources.cpu_seconds, |process| {
                            process.cpu_ms as f64 / 1000.
                        });
                        let memory = processes
                            .map_or(task.resources.memory_peak_bytes, |process| {
                                process.memory_peak_bytes
                            });
                        format!(
                            "CPU {:.1} s  ·  {} {}  ·  {} {}  ·  ↓↑ {}",
                            cpu,
                            label("tasksTimeline.memoryShort"),
                            format_bytes(memory),
                            label("tasksTimeline.diskShort"),
                            format_optional_bytes(disk),
                            format_optional_bytes(network)
                        )
                    })
            });
        let range_text = if narrow {
            format!("{} → {}", clock(window.start_ms), clock(window.end_ms))
        } else {
            format!("{start_text}  →  {end_text}")
        };
        let selected_task =
            selected_id.and_then(|id| overview.tasks.iter().find(|task| task.id == id));
        let surface_bounds = self.tasks.surface_bounds.clone();
        let surface_bounds_reader = surface_bounds.clone();
        let range_row_bounds = self.tasks.range_row_bounds.clone();
        let range_row_bounds_reader = range_row_bounds.clone();
        let lanes_bounds: Rc<Cell<Option<Bounds<Pixels>>>> = Rc::new(Cell::new(None));
        let lanes_bounds_reader = lanes_bounds.clone();
        let ruler_bounds_for_move = ruler_bounds_reader.clone();
        let range_bounds_for_move = range_bounds_reader.clone();
        let charts_bounds_for_move = charts_bounds_reader.clone();
        let lanes_bounds_for_move = lanes_bounds_reader.clone();
        let directory_drag_capture = self.tasks.directory_drag.map(|_| {
            let desktop = cx.entity().downgrade();
            let moving = desktop.clone();
            canvas(
                |bounds, _, _| bounds,
                move |_, _, window, _| {
                    window.set_window_cursor_style(CursorStyle::ResizeLeftRight);
                    let moving = moving.clone();
                    window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                        if phase == DispatchPhase::Capture {
                            let viewport_width = f32::from(window.viewport_size().width);
                            let _ = moving.update(cx, |this, cx| {
                                this.directory_drag_move(event.position.x, viewport_width, cx);
                            });
                        }
                    });
                    let ending = desktop.clone();
                    window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                        if phase == DispatchPhase::Capture && event.button == MouseButton::Left {
                            let _ = ending.update(cx, |this, cx| this.end_directory_drag(cx));
                        }
                    });
                },
            )
            .absolute()
            .size_0()
        });
        let attribution = if selected_task.is_some_and(|task| task.origin == TaskOrigin::Automatic)
        {
            format!(
                "{} · {}",
                label("tasksTimeline.unseparatedConversation"),
                label("tasksTimeline.processAttribution")
            )
        } else {
            label("tasksTimeline.processAttribution")
        };
        // Single cursor time pill, parked in the gap above the range strip
        // (the same slot as the strip's own pill). It is mounted after the
        // crosshair canvas so its opaque background breaks the line instead of
        // being crossed by it.
        let cursor_pill = self.tasks.hover_at.and_then(|at| {
            if self.tasks.range_picker.is_some() {
                return None;
            }
            let surface = surface_bounds_reader.get()?;
            let (anchor_left, anchor_width, fraction, top, span_ms) =
                if let (Some(ruler), Some(fraction)) =
                    (cursor_ruler_bounds.get(), self.tasks.hover_fraction)
                {
                    (
                        ruler.left(),
                        ruler.size.width,
                        fraction,
                        cursor_range_bounds.get().map_or_else(
                            || ruler.bottom() - px(16.),
                            |range: Bounds<Pixels>| range.top(),
                        ),
                        window.span_ms(),
                    )
                } else if let (Some(range), Some(fraction)) =
                    (cursor_range_bounds.get(), self.tasks.range_hover_fraction)
                {
                    (
                        range.left(),
                        range.size.width,
                        fraction,
                        range.top(),
                        full_window.span_ms(),
                    )
                } else {
                    return None;
                };
            let text = cursor_clock(at, span_ms);
            let long = text.len() > 12;
            let width = if long { 126. } else { 62. };
            let half = width / 2.;
            let anchor_left = f32::from(anchor_left);
            let anchor_width = f32::from(anchor_width);
            let mut center_x = anchor_left + fraction * anchor_width;
            let min_x = anchor_left + half + 3.;
            let max_x = anchor_left + anchor_width - half - 3.;
            if max_x > min_x {
                center_x = center_x.clamp(min_x, max_x);
            } else {
                center_x = anchor_left + anchor_width / 2.;
            }
            let left = center_x - f32::from(surface.left());
            let top = f32::from(top) - f32::from(surface.top());
            Some(
                div()
                    .absolute()
                    .left(px(left))
                    .top(px(top))
                    .w(px(width))
                    .h(px(16.))
                    .ml(px(-half))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(3.))
                    .border_1()
                    .border_color(cursor_purple(p).opacity(0.55))
                    .bg(p.raised)
                    .text_size(theme::font(9.))
                    .text_color(p.ink)
                    .font_features(theme::tabular())
                    .whitespace_nowrap()
                    .child(text)
                    .into_any_element(),
            )
        });
        self.task_surface()
            .id("task-timeline-surface")
            .p(px(0.))
            .relative()
            .child(
                canvas(
                    move |bounds, _, _| {
                        surface_bounds.set(Some(bounds));
                        bounds
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0(),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(6.))
                    .px(px(10.))
                    .py(px(5.))
                    .border_b_1()
                    .border_color(p.stroke)
                    .child(
                        div()
                            .when(hover_stats.is_some(), |range| {
                                range.flex_shrink_0().max_w(relative(0.38))
                            })
                            .when(hover_stats.is_none(), |range| range.flex_1())
                            .min_w_0()
                            .text_size(theme::font(10.5))
                            .text_color(p.faint)
                            .font_features(theme::tabular())
                            .truncate()
                            .child(range_text),
                    )
                    .when_some(hover_stats, |bar, stats| {
                        bar.child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .pl(px(10.))
                                .border_l_1()
                                .border_color(p.stroke)
                                .text_size(theme::font(10.5))
                                .text_color(p.ink.opacity(0.86))
                                .font_features(theme::tabular())
                                .truncate()
                                .child(stats),
                        )
                    })
                    .child(self.timeline_icon_button(
                        "timeline-pan-earlier",
                        "ChevronLeft",
                        Some(label("tasksTimeline.panEarlier")),
                        cx.listener(|this, _, _, cx| {
                            let overview =
                                this.held.task_overview.get().cloned().unwrap_or_default();
                            this.pan_timeline(-1, &overview, cx);
                        }),
                    ))
                    .child(self.timeline_icon_button(
                        "timeline-pan-later",
                        "ChevronRight",
                        Some(label("tasksTimeline.panLater")),
                        cx.listener(|this, _, _, cx| {
                            let overview =
                                this.held.task_overview.get().cloned().unwrap_or_default();
                            this.pan_timeline(1, &overview, cx);
                        }),
                    ))
                    .child(self.timeline_icon_button(
                        "timeline-zoom-out",
                        "MinusIcon",
                        Some(label("tasksTimeline.zoomOut")),
                        cx.listener(|this, _, _, cx| {
                            let overview =
                                this.held.task_overview.get().cloned().unwrap_or_default();
                            this.zoom_timeline(2.0, &overview, cx);
                        }),
                    ))
                    .child(self.timeline_icon_button(
                        "timeline-zoom-in",
                        "PlusIcon",
                        Some(label("tasksTimeline.zoomIn")),
                        cx.listener(|this, _, _, cx| {
                            let overview =
                                this.held.task_overview.get().cloned().unwrap_or_default();
                            this.zoom_timeline(0.5, &overview, cx);
                        }),
                    ))
                    .child(self.timeline_button(
                        "timeline-latest",
                        label("history.now"),
                        if narrow { 40. } else { 52. },
                        Some(label("tasksTimeline.followNow")),
                        cx.listener(|this, _, _, cx| {
                            if let Some(overview) = this.held.task_overview.get().cloned() {
                                this.follow_latest(&overview, cx);
                            }
                        }),
                    ))
                    .child(self.timeline_button(
                        "timeline-fit",
                        label("tasksTimeline.zoomFit"),
                        if narrow { 52. } else { 64. },
                        None,
                        cx.listener(|this, _, _, cx| {
                            if let Some(overview) = this.held.task_overview.get().cloned() {
                                this.fit_task_window(&overview);
                                cx.notify();
                            }
                        }),
                    )),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .border_b_1()
                    .border_color(p.stroke)
                    .child(
                        div()
                            .w(px(directory_width))
                            .flex_shrink_0()
                            .h(px(34.))
                            .flex()
                            .items_center()
                            .gap(px(4.))
                            .pl(px(10.))
                            .pr(px(4.))
                            .text_size(theme::font(10.5))
                            .font_weight(theme::LABEL_WEIGHT)
                            .text_color(p.muted)
                            .when(
                                !narrow
                                    && matches!(
                                        self.tasks.order_metric,
                                        argus_view_logic::task_order::TaskOrderMetric::Category
                                            | argus_view_logic::task_order::TaskOrderMetric::Name
                                    ),
                                |header| {
                                    header.child(
                                        div()
                                            .flex_shrink_0()
                                            .whitespace_nowrap()
                                            .text_size(theme::font(10.))
                                            .text_color(p.faint)
                                            .child(label("tasksTimeline.trackDirectory")),
                                    )
                                },
                            )
                            .child(
                                self.select_compact(
                                    "task-track-order",
                                    label("tasksTimeline.trackOrder"),
                                    argus_view_logic::task_order::TaskOrderMetric::ALL
                                        .iter()
                                        .map(|metric| {
                                            label(&format!("tasksTimeline.order.{}", metric.key()))
                                        })
                                        .collect(),
                                    Some(
                                        argus_view_logic::task_order::TaskOrderMetric::ALL
                                            .iter()
                                            .position(|metric| *metric == self.tasks.order_metric)
                                            .unwrap_or(0),
                                    ),
                                    move |this, index, _, cx| {
                                        use argus_view_logic::task_order::TaskOrderMetric;
                                        let Some(metric) = TaskOrderMetric::ALL.get(index).copied()
                                        else {
                                            return;
                                        };
                                        if this.tasks.order_metric == metric {
                                            this.tasks.order_descending =
                                                !this.tasks.order_descending;
                                        } else {
                                            this.tasks.order_metric = metric;
                                            this.tasks.order_descending = !matches!(
                                                metric,
                                                TaskOrderMetric::Category | TaskOrderMetric::Name
                                            );
                                        }
                                        this.prefs.set(
                                            "taskTrackOrder",
                                            serde_json::Value::String(
                                                this.tasks.order_metric.key().into(),
                                            ),
                                        );
                                        this.prefs.set(
                                            "taskTrackOrderDescending",
                                            this.tasks.order_descending,
                                        );
                                        cx.notify();
                                    },
                                    cx,
                                ),
                            )
                            .child(self.timeline_icon_button(
                                "task-track-order-direction",
                                if self.tasks.order_descending {
                                    "SortDescendingIcon"
                                } else {
                                    "SortAscendingIcon"
                                },
                                Some(label("tasksTimeline.orderDirection")),
                                cx.listener(|this, _, _, cx| {
                                    this.tasks.order_descending = !this.tasks.order_descending;
                                    this.prefs.set(
                                        "taskTrackOrderDescending",
                                        this.tasks.order_descending,
                                    );
                                    cx.notify();
                                }),
                            )),
                    )
                    .child(ruler)
                    .child(div().w(px(tasks_charts::AXIS_WIDTH)).flex_shrink_0())
                    .child(div().w(px(scrollbar::SIZE)).flex_shrink_0()),
            )
            .child(
                div()
                    .id("timeline-lanes")
                    .relative()
                    .max_h(px(300.))
                    .overflow_y_scroll()
                    .pr(px(scrollbar::SIZE + tasks_charts::AXIS_WIDTH))
                    .child(
                        canvas(
                            move |bounds, _, _| {
                                lanes_bounds.set(Some(bounds));
                                bounds
                            },
                            |_, _, _, _| {},
                        )
                        .absolute()
                        .inset_0(),
                    )
                    .child(lanes),
            )
            .child(self.timeline_range_selector(
                overview,
                directory_width,
                native_window,
                &window,
                range_row_bounds,
                range_bounds,
                cx,
            ))
            .child(
                div()
                    .relative()
                    .child(
                        canvas(
                            move |bounds, _, _| {
                                charts_bounds.set(Some(bounds));
                                bounds
                            },
                            |_, _, _, _| {},
                        )
                        .absolute()
                        .inset_0(),
                    )
                    .child(
                        self.resource_charts(
                            overview,
                            ruler_bounds_reader.get().map_or(
                                (viewport_width
                                    - 100.
                                    - directory_width
                                    - tasks_charts::AXIS_WIDTH)
                                    .max(240.),
                                |bounds| f32::from(bounds.size.width),
                            ),
                            directory_width,
                            native_window,
                            &window,
                            cx,
                        ),
                    ),
            )
            .children(selected_task.map(|task| self.timeline_events(&window, task)))
            .child(
                div()
                    .px(px(10.))
                    .py(px(6.))
                    .border_t_1()
                    .border_color(p.stroke)
                    .text_size(theme::font(10.))
                    .text_color(p.faint)
                    .child(attribution),
            )
            .on_mouse_move(cx.listener(move |this, event: &MouseMoveEvent, _, cx| {
                if this.tasks.range_drag.is_some() || this.tasks.directory_drag.is_some() {
                    return;
                }
                let Some(ruler) = ruler_bounds_for_move.get() else {
                    return;
                };
                let pointer_x = f32::from(event.position.x);
                let edge_x = f32::from(ruler.left());
                if pointer_x >= edge_x - DIRECTORY_HANDLE_WIDTH && pointer_x < edge_x {
                    this.clear_timeline_cursor(cx);
                    return;
                }
                let range = range_bounds_for_move.get();
                let bottom = charts_bounds_for_move
                    .get()
                    .map_or(ruler.bottom(), |charts| charts.bottom());
                let y = f32::from(event.position.y);
                if y < f32::from(ruler.top()) || y > f32::from(bottom) {
                    this.clear_timeline_cursor(cx);
                    return;
                }
                let in_range = range.is_some_and(|bounds| {
                    y >= f32::from(bounds.top()) && y <= f32::from(bounds.bottom())
                });
                let (plot, plot_window) = if in_range {
                    (range, full_window)
                } else {
                    (Some(ruler), window)
                };
                let preserve_target_below = !in_range
                    && lanes_bounds_for_move
                        .get()
                        .is_some_and(|lanes| y > f32::from(lanes.bottom()));
                this.update_timeline_cursor(
                    event.position,
                    plot,
                    plot_window,
                    window,
                    &bar_hits_reader.borrow(),
                    preserve_target_below,
                    in_range,
                    cx,
                );
            }))
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                if !*hovered {
                    this.clear_timeline_cursor(cx);
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    if this.tasks.range_picker.take().is_some() {
                        this.tasks.range_picker_invalid = false;
                        cx.notify();
                    }
                }),
            )
            .child({
                let cursor_visible = self.tasks.range_picker.is_none();
                let cursor_fraction = cursor_visible
                    .then_some(self.tasks.hover_fraction)
                    .flatten();
                let cursor_range_fraction = cursor_visible
                    .then_some(self.tasks.range_hover_fraction)
                    .flatten();
                let cursor_in_range = self.tasks.hover_in_range;
                let cursor_ruler_paint = cursor_ruler_bounds.clone();
                let cursor_range_paint = cursor_range_bounds.clone();
                canvas(
                    move |bounds, _, _| bounds,
                    move |bounds, _, window, _| {
                        // Publish current-frame layout for next frame's pill.
                        cursor_ruler_paint.set(ruler_bounds_reader.get());
                        cursor_range_paint.set(range_bounds_reader.get());
                        if cursor_fraction.is_none() && cursor_range_fraction.is_none() {
                            return;
                        }
                        let Some(ruler) = ruler_bounds_reader.get() else {
                            return;
                        };
                        let indicator = cursor_purple(p);
                        use gpui_kit::gpui::{PathBuilder, point};
                        let mut draw_line = |x: Pixels, top: Pixels, bottom: Pixels| {
                            let mut line = PathBuilder::stroke(px(1.25));
                            line.move_to(point(x, top));
                            line.line_to(point(x, bottom));
                            if let Ok(path) = line.build() {
                                window.paint_path(path, indicator);
                            }
                        };
                        if cursor_in_range
                            && let (Some(range), Some(fraction)) =
                                (range_bounds_reader.get(), cursor_range_fraction)
                        {
                            let x = range.left() + px(fraction * f32::from(range.size.width));
                            draw_line(x, range.top() + px(33.), range.bottom() - px(2.));
                        }
                        let Some(fraction) = cursor_fraction else {
                            return;
                        };
                        let x = ruler.left() + px(fraction * f32::from(ruler.size.width));
                        let marker_top = ruler.top();
                        let line_top = marker_top + px(17.);
                        let bottom = charts_bounds_reader
                            .get()
                            .map_or_else(|| bounds.bottom(), |charts| charts.bottom());
                        draw_line(x, line_top, bottom);
                        let mut marker = PathBuilder::fill();
                        marker.move_to(point(x - px(4.5), marker_top + px(1.)));
                        marker.line_to(point(x + px(4.5), marker_top + px(1.)));
                        marker.line_to(point(x, marker_top + px(7.)));
                        marker.close();
                        if let Ok(path) = marker.build() {
                            window.paint_path(path, indicator);
                        }
                    },
                )
                .absolute()
                .inset_0()
            })
            .children(cursor_pill)
            .child({
                let dragging = self.tasks.directory_drag.is_some();
                let anchors = self.nav.anchors.clone();
                div()
                    .id("task-directory-splitter")
                    .group("task-directory-splitter")
                    .absolute()
                    .top(px(14.))
                    .bottom(px(14.))
                    .left(px(14. + directory_width - DIRECTORY_HANDLE_WIDTH))
                    .w(px(DIRECTORY_HANDLE_WIDTH))
                    .cursor_col_resize()
                    .role(Role::Splitter)
                    .aria_label(label("tasksTimeline.resizeDirectory"))
                    .child(
                        div()
                            .absolute()
                            .top_0()
                            .bottom_0()
                            .left(px(DIRECTORY_HANDLE_WIDTH - 2.))
                            .w(px(2.))
                            .bg(p.accent)
                            .when(dragging, |line| line.opacity(1.))
                            .when(!dragging, |line| {
                                line.opacity(0.)
                                    .group_hover("task-directory-splitter", |style| {
                                        style.opacity(1.)
                                    })
                            }),
                    )
                    .child(anchor_probe("task-directory-splitter", anchors))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, event: &MouseDownEvent, window, cx| {
                            cx.stop_propagation();
                            if cx.has_active_drag() {
                                cx.stop_active_drag(window);
                            }
                            let viewport_width = f32::from(window.viewport_size().width);
                            let width =
                                clamp_directory_width(this.tasks.directory_width, viewport_width);
                            this.tasks.directory_drag = Some(DirectoryDrag {
                                origin_x: event.position.x,
                                start_width: width,
                            });
                            this.tasks.track_directory_width = Some(width);
                            cx.notify();
                        }),
                    )
            })
            .children(directory_drag_capture)
            .children(
                surface_bounds_reader
                    .get()
                    .zip(range_row_bounds_reader.get())
                    .and_then(|(surface, row)| {
                        self.range_picker_popup(surface, row, directory_width, native_window, cx)
                    }),
            )
            .into_any_element()
    }

    fn resource_charts(
        &self,
        overview: &TaskOverview,
        plot_width: f32,
        directory_width: f32,
        window: &mut Window,
        time_window: &TimeWindow,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(prefs) = &self.tasks.chart_prefs else {
            return div().into_any_element();
        };
        let series = self.held.task_series.get();
        let hover_task = self
            .tasks
            .hover_bar
            .then_some(self.tasks.hover_task)
            .flatten()
            .and_then(|id| overview.tasks.iter().find(|task| task.id == id));
        let scope = match (self.tasks.hover_process, hover_task) {
            (Some((pid, create_time)), Some(task))
                if task
                    .processes
                    .iter()
                    .any(|process| process.pid == pid && process.create_time == create_time) =>
            {
                tasks_charts::SeriesScope::Process(task.id, pid, create_time)
            }
            _ => hover_task.map_or(tasks_charts::SeriesScope::Machine, |task| {
                tasks_charts::SeriesScope::Task(task.id)
            }),
        };
        let range_modes = self.range_mode_controls(cx);
        let mut grid = div()
            .border_t_1()
            .border_color(self.nav.palette.stroke)
            .flex()
            .flex_col()
            .child(tasks_charts::chart_manager(self, range_modes, cx));
        let visible = prefs.visible();
        if visible.is_empty() {
            grid = grid.child(
                div()
                    .px(px(10.))
                    .py(px(8.))
                    .text_size(theme::font(10.5))
                    .text_color(self.nav.palette.faint)
                    .child(label("tasksTimeline.noCharts")),
            );
        } else {
            let mut cards = div().flex().flex_col();
            for metric in visible {
                cards = cards.child(tasks_charts::chart_card(
                    self,
                    cx,
                    metric,
                    series,
                    hover_task,
                    scope,
                    window,
                    time_window,
                    self.tasks.hover_at,
                    directory_width,
                    plot_width,
                ));
            }
            grid = grid.child(cards);
        }
        grid.into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn timeline_range_selector(
        &mut self,
        overview: &TaskOverview,
        directory_width: f32,
        window: &mut Window,
        time_window: &TimeWindow,
        row_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
        plot_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.nav.palette;
        let Some(full) = Self::full_task_window(overview) else {
            return div().into_any_element();
        };
        let viewport_width = f32::from(window.viewport_size().width);
        let timeline_plot_width =
            (viewport_width - 24. - scrollbar::SIZE - directory_width - tasks_charts::AXIS_WIDTH)
                .max(240.);
        let snap_points = Rc::new(timeline_snap_points(overview, full));
        let selected = time_window.clamped_within(&full);
        let raw_start = full.fraction_at(selected.start_ms);
        let raw_end = full.fraction_at(selected.end_ms);
        let start_frac = raw_start.min(0.996);
        let end_frac = raw_end.max(start_frac + 0.004).min(1.);
        let (start_date, start_time) = chip_lines(selected.start_ms);
        let (end_date, end_time) = chip_lines(selected.end_ms);
        let min_span = TimeWindow::MIN_SPAN_MS.min(full.span_ms());
        let bounds: Rc<Cell<Option<Bounds<Pixels>>>> = Rc::new(Cell::new(None));
        let bounds_reader = bounds.clone();
        let mut track = div()
            .id("task-range-track")
            .relative()
            .flex_1()
            .min_w_0()
            .h(px(58.))
            .cursor_pointer()
            .child(
                canvas(
                    move |bounds, _, _| {
                        bounds_reader.set(Some(bounds));
                        plot_bounds.set(Some(bounds));
                        bounds
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0(),
            )
            .child(anchor_probe("task-range-track", self.nav.anchors.clone()));
        if start_frac > 0.001 {
            track = track.child(
                div()
                    .absolute()
                    .top(px(34.))
                    .bottom(px(2.))
                    .left_0()
                    .w(relative(start_frac))
                    .bg(p.background.opacity(0.45)),
            );
        }
        if end_frac < 0.999 {
            track = track.child(
                div()
                    .absolute()
                    .top(px(34.))
                    .bottom(px(2.))
                    .right_0()
                    .w(relative(1. - end_frac))
                    .bg(p.background.opacity(0.45)),
            );
        }
        if let Some(minor_step) = minor_tick_step(full.tick_step_ms()) {
            let first_minor = full
                .start_ms
                .div_euclid(minor_step)
                .saturating_mul(minor_step);
            let mut at = first_minor;
            let mut minor_count = 0;
            while at <= full.end_ms && minor_count < 160 {
                let left = full.fraction_at(at);
                let major = at.div_euclid(full.tick_step_ms()) * full.tick_step_ms() == at;
                if !major && left > 0.002 && left < 0.998 {
                    track = track.child(
                        div()
                            .absolute()
                            .top(px(40.))
                            .h(px(6.))
                            .left(relative(left))
                            .w(px(1.))
                            .rounded_full()
                            .bg(tick_color(p, true)),
                    );
                }
                at = at.saturating_add(minor_step);
                minor_count += 1;
            }
        }
        for (at, left) in full.ticks() {
            let label_width = if full.span_ms() >= 24 * 3_600_000 {
                44.
            } else {
                66.
            };
            let track_width = bounds
                .get()
                .map_or(timeline_plot_width, |bounds: Bounds<Pixels>| {
                    f32::from(bounds.size.width)
                });
            let tick_x = left * track_width;
            let label_center = tick_x.clamp(
                label_width / 2.,
                (track_width - label_width / 2.).max(label_width / 2.),
            );
            let label_left = label_center - tick_x - label_width / 2.;
            track = track.child(
                div()
                    .absolute()
                    .top(px(34.))
                    .h(px(12.))
                    .left(relative(left))
                    .w(px(2.))
                    .ml(px(-1.))
                    .rounded_full()
                    .bg(tick_color(p, false))
                    .child(
                        div()
                            .absolute()
                            .top(px(-14.))
                            .left(px(label_left))
                            .w(px(label_width))
                            .text_center()
                            .text_size(theme::font(8.5))
                            .font_family(theme::mono_font())
                            .text_color(tick_label_color(p))
                            .font_features(theme::tabular())
                            .whitespace_nowrap()
                            .child(tick_clock(at, full.span_ms())),
                    ),
            );
        }
        track = track.child(
            div()
                .absolute()
                .top(px(34.))
                .bottom(px(2.))
                .left_0()
                .right_0()
                .rounded(px(5.))
                .border_1()
                .border_color(p.stroke_strong.opacity(0.7)),
        );
        let selection = div()
            .absolute()
            .top(px(34.))
            .bottom(px(2.))
            .left(relative(start_frac))
            .w(relative((end_frac - start_frac).max(0.004)))
            .rounded(px(5.))
            .border_1()
            .border_color(p.ink.opacity(0.46))
            .bg(p.accent.opacity(0.16))
            .cursor_grab()
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .rounded(px(4.))
                    .border_1()
                    .border_color(p.accent.opacity(0.35)),
            );
        track = track.child(selection);
        let grip_bounds = bounds.clone();
        let grip = |left_side: bool, fraction: f32, anchor: &'static str| {
            let hit_bounds = grip_bounds.clone();
            let anchors = self.nav.anchors.clone();
            let handle = div()
                .id(anchor)
                .absolute()
                .top(px(33.))
                .bottom(px(1.))
                .left(relative(fraction))
                .w(px(11.))
                .ml(px(-5.5))
                .rounded(px(4.))
                .border_1()
                .border_color(p.ink.opacity(0.34))
                .bg(p.accent)
                .cursor_col_resize()
                .flex()
                .flex_row()
                .items_center()
                .justify_center()
                .gap(px(2.));
            handle
                .child(anchor_probe(anchor, anchors))
                .children((0..3).map(|_| {
                    div()
                        .w(px(1.))
                        .h(px(10.))
                        .rounded_full()
                        .bg(p.on_accent.opacity(0.8))
                }))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                        cx.stop_propagation();
                        if cx.has_active_drag() {
                            cx.stop_active_drag(window);
                        }
                        let Some(bounds) = hit_bounds.get() else {
                            return;
                        };
                        let fraction = (f32::from(event.position.x - bounds.left())
                            / f32::from(bounds.size.width).max(1.))
                        .clamp(0., 1.);
                        let kind = if left_side {
                            RangeDragKind::Left
                        } else {
                            RangeDragKind::Right
                        };
                        this.begin_range_drag(kind, full.at_fraction(fraction), full, min_span, cx);
                    }),
                )
        };
        track = track
            .child(grip(true, start_frac, "task-range-start-handle"))
            .child(grip(false, end_frac, "task-range-end-handle"));
        let start_chip = div()
            .id("task-range-start")
            .absolute()
            .top(px(33.))
            .right(relative(1. - start_frac))
            .mr(px(7.))
            .h(px(24.))
            .px(px(5.))
            .py(px(1.))
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .rounded(px(3.))
            .border_1()
            .border_color(p.stroke_strong)
            .bg(p.raised)
            .text_size(theme::font(8.5))
            .line_height(px(10.))
            .text_color(p.ink.opacity(0.9))
            .font_features(theme::tabular())
            .whitespace_nowrap()
            .cursor_pointer()
            .hover(move |style| style.bg(p.control_hover))
            .aria_label(label("tasksTimeline.rangeStart"))
            .tooltip({
                let tip = label("tasksTimeline.rangeStart");
                move |window, cx| widgets::tooltip(tip.clone(), window, cx)
            })
            .child(
                div()
                    .text_size(theme::font(8.))
                    .line_height(px(10.))
                    .text_color(p.faint)
                    .child(start_date),
            )
            .child(div().line_height(px(10.)).child(start_time))
            .child(anchor_probe("task-range-start", self.nav.anchors.clone()))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    cx.stop_propagation();
                    this.open_range_picker(RangeEnd::Start, window, cx);
                }),
            )
            .on_click(cx.listener(|this, _, window, cx| {
                this.open_range_picker(RangeEnd::Start, window, cx);
            }));
        let end_chip = div()
            .id("task-range-end")
            .absolute()
            .top(px(33.))
            .left(relative(end_frac))
            .ml(px(7.))
            .h(px(24.))
            .px(px(5.))
            .py(px(1.))
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .rounded(px(3.))
            .border_1()
            .border_color(p.stroke_strong)
            .bg(p.raised)
            .text_size(theme::font(8.5))
            .line_height(px(10.))
            .text_color(p.ink.opacity(0.9))
            .font_features(theme::tabular())
            .whitespace_nowrap()
            .cursor_pointer()
            .hover(move |style| style.bg(p.control_hover))
            .aria_label(label("tasksTimeline.rangeEnd"))
            .tooltip({
                let tip = label("tasksTimeline.rangeEnd");
                move |window, cx| widgets::tooltip(tip.clone(), window, cx)
            })
            .child(
                div()
                    .text_size(theme::font(8.))
                    .line_height(px(10.))
                    .text_color(p.faint)
                    .child(end_date),
            )
            .child(div().line_height(px(10.)).child(end_time))
            .child(anchor_probe("task-range-end", self.nav.anchors.clone()))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    cx.stop_propagation();
                    this.open_range_picker(RangeEnd::End, window, cx);
                }),
            )
            .on_click(cx.listener(|this, _, window, cx| {
                this.open_range_picker(RangeEnd::End, window, cx);
            }));
        let follow_enabled = self.tasks.range_follow_latest.unwrap_or(true);
        let follow_tip = label(if follow_enabled {
            "tasksTimeline.followLatestOn"
        } else {
            "tasksTimeline.followLatestOff"
        });
        let follow_toggle = div()
            .id("task-range-follow-latest")
            .absolute()
            .top(px(1.))
            .left(relative(end_frac))
            .ml(px(-9.))
            .size(px(18.))
            .rounded(px(4.))
            .border_1()
            .border_color(if follow_enabled {
                p.accent.opacity(0.7)
            } else {
                p.stroke
            })
            .bg(if follow_enabled {
                p.accent.opacity(0.2)
            } else {
                p.control_face.opacity(0.85)
            })
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .hover(move |style| {
                style.bg(if follow_enabled {
                    p.accent.opacity(0.3)
                } else {
                    p.control_hover
                })
            })
            .aria_label(follow_tip.clone())
            .tooltip({
                let tip = follow_tip.clone();
                move |window, cx| widgets::tooltip(tip.clone(), window, cx)
            })
            .child(
                icon(
                    "FollowLatestIcon",
                    if follow_enabled { p.accent } else { p.faint },
                )
                .size(px(11.)),
            )
            .child(anchor_probe(
                "task-range-follow-latest",
                self.nav.anchors.clone(),
            ))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|_this, _event: &MouseDownEvent, _window, cx| {
                    cx.stop_propagation();
                }),
            )
            .on_click(cx.listener(|this, _, _, cx| {
                let enabled = !this.tasks.range_follow_latest.unwrap_or(true);
                this.tasks.range_follow_latest = Some(enabled);
                this.prefs.set("taskRangeFollowLatest", enabled);
                cx.notify();
            }));
        track = track.child(start_chip).child(end_chip).child(follow_toggle);
        let bounds_down = bounds.clone();
        let bounds_move = bounds.clone();
        let snap_points_move = snap_points.clone();
        track = track
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    let Some(bounds) = bounds_down.get() else {
                        return;
                    };
                    let x = f32::from(event.position.x - bounds.left());
                    let width = f32::from(bounds.size.width).max(1.);
                    let fraction = (x / width).clamp(0., 1.);
                    let at = full.at_fraction(fraction);
                    let overview = this.held.task_overview.get().cloned().unwrap_or_default();
                    let current = this
                        .timeline_window(&overview)
                        .unwrap_or(full)
                        .clamped_within(&full);
                    let left_x = full.fraction_at(current.start_ms) * width;
                    let right_x = full.fraction_at(current.end_ms) * width;
                    let handle = 10.;
                    let kind = if (x - right_x).abs() <= handle {
                        RangeDragKind::Right
                    } else if (x - left_x).abs() <= handle {
                        RangeDragKind::Left
                    } else if x > left_x && x < right_x {
                        RangeDragKind::Move
                    } else {
                        RangeDragKind::Select
                    };
                    this.begin_range_drag(kind, at, full, min_span, cx);
                }),
            )
            .on_mouse_move(cx.listener(move |this, event: &MouseMoveEvent, _, cx| {
                this.range_drag_move(
                    event.position,
                    full,
                    bounds_move.get(),
                    min_span,
                    snap_points_move.as_slice(),
                    cx,
                );
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| this.end_range_drag(cx)),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| this.end_range_drag(cx)),
            );
        let directory = div()
            .w(px(directory_width))
            .flex_shrink_0()
            .h(px(58.))
            .flex()
            .flex_row()
            .items_center()
            .pl(px(10.))
            .pr(px(6.))
            .border_r_1()
            .border_color(p.stroke)
            .bg(p.layer)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(theme::font(10.5))
                    .font_weight(theme::LABEL_WEIGHT)
                    .text_color(p.muted)
                    .child(label("tasksTimeline.rangeTitle")),
            );
        let right = div()
            .relative()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_row()
            .h(px(58.))
            .child(track)
            .child(div().w(px(tasks_charts::AXIS_WIDTH)).flex_shrink_0())
            .child(div().w(px(scrollbar::SIZE)).flex_shrink_0());
        let range_dragging = self.tasks.range_drag.is_some();
        let drag_kind = self.tasks.range_drag.map(|drag| drag.kind);
        let drag_cursor = match drag_kind {
            Some(RangeDragKind::Left | RangeDragKind::Right | RangeDragKind::Select) => {
                CursorStyle::ResizeLeftRight
            }
            Some(RangeDragKind::Move) => CursorStyle::ClosedHand,
            None => CursorStyle::Arrow,
        };
        let drag_capture = range_dragging.then(|| {
            let desktop = cx.entity().downgrade();
            let moving = desktop.clone();
            let move_bounds = bounds.clone();
            let snap_points_capture = snap_points.clone();
            canvas(
                |bounds, _, _| bounds,
                move |_, _, window, _| {
                    window.set_window_cursor_style(drag_cursor);
                    let moving = moving.clone();
                    let move_bounds = move_bounds.clone();
                    let snap_points_capture = snap_points_capture.clone();
                    window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                        if phase == DispatchPhase::Capture {
                            let _ = moving.update(cx, |this, cx| {
                                this.range_drag_move(
                                    event.position,
                                    full,
                                    move_bounds.get(),
                                    min_span,
                                    snap_points_capture.as_slice(),
                                    cx,
                                );
                            });
                        }
                    });
                    let ending = desktop.clone();
                    window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                        if phase == DispatchPhase::Capture && event.button == MouseButton::Left {
                            let _ = ending.update(cx, |this, cx| this.end_range_drag(cx));
                        }
                    });
                },
            )
            .absolute()
            .size_0()
        });
        div()
            .relative()
            .flex()
            .flex_row()
            .border_b_1()
            .border_color(p.stroke)
            .child(
                canvas(
                    move |bounds, _, _| {
                        row_bounds.set(Some(bounds));
                        bounds
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0(),
            )
            .child(directory)
            .child(right)
            .children(drag_capture)
            .into_any_element()
    }

    fn range_picker_popup(
        &mut self,
        _surface: Bounds<Pixels>,
        row: Bounds<Pixels>,
        directory_width: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let p = self.nav.palette;
        let end = self.tasks.range_picker?;
        let overview = self.held.task_overview.get().cloned().unwrap_or_default();
        let full = Self::full_task_window(&overview)?;
        let current = self
            .timeline_window(&overview)
            .unwrap_or(full)
            .clamped_within(&full);
        let key = match end {
            RangeEnd::Start => "taskRangeStartDraft",
            RangeEnd::End => "taskRangeEndDraft",
        };
        let value = match end {
            RangeEnd::Start => current.start_ms,
            RangeEnd::End => current.end_ms,
        };
        let input = self.inline_input(
            key,
            &format_local_seconds(value),
            |this, window, cx| this.apply_range_picker(window, cx),
            window,
            cx,
        );
        let title = label(match end {
            RangeEnd::Start => "tasksTimeline.rangePickStart",
            RangeEnd::End => "tasksTimeline.rangePickEnd",
        });
        let draft_text = input.read(cx).value().to_owned();
        let draft_ms = parse_local_seconds(&draft_text).unwrap_or(value);
        let selected = local_parts(draft_ms).unwrap_or((1970, 1, 1, 0, 0, 0));
        let (selected_year, selected_month, selected_day, ..) = selected;
        let (display_year, display_month) = self
            .tasks
            .range_picker_month
            .unwrap_or((selected_year, selected_month));
        let month_label = div()
            .font_family(theme::mono_font())
            .text_size(theme::font(10.5))
            .text_color(p.muted)
            .child(format!("{display_year:04}-{display_month:02}"));
        let month_nav =
            |label_text: &'static str, anchor: &'static str, delta: i32, cx: &mut Context<Self>| {
                div()
                    .id(anchor)
                    .size(px(20.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(3.))
                    .border_1()
                    .border_color(p.stroke)
                    .bg(p.control_face)
                    .text_size(theme::font(11.))
                    .text_color(p.muted)
                    .cursor_pointer()
                    .hover(move |style| style.bg(p.control_hover).text_color(p.ink))
                    .child(label_text)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let (year, month) = this
                            .tasks
                            .range_picker_month
                            .unwrap_or((display_year, display_month));
                        this.tasks.range_picker_month = Some(shift_month(year, month, delta));
                        cx.notify();
                    }))
            };
        let month_row = div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .child(month_nav("‹", "task-range-prev-month", -1, cx))
            .child(month_label)
            .child(month_nav("›", "task-range-next-month", 1, cx));
        let weekday_labels = label("history.picker.weekdays");
        let weekday_row =
            div()
                .flex()
                .flex_row()
                .children(weekday_labels.split_whitespace().take(7).map(|name| {
                    div()
                        .w(px(42.))
                        .flex()
                        .justify_center()
                        .text_size(theme::font(8.5))
                        .text_color(p.faint)
                        .child(name.to_owned())
                }));
        let leading = first_weekday_offset(display_year, display_month);
        let days = days_in_month(display_year, display_month) as usize;
        let weeks = (leading + days).div_ceil(7).max(5);
        let anchors = self.nav.anchors.clone();
        let mut day_grid = div().flex().flex_col().gap(px(1.));
        for week in 0..weeks {
            let mut day_row = div().flex().flex_row();
            for column in 0..7 {
                let index = week * 7 + column;
                if index < leading || index >= leading + days {
                    day_row = day_row.child(div().w(px(42.)).h(px(20.)));
                    continue;
                }
                let day = (index - leading + 1) as u8;
                let is_selected = display_year == selected_year
                    && display_month == selected_month
                    && day == selected_day;
                let day_input = input.clone();
                let mut cell = div()
                    .id(SharedString::from(format!(
                        "task-range-day-{display_year}-{display_month}-{day}"
                    )))
                    .relative()
                    .w(px(42.))
                    .h(px(20.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(3.))
                    .font_family(theme::mono_font())
                    .font_features(theme::tabular())
                    .text_size(theme::font(10.))
                    .cursor_pointer();
                if is_selected {
                    cell = cell
                        .bg(p.accent.opacity(0.28))
                        .border_1()
                        .border_color(p.accent.opacity(0.85))
                        .text_color(p.ink);
                } else {
                    cell = cell
                        .text_color(p.muted)
                        .hover(move |style| style.bg(p.control_hover).text_color(p.ink));
                }
                day_row = day_row.child(cell.child(format!("{day}")).child(anchor_probe(
                    SharedString::from(format!("task-range-day-{display_year}-{display_month}-{day}")),
                    anchors.clone(),
                )).on_click(cx.listener(
                    move |this, _, window, cx| {
                        let base_text = day_input.read(cx).value().to_owned();
                        let base = parse_local_seconds(&base_text).unwrap_or(value);
                        let (_, _, _, hour, minute, second) = local_parts(base)
                            .unwrap_or((display_year, display_month, day, 0, 0, 0));
                        let text = format!(
                            "{display_year:04}-{display_month:02}-{day:02} {hour:02}:{minute:02}:{second:02}"
                        );
                        if let Some(next) = parse_local_seconds(&text) {
                            day_input.update(cx, |state, cx| {
                                state.set_value(format_local_seconds(next), window, cx)
                            });
                        }
                        this.tasks.range_picker_invalid = false;
                        this.tasks.range_picker_month = Some((display_year, display_month));
                        cx.notify();
                    },
                )));
            }
            day_grid = day_grid.child(day_row);
        }
        let calendar = div()
            .flex()
            .flex_col()
            .gap(px(2.))
            .p(px(4.))
            .rounded(px(5.))
            .border_1()
            .border_color(p.stroke)
            .bg(p.chart_surface.opacity(0.75))
            .child(month_row)
            .child(weekday_row)
            .child(day_grid);
        let steps = [
            ("tasksTimeline.rangeMinusDay", -86_400_000i64),
            ("tasksTimeline.rangeMinusHour", -3_600_000),
            ("tasksTimeline.rangeMinusMinute", -600_000),
            ("tasksTimeline.rangePlusMinute", 600_000),
            ("tasksTimeline.rangePlusHour", 3_600_000),
            ("tasksTimeline.rangePlusDay", 86_400_000),
        ];
        let viewport = window.viewport_size();
        let popup_width = 320.;
        let row_left = f32::from(row.left());
        let row_width = f32::from(row.size.width);
        let viewport_width = f32::from(viewport.width);
        let left = match end {
            RangeEnd::Start => row_left + directory_width + 4.,
            RangeEnd::End => {
                row_left + row_width - scrollbar::SIZE - tasks_charts::AXIS_WIDTH - popup_width
            }
        }
        .clamp(0., (viewport_width - popup_width).max(0.));
        let top = (f32::from(row.bottom()) - 4.).min((f32::from(viewport.height) - 350.).max(0.));
        let panel =
            div()
                .id("task-range-popup")
                .absolute()
                .left(px(left))
                .top(px(top))
                .w(px(popup_width))
                .p(px(8.))
                .rounded(px(7.))
                .border_1()
                .border_color(p.stroke_strong)
                .bg(p.raised)
                .occlude()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                    if event.keystroke.key == "escape" {
                        this.tasks.range_picker = None;
                        this.tasks.range_picker_invalid = false;
                        cx.stop_propagation();
                        cx.notify();
                    }
                }))
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(
                    div()
                        .text_size(theme::font(11.5))
                        .font_weight(theme::LABEL_WEIGHT)
                        .text_color(p.muted)
                        .child(title),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(4.))
                        .child(self.text_field(
                            &input,
                            widgets::input(&input),
                            label("tasksTimeline.rangeInputPlaceholder").into(),
                            true,
                            window,
                            cx,
                        ))
                        .when(self.tasks.range_picker_invalid, |column| {
                            column.child(
                                div()
                                    .text_size(theme::font(10.))
                                    .text_color(p.danger)
                                    .child(label("tasksTimeline.rangeInvalid")),
                            )
                        }),
                )
                .child(calendar)
                .child(div().flex().flex_row().flex_wrap().gap(px(5.)).children(
                    steps.into_iter().map(|(key, delta)| {
                        let input = input.clone();
                        div()
                            .id(SharedString::from(format!("task-range-step-{key}")))
                            .h(px(22.))
                            .px(px(6.))
                            .flex()
                            .items_center()
                            .rounded(px(4.))
                            .border_1()
                            .border_color(p.stroke)
                            .bg(p.control_face)
                            .text_size(theme::font(10.))
                            .text_color(p.muted)
                            .cursor_pointer()
                            .hover(move |style| style.bg(p.control_hover).text_color(p.ink))
                            .child(label(key))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                let current = input.read(cx).value().to_owned();
                                let base = parse_local_seconds(&current).unwrap_or(value);
                                let next = format_local_seconds(base.saturating_add(delta));
                                input.update(cx, |state, cx| state.set_value(next, window, cx));
                                this.tasks.range_picker_invalid = false;
                                cx.notify();
                            }))
                    }),
                ))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .justify_end()
                        .gap(px(6.))
                        .child(self.timeline_button(
                            "task-range-cancel",
                            label("common.cancel"),
                            60.,
                            None,
                            cx.listener(|this, _, _, cx| {
                                this.tasks.range_picker = None;
                                this.tasks.range_picker_invalid = false;
                                cx.notify();
                            }),
                        ))
                        .child(self.timeline_button(
                            "task-range-apply",
                            label("tasksTimeline.rangeApply"),
                            60.,
                            None,
                            cx.listener(|this, _, window, cx| {
                                this.apply_range_picker(window, cx);
                            }),
                        )),
                );
        let layer = div()
            .id("task-range-picker-layer")
            .relative()
            .w(viewport.width)
            .h(viewport.height)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.tasks.range_picker = None;
                    this.tasks.range_picker_invalid = false;
                    cx.notify();
                }),
            )
            .child(panel);
        Some(
            deferred(
                gpui_kit::gpui::anchored()
                    .position(gpui_kit::gpui::point(px(0.), px(0.)))
                    .child(layer),
            )
            .with_priority(gpui_kit::base::POPUP_PRIORITY - 1)
            .into_any_element(),
        )
    }

    fn open_range_picker(&mut self, end: RangeEnd, window: &mut Window, cx: &mut Context<Self>) {
        let overview = self.held.task_overview.get().cloned().unwrap_or_default();
        let Some(full) = Self::full_task_window(&overview) else {
            return;
        };
        let current = self
            .timeline_window(&overview)
            .unwrap_or(full)
            .clamped_within(&full);
        let (key, value) = match end {
            RangeEnd::Start => ("taskRangeStartDraft", current.start_ms),
            RangeEnd::End => ("taskRangeEndDraft", current.end_ms),
        };
        let text = format_local_seconds(value);
        self.tasks.range_picker = Some(end);
        self.tasks.range_picker_month = local_parts(value).map(|(year, month, ..)| (year, month));
        self.tasks.range_picker_invalid = false;
        self.tasks.range_drag = None;
        if let Some(input) = self.overlay.inputs.get(key).cloned() {
            input.update(cx, |state, cx| state.set_value(text, window, cx));
        } else {
            self.inline_input(
                key,
                &text,
                |this, window, cx| this.apply_range_picker(window, cx),
                window,
                cx,
            );
        }
        if let Some(input) = self.overlay.inputs.get(key).cloned() {
            input.update(cx, |state, cx| state.focus(window, cx));
        }
        cx.notify();
    }

    fn apply_range_picker(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let Some(end) = self.tasks.range_picker else {
            return;
        };
        let key = match end {
            RangeEnd::Start => "taskRangeStartDraft",
            RangeEnd::End => "taskRangeEndDraft",
        };
        let Some(input) = self.overlay.inputs.get(key).cloned() else {
            return;
        };
        let text = input.read(cx).value().to_owned();
        let Some(at) = parse_local_seconds(&text) else {
            self.tasks.range_picker_invalid = true;
            cx.notify();
            return;
        };
        let overview = self.held.task_overview.get().cloned().unwrap_or_default();
        let Some(full) = Self::full_task_window(&overview) else {
            return;
        };
        let current = self
            .timeline_window(&overview)
            .unwrap_or(full)
            .clamped_within(&full);
        let min_span = TimeWindow::MIN_SPAN_MS.min(full.span_ms());
        let (start, end_ms) = match end {
            RangeEnd::Start => {
                let upper = current.end_ms.saturating_sub(min_span).max(full.start_ms);
                (at.clamp(full.start_ms, upper), current.end_ms)
            }
            RangeEnd::End => {
                let lower = current.start_ms.saturating_add(min_span).min(full.end_ms);
                (current.start_ms, at.clamp(lower, full.end_ms))
            }
        };
        self.tasks.timeline_start = Some(start);
        self.tasks.timeline_end = Some(end_ms);
        self.tasks.range_mode = TaskRangeMode::Manual;
        self.tasks.follow_now = false;
        self.tasks.range_picker = None;
        self.tasks.range_picker_invalid = false;
        cx.notify();
    }

    fn timeline_button(
        &self,
        id: &'static str,
        text: impl Into<SharedString>,
        width: f32,
        tip: Option<String>,
        on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> AnyElement {
        let p = self.nav.palette;
        let mut control = div()
            .id(id)
            .relative()
            .w(px(width))
            .h(px(26.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(5.))
            .border_1()
            .border_color(p.stroke)
            .bg(p.control_face)
            .text_size(theme::font(11.5))
            .text_color(p.muted)
            .cursor_pointer()
            .hover(move |style| style.bg(p.control_hover).text_color(p.ink))
            .on_click(on_click);
        if let Some(tip) = tip {
            control = control
                .aria_label(tip.clone())
                .tooltip(move |window, cx| widgets::tooltip(tip.clone(), window, cx));
        }
        control
            .child(text.into())
            .child(anchor_probe(id, self.nav.anchors.clone()))
            .into_any_element()
    }

    fn range_mode_controls(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.nav.palette;
        let auto_active = self.tasks.range_mode == TaskRangeMode::Auto;
        let anchors = self.nav.anchors.clone();
        let mode_control =
            |id: &'static str, text: String, active: bool, tip: String, on_click: ModeClick| {
                let mut button = div()
                    .id(id)
                    .relative()
                    .w(px(40.))
                    .h(px(28.))
                    .flex_shrink_0()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_center()
                    .rounded(px(4.))
                    .border_1()
                    .border_color(if active {
                        p.accent.opacity(0.8)
                    } else {
                        p.stroke
                    })
                    .bg(if active {
                        p.accent.opacity(0.18)
                    } else {
                        p.control_face
                    })
                    .text_size(theme::font(12.))
                    .line_height(px(16.))
                    .text_color(if active { p.ink } else { p.muted })
                    .cursor_pointer()
                    .hover(move |style| style.bg(p.control_hover))
                    .on_click(move |event, window, app| on_click(event, window, app));
                button = button
                    .aria_label(tip.clone())
                    .tooltip(move |window, cx| widgets::tooltip(tip.clone(), window, cx));
                button
                    .child(text)
                    .child(anchor_probe(id, anchors.clone()))
                    .into_any_element()
            };
        div()
            .id("task-range-modes")
            .flex_shrink_0()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(6.))
            .on_mouse_move(cx.listener(|this, _, _, cx| {
                cx.stop_propagation();
                this.clear_timeline_cursor(cx);
            }))
            .child(mode_control(
                "task-range-mode-auto",
                label("tasksTimeline.rangeAuto"),
                auto_active,
                label("tasksTimeline.rangeHint"),
                Rc::new(cx.listener(|this, _, _, cx| {
                    let overview = this.held.task_overview.get().cloned().unwrap_or_default();
                    this.fit_task_window(&overview);
                    this.tasks.range_picker = None;
                    this.tasks.range_picker_invalid = false;
                    this.tasks.range_drag = None;
                    cx.notify();
                })),
            ))
            .child(mode_control(
                "task-range-mode-manual",
                label("tasksTimeline.rangeManual"),
                !auto_active,
                label("tasksTimeline.rangeDragHint"),
                Rc::new(cx.listener(|this, _, _, cx| {
                    let overview = this.held.task_overview.get().cloned().unwrap_or_default();
                    if let Some(full) = Self::full_task_window(&overview) {
                        let current = this
                            .timeline_window(&overview)
                            .unwrap_or(full)
                            .clamped_within(&full);
                        this.tasks.timeline_start = Some(current.start_ms);
                        this.tasks.timeline_end = Some(current.end_ms);
                    }
                    this.tasks.range_mode = TaskRangeMode::Manual;
                    this.tasks.follow_now = false;
                    cx.notify();
                })),
            ))
            .into_any_element()
    }

    fn timeline_icon_button(
        &self,
        id: &'static str,
        glyph: &'static str,
        tip: Option<String>,
        on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> AnyElement {
        let p = self.nav.palette;
        let compact = id == "task-track-order-direction";
        let mut control = div()
            .id(id)
            .relative()
            .w(px(if compact { 24. } else { 28. }))
            .h(px(26.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(5.))
            .border_1()
            .border_color(p.stroke)
            .bg(p.control_face)
            .text_color(p.muted)
            .cursor_pointer()
            .hover(move |style| style.bg(p.control_hover).text_color(p.ink))
            .on_click(on_click);
        if let Some(tip) = tip {
            control = control
                .aria_label(tip.clone())
                .tooltip(move |window, cx| widgets::tooltip(tip.clone(), window, cx));
        }
        control
            .child(icon(glyph, p.muted).size(px(17.)))
            .child(anchor_probe(id, self.nav.anchors.clone()))
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn timeline_row(
        &self,
        id: SharedString,
        indent: f32,
        name: String,
        detail: String,
        geometry: Option<(f32, f32)>,
        phase_segments: Vec<(f32, f32)>,
        chosen: bool,
        color: Hsla,
        directory_width: f32,
        plot_width: f32,
        task_id: u64,
        process_key: Option<(u32, i64)>,
        edge_times: Option<(i64, i64)>,
        tip: Option<String>,
        bar_hits: Rc<RefCell<BarHits>>,
        on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> AnyElement {
        let p = self.nav.palette;
        let is_process = process_key.is_some();
        let anchor = id.clone();
        let bar_anchor = SharedString::from(format!("timeline-bar-{id}"));
        let mut row = div()
            .id(id)
            .h(px(22.))
            .flex()
            .flex_row()
            .items_center()
            .hover(move |style| style.bg(p.hover.opacity(0.3)))
            .on_click(on_click);
        let mut directory = div()
            .id(SharedString::from(format!("timeline-directory-{anchor}")))
            .relative()
            .w(px(directory_width))
            .flex_shrink_0()
            .h_full()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(6.))
            .pl(px(8. + indent))
            .pr(px(8.))
            .border_r_1()
            .border_color(p.stroke)
            .when(chosen, |directory| {
                directory.child(
                    div()
                        .absolute()
                        .left_0()
                        .top(px(3.))
                        .bottom(px(3.))
                        .w(px(2.))
                        .rounded_r(px(1.))
                        .bg(p.accent.opacity(0.85)),
                )
            })
            .child(div().size(px(5.)).rounded_full().bg(color).flex_shrink_0())
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .truncate()
                            .text_size(theme::font(if is_process { 10. } else { 10.5 }))
                            .line_height(px(12.))
                            .font_family(if is_process {
                                theme::mono_font()
                            } else {
                                theme::display_font()
                            })
                            .font_weight(if chosen && !is_process {
                                theme::LABEL_WEIGHT
                            } else {
                                FontWeight::NORMAL
                            })
                            .text_color(if chosen {
                                p.ink
                            } else if is_process {
                                p.muted.opacity(0.92)
                            } else {
                                color.opacity(0.9)
                            })
                            .child(name),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_size(theme::font(8.5))
                            .line_height(px(10.))
                            .when(detail.starts_with("PID "), |detail_text| {
                                detail_text.font_family(theme::mono_font())
                            })
                            .font_features(theme::tabular())
                            .text_color(if detail.starts_with("PID ") {
                                p.faint.opacity(0.82)
                            } else {
                                p.accent.opacity(0.68)
                            })
                            .child(detail),
                    ),
            )
            .child(anchor_probe(anchor, self.nav.anchors.clone()));
        if let Some(tip) = tip {
            directory =
                directory.tooltip(move |window, cx| widgets::tooltip(tip.clone(), window, cx));
        }
        row = row.child(directory).child(
            div()
                .relative()
                .flex_1()
                .min_w_0()
                .h_full()
                .overflow_hidden()
                .border_b_1()
                .border_color(p.stroke.opacity(0.28))
                .children(geometry.map(|(left, width)| {
                    let visible_width = width * plot_width.max(80.);
                    let show_edges = edge_times.is_some()
                        && visible_width >= 132.
                        && left > 0.005
                        && left + width < 0.995;
                    let show_duration = !show_edges && visible_width >= 42.;
                    let duration_text =
                        edge_times.map(|(start, end)| format_duration(end.saturating_sub(start)));
                    let start_text = edge_times.map(|(start, _)| clock(start));
                    let end_text = edge_times.map(|(_, end)| clock(end));
                    let bar = div()
                        .absolute()
                        .top(px(4.))
                        .h(px(13.))
                        .left(relative(left))
                        .w(relative(width.max(0.002)))
                        .min_w(px(4.))
                        .rounded(px(5.))
                        .bg(linear_gradient(
                            90.,
                            linear_color_stop(color.opacity(if chosen { 0.46 } else { 0.25 }), 0.),
                            linear_color_stop(color.opacity(if chosen { 0.27 } else { 0.13 }), 1.),
                        ))
                        .border_1()
                        .border_color(color.opacity(if chosen { 0.82 } else { 0.4 }))
                        .child(
                            canvas(
                                |bounds, _, _| bounds,
                                move |bounds, _, window, _| {
                                    paint_diagonal_hatch(window, bounds, color);
                                },
                            )
                            .absolute()
                            .inset_0(),
                        )
                        .when(show_duration, |bar| {
                            bar.child(
                                div()
                                    .absolute()
                                    .inset_0()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .overflow_hidden()
                                    .text_size(theme::font(8.))
                                    .font_weight(theme::LABEL_WEIGHT)
                                    .font_features(theme::tabular())
                                    .text_color(p.ink.opacity(0.86))
                                    .whitespace_nowrap()
                                    .child(duration_text.unwrap_or_default()),
                            )
                        })
                        .when(show_edges, |bar| {
                            bar.child(
                                div()
                                    .absolute()
                                    .left(px(4.))
                                    .top(px(0.))
                                    .text_size(theme::font(8.))
                                    .font_weight(theme::LABEL_WEIGHT)
                                    .font_features(theme::tabular())
                                    .line_height(px(11.))
                                    .text_color(p.ink.opacity(0.86))
                                    .whitespace_nowrap()
                                    .child(start_text.unwrap_or_default()),
                            )
                            .child(
                                div()
                                    .absolute()
                                    .right(px(4.))
                                    .top(px(0.))
                                    .text_size(theme::font(8.))
                                    .font_weight(theme::LABEL_WEIGHT)
                                    .font_features(theme::tabular())
                                    .line_height(px(11.))
                                    .text_color(p.ink.opacity(0.86))
                                    .whitespace_nowrap()
                                    .child(end_text.unwrap_or_default()),
                            )
                        });
                    let hit_anchor = bar_anchor.clone();
                    let hits = bar_hits.clone();
                    bar.child(anchor_probe(hit_anchor, self.nav.anchors.clone()))
                        .child(
                            canvas(
                                move |bounds, _, _| {
                                    hits.borrow_mut().insert(
                                        (task_id, process_key),
                                        BarHit {
                                            left: f32::from(bounds.left()),
                                            top: f32::from(bounds.top()),
                                            right: f32::from(bounds.right()),
                                            bottom: f32::from(bounds.bottom()),
                                            task_id,
                                            process_key,
                                        },
                                    );
                                },
                                |_, _, _, _| {},
                            )
                            .absolute()
                            .inset_0(),
                        )
                }))
                .children(phase_segments.into_iter().skip(1).filter_map(|(left, _)| {
                    (left > 0.001 && left < 0.999).then_some(
                        div()
                            .absolute()
                            .top(px(4.))
                            .h(px(13.))
                            .left(relative(left))
                            .w(px(1.))
                            .bg(p.layer.opacity(0.85)),
                    )
                })),
        );
        row.into_any_element()
    }

    fn timeline_events(&self, window: &TimeWindow, task: &TaskView) -> AnyElement {
        const PREVIEW_LIMIT: usize = 80;

        struct Observation {
            at: i64,
            kind: &'static str,
            detail: String,
            color: Hsla,
        }

        let p = self.nav.palette;
        let mut events = Vec::new();
        for phase in &task.phases {
            if window
                .interval(phase.started_at, phase.started_at)
                .is_some()
            {
                events.push(Observation {
                    at: phase.started_at,
                    kind: "tasksTimeline.phaseStarted",
                    detail: phase.name.clone(),
                    color: p.accent,
                });
            }
        }
        for process in &task.processes {
            let name = if process.name.is_empty() {
                argus_core::tr!("history.table.pid", pid = process.pid)
            } else {
                format!("{} · PID {}", process.name, process.pid)
            };
            if window
                .interval(process.first_seen, process.first_seen)
                .is_some()
            {
                events.push(Observation {
                    at: process.first_seen,
                    kind: "tasksTimeline.processStarted",
                    detail: name.clone(),
                    color: p.muted,
                });
            }
            if process.last_seen > process.first_seen
                && window
                    .interval(process.last_seen, process.last_seen)
                    .is_some()
            {
                events.push(Observation {
                    at: process.last_seen,
                    kind: "tasksTimeline.processEndedObserved",
                    detail: name,
                    color: p.faint,
                });
            }
        }
        events.sort_by_key(|event| event.at);
        let total = events.len();
        let mut log = div()
            .id("timeline-event-log")
            .max_h(px(174.))
            .overflow_y_scroll()
            .px(px(10.))
            .pb(px(6.));
        if events.is_empty() {
            log = log.child(
                div()
                    .py(px(8.))
                    .text_size(theme::font(11.))
                    .text_color(p.faint)
                    .child(label("tasksTimeline.noEventsInRange")),
            );
        } else {
            log = log.child(
                div()
                    .flex()
                    .flex_row()
                    .gap(px(10.))
                    .py(px(4.))
                    .text_size(theme::font(9.5))
                    .text_color(p.faint)
                    .child(
                        div()
                            .w(px(116.))
                            .flex_shrink_0()
                            .child(label("tasksTimeline.eventTime")),
                    )
                    .child(
                        div()
                            .w(px(82.))
                            .flex_shrink_0()
                            .child(label("tasksTimeline.eventType")),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(label("tasksTimeline.eventDetail")),
                    ),
            );
            for event in events.into_iter().take(PREVIEW_LIMIT) {
                log = log.child(
                    div()
                        .flex()
                        .flex_row()
                        .gap(px(10.))
                        .py(px(3.))
                        .border_t_1()
                        .border_color(p.stroke.opacity(0.35))
                        .text_size(theme::font(10.5))
                        .child(
                            div()
                                .w(px(116.))
                                .flex_shrink_0()
                                .font_features(theme::tabular())
                                .text_color(p.faint)
                                .child(clock_with_date(event.at)),
                        )
                        .child(
                            div()
                                .w(px(82.))
                                .flex_shrink_0()
                                .truncate()
                                .text_color(event.color)
                                .child(label(event.kind)),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_color(p.muted)
                                .child(event.detail),
                        ),
                );
            }
        }
        div()
            .flex()
            .flex_col()
            .border_t_1()
            .border_color(p.stroke)
            .bg(p.background.opacity(0.12))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(10.))
                    .px(px(10.))
                    .py(px(6.))
                    .child(
                        div()
                            .text_size(theme::font(11.))
                            .font_weight(theme::LABEL_WEIGHT)
                            .text_color(p.muted)
                            .child(label("tasksTimeline.eventLog")),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(theme::font(9.5))
                            .text_color(p.faint)
                            .child(label("tasksTimeline.eventRangeHint")),
                    ),
            )
            .child(log)
            .when(total > PREVIEW_LIMIT, |this| {
                this.child(
                    div()
                        .px(px(10.))
                        .pb(px(6.))
                        .text_size(theme::font(10.))
                        .text_color(p.faint)
                        .child(argus_core::tr!(
                            "tasksTimeline.eventDisplayLimited",
                            total = total,
                            shown = PREVIEW_LIMIT
                        )),
                )
            })
            .into_any_element()
    }

    fn task_toolbar(&mut self, overview: &TaskOverview, cx: &mut Context<Self>) -> AnyElement {
        let active = self.tasks.selected.and_then(|id| {
            overview
                .tasks
                .iter()
                .find(|task| task.id == id && task.status == TaskStatus::Active)
                .map(|task| task.id)
        });
        let mut bar = div()
            .w_full()
            .flex()
            .flex_row()
            .flex_wrap()
            .gap(px(8.))
            .child(
                self.btn_small(
                    "task-new-ai",
                    label("tasksTimeline.newAi"),
                    Some("PlusIcon"),
                    Tone::Accent,
                )
                .on_click(cx.listener(|this, _, window, cx| {
                    this.task_command(
                        AppCommand::StartTask {
                            title: None,
                            kind: TaskKind::Ai,
                            roots: vec![],
                        },
                        window,
                        cx,
                    );
                })),
            )
            .child(
                self.btn_small(
                    "task-new-engineering",
                    label("tasksTimeline.newEngineering"),
                    Some("PlusIcon"),
                    Tone::Plain,
                )
                .on_click(cx.listener(|this, _, window, cx| {
                    this.task_command(
                        AppCommand::StartTask {
                            title: None,
                            kind: TaskKind::Engineering,
                            roots: vec![],
                        },
                        window,
                        cx,
                    );
                })),
            );
        if let Some(id) = active {
            bar = bar
                .child(
                    self.btn_small(
                        "task-phase",
                        label("tasksTimeline.nextPhase"),
                        Some("TimerIcon"),
                        Tone::Plain,
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.task_command(
                            AppCommand::TaskPhase {
                                task_id: id,
                                name: None,
                            },
                            window,
                            cx,
                        );
                    })),
                )
                .child(
                    self.btn_small(
                        "task-attach",
                        label("tasksTimeline.attachProcess"),
                        Some("PlusIcon"),
                        Tone::Plain,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.tasks.picker_open = !this.tasks.picker_open;
                        cx.notify();
                    })),
                )
                .child(
                    self.btn_small("task-end", label("tasksTimeline.end"), None, Tone::Plain)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.task_command(AppCommand::EndTask { task_id: id }, window, cx);
                        })),
                );
        }
        if let Some(id) = self.tasks.selected {
            let name = overview
                .tasks
                .iter()
                .find(|t| t.id == id)
                .map(|t| t.title.clone())
                .unwrap_or_default();
            bar = bar.child(
                self.btn_small(
                    "task-delete",
                    label("tasksTimeline.delete"),
                    Some("TrashIcon"),
                    Tone::Danger,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.tasks.confirm = Some(TaskConfirm::RemoveTask {
                        task_id: id,
                        name: name.clone(),
                    });
                    cx.notify();
                })),
            );
        }
        bar.into_any_element()
    }

    /// Bar shown when a task-delete or program-remove click needs a second
    /// confirmation before the destructive command runs. Mirrors the pattern
    /// used by `hardware::apps::confirm`: a tip-coloured strip with two
    /// buttons, one confirming (runs the command and clears `confirm`), one
    /// cancelling (clears `confirm` only).
    fn task_confirm_bar(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.nav.palette;
        let is_test = self.options.test;
        let anchors = self.nav.anchors.clone();
        let confirm = self.tasks.confirm.clone();
        let confirm_anchor = SharedString::from("task-delete-confirm");
        let cancel_anchor = SharedString::from("task-delete-cancel");
        let confirm_text = confirm
            .as_ref()
            .map(|c| match c {
                TaskConfirm::RemoveTask { name, .. } => {
                    tr!("tasksTimeline.confirmRemoveTask", name = name.as_str())
                }
                TaskConfirm::RemoveTaskProgram { rule } => {
                    tr!("tasksTimeline.confirmRemoveProgram", rule = rule.as_str())
                }
            })
            .unwrap_or_default();

        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(6.))
            .p(px(10.))
            .rounded(px(6.))
            .border_1()
            .border_color(p.io.opacity(0.6))
            .bg(p.tip)
            .child(
                div()
                    .text_size(theme::font(11.))
                    .text_color(p.ink)
                    .child(confirm_text),
            )
            .child(
                div()
                    .text_size(theme::font(10.))
                    .text_color(p.faint)
                    .child(label("tasksTimeline.confirmWarning")),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .gap(px(6.))
                    .child(
                        self.btn_small(
                            "task-delete-confirm",
                            label("tasksTimeline.confirmDelete"),
                            Some("TrashIcon"),
                            Tone::Danger,
                        )
                        .when(is_test, |button| {
                            button.child(crate::frontend::layout::anchor_probe(
                                confirm_anchor,
                                anchors.clone(),
                            ))
                        })
                        .on_click(cx.listener(
                            move |this, _, window, cx| {
                                let confirm = this.tasks.confirm.take();
                                cx.notify();
                                match confirm {
                                    Some(TaskConfirm::RemoveTask { task_id, .. }) => {
                                        this.task_command(
                                            AppCommand::RemoveTask { task_id },
                                            window,
                                            cx,
                                        );
                                    }
                                    Some(TaskConfirm::RemoveTaskProgram { rule }) => {
                                        this.task_command(
                                            AppCommand::RemoveTaskProgram { rule },
                                            window,
                                            cx,
                                        );
                                    }
                                    None => {}
                                }
                            },
                        )),
                    )
                    .child(
                        self.btn_small(
                            "task-delete-cancel",
                            label("hardware.apps.cancel"),
                            None,
                            Tone::Plain,
                        )
                        .when(is_test, |button| {
                            button.child(crate::frontend::layout::anchor_probe(
                                cancel_anchor,
                                anchors.clone(),
                            ))
                        })
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.tasks.confirm = None;
                            cx.notify();
                        })),
                    ),
            )
            .into_any_element()
    }

    fn empty_tasks(&self) -> AnyElement {
        let p = self.nav.palette;
        self.task_surface()
            .flex()
            .flex_col()
            .py(px(34.))
            .items_center()
            .gap(px(10.))
            .child(icon("TimerIcon", p.accent).size(px(26.)))
            .child(
                div()
                    .text_size(theme::font(15.))
                    .font_weight(theme::LABEL_WEIGHT)
                    .text_color(p.ink)
                    .child(label("tasksTimeline.emptyTitle")),
            )
            .child(
                div()
                    .max_w(px(600.))
                    .text_center()
                    .text_color(p.muted)
                    .child(label("tasksTimeline.emptyBody")),
            )
            .child(
                div()
                    .max_w(px(600.))
                    .text_center()
                    .text_size(theme::font(12.))
                    .text_color(p.faint)
                    .child(label("tasksTimeline.scopeNote")),
            )
            .into_any_element()
    }

    fn task_detail(&self, task: TaskView, cx: &mut Context<Self>) -> AnyElement {
        let p = self.nav.palette;
        let energy = &task.energy;
        let mut detail = self
            .task_surface()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(10.))
                    .child(
                        div()
                            .flex_1()
                            .text_size(theme::font(16.))
                            .font_weight(theme::LABEL_WEIGHT)
                            .text_color(p.ink)
                            .child(task.title.clone()),
                    )
                    .child(
                        div()
                            .text_size(theme::font(12.))
                            .text_color(p.muted)
                            .child(format_duration(task.duration_ms)),
                    ),
            )
            .child(
                div()
                    .text_size(theme::font(12.))
                    .text_color(p.faint)
                    .child(format!(
                        "{} · {} · {}",
                        status_text(task.status),
                        argus_core::tr!("tasksTimeline.samples", count = task.samples),
                        argus_core::tr!("tasksTimeline.gaps", count = task.gaps)
                    )),
            )
            .child(self.resource_grid(&task))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(5.))
                    .child(self.section_title(label("tasksTimeline.energyTitle")))
                    .child(self.energy_row(
                        label("tasksTimeline.estimatedCpu"),
                        format_energy(energy.estimated_cpu_joules, energy.cpu_measured),
                    ))
                    .child(self.energy_row(
                        label("tasksTimeline.estimatedGpu"),
                        format_energy(energy.estimated_gpu_joules, energy.gpu_measured),
                    ))
                    .child(self.energy_row(
                        label("tasksTimeline.observedCpu"),
                        format_energy(energy.observed_cpu_joules, energy.cpu_measured),
                    ))
                    .child(self.energy_row(
                        label("tasksTimeline.observedGpu"),
                        format_energy(energy.observed_gpu_joules, energy.gpu_measured),
                    ))
                    .child(
                        div()
                            .text_size(theme::font(11.))
                            .text_color(p.faint)
                            .child(label("tasksTimeline.energyNote")),
                    ),
            )
            .child(self.application_section(&task));
        if task.truncated {
            detail = detail.child(
                div()
                    .text_size(theme::font(11.))
                    .text_color(p.io)
                    .child(label("tasksTimeline.truncated")),
            );
        }
        if self.tasks.picker_open && task.status == TaskStatus::Active {
            detail = detail.child(self.process_picker(task.id, cx));
        }
        detail.into_any_element()
    }

    fn process_inspector(&self, task: &TaskView, process: &TrackedProcess) -> AnyElement {
        let p = self.nav.palette;
        let rows = [
            (
                label("tasksTimeline.processes"),
                if process.name.is_empty() {
                    argus_core::tr!("history.table.pid", pid = process.pid)
                } else {
                    format!("{} · PID {}", process.name, process.pid)
                },
            ),
            (
                label("tasksTimeline.observedRange"),
                format!(
                    "{} — {}",
                    clock_with_date(process.first_seen),
                    clock_with_date(process.last_seen)
                ),
            ),
            (
                label("tasksTimeline.cpuTime"),
                format!("{:.1} s", process.cpu_ms as f64 / 1000.0),
            ),
            (
                label("tasksTimeline.memoryPeak"),
                format_bytes(process.memory_peak_bytes),
            ),
            (
                label("tasksTimeline.diskTotal"),
                format_optional_bytes(optional_sum(
                    process.disk_read_bytes,
                    process.disk_write_bytes,
                )),
            ),
            (
                label("tasksTimeline.networkTotal"),
                format_optional_bytes(optional_sum(
                    process.network_received_bytes,
                    process.network_sent_bytes,
                )),
            ),
        ];
        self.task_surface()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(self.section_title(format!(
                "{} · {}",
                label("tasksTimeline.processes"),
                task.title
            )))
            .children(rows.into_iter().map(|(name, value)| {
                div()
                    .flex()
                    .flex_row()
                    .gap(px(12.))
                    .text_size(theme::font(11.))
                    .child(
                        div()
                            .w(px(110.))
                            .flex_shrink_0()
                            .text_color(p.faint)
                            .child(name),
                    )
                    .child(div().flex_1().min_w_0().text_color(p.ink).child(value))
            }))
            .when(
                process.path.as_deref().is_some_and(|path| !path.is_empty()),
                |this| {
                    this.child(
                        div()
                            .text_size(theme::font(10.))
                            .text_color(p.faint)
                            .child(process.path.clone().unwrap_or_default()),
                    )
                },
            )
            .child(
                div()
                    .text_size(theme::font(10.))
                    .text_color(p.faint)
                    .child(label("tasksTimeline.processAttribution")),
            )
            .into_any_element()
    }

    fn application_section(&self, task: &TaskView) -> AnyElement {
        let p = self.nav.palette;
        let totals = application_totals(&task.processes);
        div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(self.section_title(label("tasksTimeline.applications")))
            .children(totals.into_iter().take(100).map(|app| {
                let disk = optional_sum(app.disk_read_bytes, app.disk_write_bytes);
                let network = optional_sum(app.network_received_bytes, app.network_sent_bytes);
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .py(px(6.))
                    .border_t_1()
                    .border_color(p.stroke.opacity(0.55))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(10.))
                            .child(div().flex_1().min_w_0().text_color(p.ink).child(app.name))
                            .child(div().text_size(theme::font(11.)).text_color(p.faint).child(
                                argus_core::tr!(
                                    "tasksTimeline.processCount",
                                    count = app.instances
                                ),
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .gap_x(px(14.))
                            .gap_y(px(3.))
                            .text_size(theme::font(11.))
                            .text_color(p.muted)
                            .child(format!(
                                "{}: {:.1} s",
                                label("tasksTimeline.cpuTime"),
                                app.cpu_ms as f64 / 1000.0
                            ))
                            .child(format!(
                                "{}: {}",
                                label("tasksTimeline.memoryPeak"),
                                format_bytes(app.memory_peak_bytes)
                            ))
                            .child(format!(
                                "{}: {:.0} %·s",
                                label("tasksTimeline.gpuActivity"),
                                app.gpu_percent_seconds
                            ))
                            .child(format!(
                                "{}: {}",
                                label("tasksTimeline.diskTotal"),
                                format_optional_bytes(disk)
                            ))
                            .child(format!(
                                "{}: {}",
                                label("tasksTimeline.networkTotal"),
                                format_optional_bytes(network)
                            ))
                            .child(format!(
                                "{}: {}",
                                label("tasksTimeline.estimatedCpuShort"),
                                format_energy(app.estimated_cpu_joules, app.cpu_energy_measured)
                            ))
                            .child(format!(
                                "{}: {}",
                                label("tasksTimeline.estimatedGpuShort"),
                                format_energy(app.estimated_gpu_joules, app.gpu_energy_measured)
                            )),
                    )
            }))
            .into_any_element()
    }

    fn section_title(&self, text: String) -> Div {
        let p = self.nav.palette;
        div()
            .text_size(theme::font(12.))
            .font_weight(theme::LABEL_WEIGHT)
            .text_color(p.muted)
            .child(text)
    }

    fn energy_row(&self, name: String, value: String) -> Div {
        let p = self.nav.palette;
        div()
            .flex()
            .flex_row()
            .gap(px(12.))
            .text_size(theme::font(12.))
            .child(div().flex_1().text_color(p.muted).child(name))
            .child(div().text_color(p.ink).child(value))
    }

    fn resource_grid(&self, task: &TaskView) -> AnyElement {
        let r = &task.resources;
        let items = [
            (
                label("tasksTimeline.cpuTime"),
                format!("{:.1} s", r.cpu_seconds),
            ),
            (
                label("tasksTimeline.memoryPeak"),
                format_bytes(r.memory_peak_bytes),
            ),
            (
                label("tasksTimeline.diskTotal"),
                format_optional_bytes(optional_sum(r.disk_read_bytes, r.disk_write_bytes)),
            ),
            (
                label("tasksTimeline.networkTotal"),
                format_optional_bytes(optional_sum(r.network_received_bytes, r.network_sent_bytes)),
            ),
            (
                label("tasksTimeline.gpuActivity"),
                format!("{:.0} %·s", r.gpu_percent_seconds),
            ),
            (
                label("tasksTimeline.ioTotal"),
                format_bytes(r.io_read_bytes + r.io_write_bytes),
            ),
        ];
        div()
            .flex()
            .flex_row()
            .flex_wrap()
            .gap(px(8.))
            .children(items.into_iter().map(|(name, value)| {
                let p = self.nav.palette;
                div()
                    .min_w(px(135.))
                    .flex_1()
                    .px(px(10.))
                    .py(px(8.))
                    .rounded(px(6.))
                    .bg(p.background.opacity(0.45))
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(
                        div()
                            .text_size(theme::font(11.))
                            .text_color(p.faint)
                            .child(name),
                    )
                    .child(
                        div()
                            .text_size(theme::font(14.))
                            .text_color(p.ink)
                            .child(value),
                    )
            }))
            .into_any_element()
    }

    fn process_picker(&self, task_id: u64, cx: &mut Context<Self>) -> AnyElement {
        let p = self.nav.palette;
        let Some(snapshot) = self.snapshot.as_ref() else {
            return div()
                .child(label("tasksTimeline.loading"))
                .into_any_element();
        };
        let mut processes = snapshot.processes.clone();
        processes.sort_by(|a, b| b.cpu.total_cmp(&a.cpu));
        div()
            .flex()
            .flex_col()
            .gap(px(5.))
            .p(px(10.))
            .rounded(px(6.))
            .bg(p.background.opacity(0.55))
            .child(self.section_title(label("tasksTimeline.pickerTitle")))
            .children(processes.into_iter().take(40).filter_map(|process| {
                let instance = ProcessInstance::new(process.pid, process.create_time.raw())?;
                let name = process.name.to_string();
                Some(
                    div()
                        .id(SharedString::from(format!(
                            "task-pick-{}-{}",
                            process.pid,
                            process.create_time.raw()
                        )))
                        .flex()
                        .flex_row()
                        .gap(px(10.))
                        .px(px(8.))
                        .py(px(5.))
                        .rounded(px(4.))
                        .cursor_pointer()
                        .hover(|style| style.bg(p.hover))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.tasks.picker_open = false;
                            this.task_command(
                                AppCommand::AttachTask {
                                    task_id,
                                    process: instance,
                                },
                                window,
                                cx,
                            );
                        }))
                        .child(div().flex_1().child(name))
                        .child(
                            div()
                                .text_size(theme::font(11.))
                                .text_color(p.faint)
                                .child(argus_core::tr!("history.table.pid", pid = process.pid)),
                        ),
                )
            }))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{
        DIRECTORY_DEFAULT_WIDTH, DIRECTORY_MAX_WIDTH, DIRECTORY_MIN_WIDTH, Palette, TaskOverview,
        TaskView, TimeWindow, TrackedProcess, clamp_directory_width, minor_tick_step,
        snap_range_move, snap_to_points, tick_color, tick_label_color, timeline_snap_points,
    };
    use argus_app::tasks_timeline::TaskPhase;

    #[test]
    fn zoomed_in_ruler_keeps_minor_ticks_between_major_ticks() {
        assert_eq!(minor_tick_step(1_000), Some(200));
        assert_eq!(minor_tick_step(2_000), Some(500));
        assert_eq!(minor_tick_step(5_000), Some(1_000));
    }

    #[test]
    fn tick_labels_contrast_with_tick_lines() {
        for dark in [true, false] {
            let palette = Palette {
                dark,
                ..Palette::default()
            };
            let label = tick_label_color(palette);
            let major = tick_color(palette, false);
            assert!((label.h - major.h).abs() > 0.2);
            assert!(label.s < major.s);
        }
    }

    #[test]
    fn snap_points_cover_bars_and_phases_within_window() {
        let full = TimeWindow::new(1_000, 10_000);
        let task = TaskView {
            started_at: 2_000,
            ended_at: Some(8_000),
            phases: vec![TaskPhase {
                started_at: 3_000,
                ended_at: Some(5_000),
                ..TaskPhase::default()
            }],
            processes: vec![TrackedProcess {
                first_seen: 4_000,
                last_seen: 6_000,
                ..TrackedProcess::default()
            }],
            ..TaskView::default()
        };
        let outside = TaskView {
            started_at: 0,
            ended_at: Some(20_000),
            ..TaskView::default()
        };
        let overview = TaskOverview {
            tasks: vec![task, outside],
            ..TaskOverview::default()
        };
        assert_eq!(
            timeline_snap_points(&overview, full),
            vec![2_000, 3_000, 4_000, 5_000, 6_000, 8_000]
        );
    }

    #[test]
    fn snapping_respects_tolerance_and_nearest_target() {
        let points = [1_000, 5_000];
        assert_eq!(snap_to_points(1_004, &points, 6), 1_000);
        assert_eq!(snap_to_points(4_997, &points, 6), 5_000);
        assert_eq!(snap_to_points(3_000, &points, 6), 3_000);
        assert_eq!(snap_to_points(1_007, &points, 6), 1_007);
    }

    #[test]
    fn moving_selection_snaps_either_edge() {
        let points = [10_000, 30_000];
        assert_eq!(snap_range_move(10_004, 20_004, &points, 6), 10_000);
        assert_eq!(snap_range_move(19_997, 29_997, &points, 6), 20_000);
        assert_eq!(snap_range_move(15_000, 25_000, &points, 6), 15_000);
    }

    #[test]
    fn directory_width_is_clamped_to_available_room() {
        assert_eq!(clamp_directory_width(240., 1180.), 240.);
        assert_eq!(clamp_directory_width(10., 1180.), DIRECTORY_MIN_WIDTH);
        assert_eq!(clamp_directory_width(1000., 1180.), DIRECTORY_MAX_WIDTH);
        assert_eq!(clamp_directory_width(400., 700.), 374.);
        assert_eq!(
            clamp_directory_width(f32::NAN, 1180.),
            DIRECTORY_DEFAULT_WIDTH
        );
    }
}
