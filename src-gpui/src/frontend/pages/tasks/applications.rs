//! The task detail's "by application" table: the task's processes grouped by
//! executable, each group's totals in columns ordered, sized and selected like
//! the process list's. Column edges drag to resize (double-click restores the
//! automatic width), rows hover and select, and the order, widths and
//! selection stay across frames.

use super::*;
use gpui_kit::gpui::Animation;
use std::time::{Duration, Instant};

/// How many application groups the table lists at most.
const APPLICATION_ROWS: usize = 100;
/// The header band and every row share this height, like the process list.
const ROW_HEIGHT: f32 = 30.;
/// The table's own border width.
const TABLE_BORDER: f32 = 1.;
/// The horizontal inset of the header and of every row.
const ROW_INSET: f32 = 6.;
/// Each cell's horizontal padding.
const CELL_PADDING: f32 = 8.;
/// Room for the active sort chevron beside a header label.
const ARROW_SPACE: f32 = 16.;
/// The narrowest a column can be dragged to, like the process list's.
const MIN_COLUMN_WIDTH: f32 = 48.;
/// The widest a column can be dragged to.
const MAX_COLUMN_WIDTH: f32 = 1200.;
/// How near a column's edge the pointer finds it, either side.
const EDGE_REACH: f32 = 5.;
/// How long the pointer rests on a column's edge before its hint shows.
const EDGE_HINT_DELAY: Duration = Duration::from_millis(700);
/// The band the edge hint is centred in.
const HINT_SPAN: f32 = 480.;

/// The columns of the application table, in display order.
#[derive(Clone, Copy, Debug, Default, Hash, PartialEq, Eq)]
pub(super) enum AppColumn {
    Name,
    Processes,
    #[default]
    CpuTime,
    MemoryPeak,
    GpuActivity,
    DiskTotal,
    NetworkTotal,
    CpuEnergy,
    GpuEnergy,
}

/// Every column of the application table, in display order.
pub(super) const APP_COLUMNS: [AppColumn; 9] = [
    AppColumn::Name,
    AppColumn::Processes,
    AppColumn::CpuTime,
    AppColumn::MemoryPeak,
    AppColumn::GpuActivity,
    AppColumn::DiskTotal,
    AppColumn::NetworkTotal,
    AppColumn::CpuEnergy,
    AppColumn::GpuEnergy,
];

impl AppColumn {
    /// The stable key saved in the preferences.
    fn key(self) -> &'static str {
        match self {
            AppColumn::Name => "name",
            AppColumn::Processes => "processes",
            AppColumn::CpuTime => "cpuTime",
            AppColumn::MemoryPeak => "memoryPeak",
            AppColumn::GpuActivity => "gpuActivity",
            AppColumn::DiskTotal => "diskTotal",
            AppColumn::NetworkTotal => "networkTotal",
            AppColumn::CpuEnergy => "cpuEnergy",
            AppColumn::GpuEnergy => "gpuEnergy",
        }
    }

    /// The localised column heading.
    fn label_key(self) -> &'static str {
        match self {
            AppColumn::Name => "tasksTimeline.apps.name",
            AppColumn::Processes => "tasksTimeline.apps.processes",
            AppColumn::CpuTime => "tasksTimeline.apps.cpuTime",
            AppColumn::MemoryPeak => "tasksTimeline.apps.memoryPeak",
            AppColumn::GpuActivity => "tasksTimeline.apps.gpuActivity",
            AppColumn::DiskTotal => "tasksTimeline.apps.diskTotal",
            AppColumn::NetworkTotal => "tasksTimeline.apps.networkTotal",
            AppColumn::CpuEnergy => "tasksTimeline.apps.cpuEnergy",
            AppColumn::GpuEnergy => "tasksTimeline.apps.gpuEnergy",
        }
    }

    /// Where the column sits in [`APP_COLUMNS`].
    fn index(self) -> usize {
        APP_COLUMNS
            .iter()
            .position(|column| *column == self)
            .unwrap_or(0)
    }

    /// Numeric columns read largest first; the name reads A to Z.
    pub(super) fn descending_first(self) -> bool {
        !matches!(self, AppColumn::Name)
    }

    /// The saved column, if the preference names one.
    fn parse(value: Option<&serde_json::Value>) -> Option<Self> {
        let key = value?.as_str()?;
        APP_COLUMNS.into_iter().find(|column| column.key() == key)
    }
}

/// The order of the application table: the active column and its direction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct AppSort {
    column: AppColumn,
    descending: bool,
}

impl Default for AppSort {
    fn default() -> Self {
        Self {
            column: AppColumn::CpuTime,
            descending: true,
        }
    }
}

impl AppSort {
    /// The order saved in the preferences, defaulting to CPU time largest
    /// first.
    pub(super) fn load(values: &std::collections::BTreeMap<String, serde_json::Value>) -> Self {
        let column = AppColumn::parse(values.get("taskApplicationSort")).unwrap_or_default();
        let descending = values
            .get("taskApplicationSortDescending")
            .and_then(serde_json::Value::as_bool)
            .unwrap_or_else(|| column.descending_first());
        Self { column, descending }
    }

    /// Clicking a heading switches to that column in its natural direction,
    /// or flips the direction of the active column.
    fn toggled(self, column: AppColumn) -> Self {
        if self.column == column {
            Self {
                column,
                descending: !self.descending,
            }
        } else {
            Self {
                column,
                descending: column.descending_first(),
            }
        }
    }
}

/// A column edge being dragged: where the pointer took it, where the edge was,
/// how wide the column was and how wide it is now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct AppResize {
    column: AppColumn,
    start_x: f32,
    edge_x: f32,
    start_width: f32,
    width: f32,
}

/// The widths saved by dragging, keyed by column, within the table's limits.
pub(super) fn load_widths(
    values: &std::collections::BTreeMap<String, serde_json::Value>,
) -> HashMap<AppColumn, f32> {
    let mut widths = HashMap::new();
    let Some(saved) = values
        .get("taskApplicationWidths")
        .and_then(serde_json::Value::as_object)
    else {
        return widths;
    };
    for (key, value) in saved {
        let Some(column) = APP_COLUMNS.into_iter().find(|column| column.key() == key) else {
            continue;
        };
        let Some(width) = value.as_f64().map(|width| width as f32).filter(|width| {
            width.is_finite() && (MIN_COLUMN_WIDTH..=MAX_COLUMN_WIDTH).contains(width)
        }) else {
            continue;
        };
        widths.insert(column, width.round());
    }
    widths
}

#[derive(Clone, Debug, Default)]
struct ApplicationTotal {
    /// The group's stable identity, so its selection follows it across sorts.
    key: String,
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

impl ApplicationTotal {
    fn disk_total(&self) -> Option<u64> {
        optional_sum(self.disk_read_bytes, self.disk_write_bytes)
    }

    fn network_total(&self) -> Option<u64> {
        optional_sum(self.network_received_bytes, self.network_sent_bytes)
    }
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
        let group = groups
            .entry(key.clone())
            .or_insert_with(|| ApplicationTotal {
                key,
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
    groups.into_values().collect()
}

/// Orders `totals` by `sort`; rows with missing readings stay last in both
/// directions, and equal values fall back to the name.
fn sort_applications(totals: &mut [ApplicationTotal], sort: AppSort) {
    let descending = sort.descending;
    totals.sort_by(|a, b| {
        let order = match sort.column {
            AppColumn::Name => {
                let order = argus_view_logic::collation::compare(&a.name, &b.name);
                if descending { order.reverse() } else { order }
            }
            AppColumn::Processes => ordered(a.instances.cmp(&b.instances), descending),
            AppColumn::CpuTime => ordered(a.cpu_ms.cmp(&b.cpu_ms), descending),
            AppColumn::MemoryPeak => {
                ordered(a.memory_peak_bytes.cmp(&b.memory_peak_bytes), descending)
            }
            AppColumn::GpuActivity => ordered(
                a.gpu_percent_seconds.total_cmp(&b.gpu_percent_seconds),
                descending,
            ),
            AppColumn::DiskTotal => optional_order(a.disk_total(), b.disk_total(), descending),
            AppColumn::NetworkTotal => {
                optional_order(a.network_total(), b.network_total(), descending)
            }
            AppColumn::CpuEnergy => energy_order(
                a.estimated_cpu_joules,
                a.cpu_energy_measured,
                b.estimated_cpu_joules,
                b.cpu_energy_measured,
                descending,
            ),
            AppColumn::GpuEnergy => energy_order(
                a.estimated_gpu_joules,
                a.gpu_energy_measured,
                b.estimated_gpu_joules,
                b.gpu_energy_measured,
                descending,
            ),
        };
        order.then_with(|| argus_view_logic::collation::compare(&a.name, &b.name))
    });
}

fn ordered(order: std::cmp::Ordering, descending: bool) -> std::cmp::Ordering {
    if descending { order.reverse() } else { order }
}

fn optional_order(a: Option<u64>, b: Option<u64>, descending: bool) -> std::cmp::Ordering {
    match (a, b) {
        (Some(a), Some(b)) => ordered(a.cmp(&b), descending),
        (Some(_), None) => std::cmp::Ordering::Less,
        (None, Some(_)) => std::cmp::Ordering::Greater,
        (None, None) => std::cmp::Ordering::Equal,
    }
}

fn energy_order(
    a: f64,
    a_measured: bool,
    b: f64,
    b_measured: bool,
    descending: bool,
) -> std::cmp::Ordering {
    let a = a_measured.then_some(a).filter(|value| value.is_finite());
    let b = b_measured.then_some(b).filter(|value| value.is_finite());
    match (a, b) {
        (Some(a), Some(b)) => ordered(a.total_cmp(&b), descending),
        (Some(_), None) => std::cmp::Ordering::Less,
        (None, Some(_)) => std::cmp::Ordering::Greater,
        (None, None) => std::cmp::Ordering::Equal,
    }
}

/// Full-cell tint opacity for a value relative to the table's largest, in the
/// same range the process list's heat cells use.
fn relative_heat(value: f32, max: f32) -> f32 {
    if max <= 0. || !value.is_finite() || value <= 0. {
        return 0.;
    }
    let top = theme::design()["heat"]["opacity"].as_f64().unwrap_or(0.34) as f32;
    (value / max).clamp(0., 1.) * top
}

/// The widest reading each numeric column shows in practice, so automatic
/// widths do not jump as the readings move (the process list's envelopes).
fn sample(column: AppColumn) -> &'static str {
    match column {
        AppColumn::Name => "",
        AppColumn::Processes => "999",
        AppColumn::CpuTime => "9999.9 s",
        AppColumn::MemoryPeak => "9999.9 MB",
        AppColumn::GpuActivity => "99999 %·s",
        AppColumn::DiskTotal | AppColumn::NetworkTotal => "9999.9 MB",
        AppColumn::CpuEnergy | AppColumn::GpuEnergy => "999.99 kJ",
    }
}

/// The automatic width of every column: its heading with room for the sort
/// chevron, or its widest reading (and the not-measured label where the
/// column can show one), plus the cell padding.
fn auto_widths(window: &Window, cx: &App) -> [f32; 9] {
    let heading_font = theme::font(12.);
    let cell_font = theme::font(13.);
    let not_measured = label("tasksTimeline.notMeasured");
    APP_COLUMNS.map(|column| {
        let heading = label(column.label_key());
        let heading_width =
            f32::from(theme::text_width(&heading, heading_font, window, cx)) + ARROW_SPACE;
        let reading = match column {
            AppColumn::Name => 0.,
            AppColumn::DiskTotal
            | AppColumn::NetworkTotal
            | AppColumn::CpuEnergy
            | AppColumn::GpuEnergy => {
                f32::from(theme::text_width(&not_measured, cell_font, window, cx)).max(f32::from(
                    theme::text_width(sample(column), cell_font, window, cx),
                ))
            }
            _ => f32::from(theme::text_width(sample(column), cell_font, window, cx)),
        };
        let width = heading_width.max(reading) + CELL_PADDING * 2.;
        match column {
            AppColumn::Name => width.max(150.),
            _ => width.max(MIN_COLUMN_WIDTH),
        }
    })
}

/// The box of a cell `width` wide, with its horizontal padding.
fn sized_cell(width: f32) -> Div {
    div()
        .h_full()
        .min_w_0()
        .w(px(width))
        .flex_shrink_0()
        .px(px(CELL_PADDING))
}

fn app_cell(
    text: String,
    column: AppColumn,
    width: f32,
    heat: f32,
    quiet: bool,
    p: Palette,
) -> AnyElement {
    sized_cell(width)
        .flex()
        .items_center()
        .when(column != AppColumn::Name, |cell| cell.justify_end())
        .when(heat > 0., |cell| cell.bg(p.heat.opacity(heat)))
        .when(quiet, |cell| cell.text_color(p.faint))
        .child(div().min_w_0().truncate().child(text))
        .into_any_element()
}

impl Desktop {
    /// The widths drawn this frame: a dragged column follows the pointer, a
    /// column sized by hand keeps its width, and the name column otherwise
    /// takes whatever room the numeric columns leave. When the table is too
    /// narrow for every column, the numeric ones shrink together so none is
    /// cut off.
    fn app_column_widths(&self, window: &Window, cx: &App) -> [f32; 9] {
        let mut widths = auto_widths(window, cx);
        if let Ok(mut auto) = self.tasks.app_auto_widths.try_borrow_mut() {
            *auto = widths;
        }
        for (index, column) in APP_COLUMNS.into_iter().enumerate() {
            if let Some(resize) = self
                .tasks
                .app_resize
                .filter(|resize| resize.column == column)
            {
                widths[index] = resize.width;
            } else if let Some(width) = self.tasks.app_widths.get(&column) {
                widths[index] = *width;
            }
        }
        let room = self.tasks.app_table_width.get();
        if room <= 0. {
            return widths;
        }
        let available = (room - ROW_INSET * 2.).max(0.);
        let name_fixed = self.tasks.app_widths.contains_key(&AppColumn::Name)
            || self
                .tasks
                .app_resize
                .is_some_and(|resize| resize.column == AppColumn::Name);
        if !name_fixed {
            let numeric: f32 = widths[1..].iter().sum();
            widths[0] = widths[0].max(available - numeric);
        }
        let total: f32 = widths.iter().sum();
        if total > available {
            let numeric: f32 = widths[1..].iter().sum();
            if numeric > 0. {
                let factor = ((numeric - (total - available)) / numeric).clamp(0., 1.);
                for width in &mut widths[1..] {
                    *width *= factor;
                }
            }
        }
        widths
    }

    pub(super) fn application_section(
        &self,
        task: &TaskView,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.nav.palette;
        let mut totals = application_totals(&task.processes);
        sort_applications(&mut totals, self.tasks.app_sort);
        let shown: Vec<&ApplicationTotal> = totals.iter().take(APPLICATION_ROWS).collect();
        let section = div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(self.section_title(label("tasksTimeline.applications")));
        if shown.is_empty() {
            return section.into_any_element();
        }
        let widths = self.app_column_widths(window, cx);
        if let Ok(mut rendered) = self.tasks.app_rendered_widths.try_borrow_mut() {
            *rendered = widths;
        }
        let max_cpu = shown.iter().map(|app| app.cpu_ms).max().unwrap_or(0).max(1) as f32;
        let max_memory = shown
            .iter()
            .map(|app| app.memory_peak_bytes)
            .max()
            .unwrap_or(0)
            .max(1) as f32;
        let header = div()
            .id("task-applications-header")
            .relative()
            .flex()
            .flex_row()
            .items_center()
            .h(px(ROW_HEIGHT))
            .px(px(ROW_INSET))
            .border_b_1()
            .border_color(p.stroke)
            .text_size(theme::font(12.))
            .text_color(p.muted)
            .children(
                APP_COLUMNS
                    .into_iter()
                    .enumerate()
                    .map(|(index, column)| self.app_head_cell(column, widths[index], cx)),
            )
            .child(self.app_width_probe(cx));
        let rows = div()
            .flex()
            .flex_col()
            .children(shown.iter().enumerate().map(|(index, app)| {
                let disk = app.disk_total();
                let network = app.network_total();
                let cpu_heat = relative_heat(app.cpu_ms as f32, max_cpu);
                let memory_heat = relative_heat(app.memory_peak_bytes as f32, max_memory);
                let selected = self.tasks.app_selected.as_deref() == Some(app.key.as_str());
                let key = app.key.clone();
                div()
                    .id(SharedString::from(format!("task-app-row-{index}")))
                    .relative()
                    .flex()
                    .flex_row()
                    .items_center()
                    .h(px(ROW_HEIGHT))
                    .w_full()
                    .px(px(ROW_INSET))
                    .rounded(px(4.))
                    .when(index % 2 == 1, |row| row.bg(p.stripe))
                    .when(selected, |row| {
                        row.bg(p.accent.opacity(widgets::SELECTED_TINT))
                    })
                    .hover(
                        move |style| {
                            if selected { style } else { style.bg(p.hover) }
                        },
                    )
                    .text_size(theme::font(13.))
                    .text_color(p.ink)
                    .font_features(theme::tabular())
                    .children(APP_COLUMNS.into_iter().enumerate().map(|(index, column)| {
                        let (text, heat, quiet) = match column {
                            AppColumn::Name => (app.name.clone(), 0., false),
                            AppColumn::Processes => (app.instances.to_string(), 0., false),
                            AppColumn::CpuTime => (
                                format!("{:.1} s", app.cpu_ms as f64 / 1000.0),
                                cpu_heat,
                                false,
                            ),
                            AppColumn::MemoryPeak => {
                                (format_bytes(app.memory_peak_bytes), memory_heat, false)
                            }
                            AppColumn::GpuActivity => {
                                (format!("{:.0} %·s", app.gpu_percent_seconds), 0., false)
                            }
                            AppColumn::DiskTotal => {
                                (format_optional_bytes(disk), 0., disk.is_none())
                            }
                            AppColumn::NetworkTotal => {
                                (format_optional_bytes(network), 0., network.is_none())
                            }
                            AppColumn::CpuEnergy => (
                                format_energy(app.estimated_cpu_joules, app.cpu_energy_measured),
                                0.,
                                !app.cpu_energy_measured,
                            ),
                            AppColumn::GpuEnergy => (
                                format_energy(app.estimated_gpu_joules, app.gpu_energy_measured),
                                0.,
                                !app.gpu_energy_measured,
                            ),
                        };
                        app_cell(text, column, widths[index], heat, quiet, p)
                    }))
                    .when(selected, |row| row.child(widgets::selection_mark(p.accent)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if this.tasks.app_selected.as_deref() != Some(key.as_str()) {
                            this.tasks.app_selected = Some(key.clone());
                            cx.notify();
                        }
                    }))
            }));
        let handles: Vec<AnyElement> = APP_COLUMNS
            .into_iter()
            .enumerate()
            .map(|(index, column)| {
                let edge_x = TABLE_BORDER + ROW_INSET + widths[..=index].iter().sum::<f32>();
                self.app_edge_handle(column, edge_x, cx)
            })
            .collect();
        let edge_marks = self.app_edge_marks(&widths, window, cx);
        let drag_capture = self.tasks.app_resize.map(|_| {
            let desktop = cx.entity().downgrade();
            let moving = desktop.clone();
            canvas(
                |bounds, _, _| bounds,
                move |_, _, window, _| {
                    window.set_window_cursor_style(CursorStyle::ResizeColumn);
                    let moving = moving.clone();
                    window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                        if phase == DispatchPhase::Capture {
                            let _ = moving.update(cx, |this, cx| {
                                this.app_resize_move(f32::from(event.position.x), cx)
                            });
                        }
                    });
                    let ending = desktop.clone();
                    window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                        if phase == DispatchPhase::Capture && event.button == MouseButton::Left {
                            let _ = ending.update(cx, |this, cx| {
                                this.app_resize_end(f32::from(event.position.x), cx)
                            });
                        }
                    });
                },
            )
            .absolute()
            .size_0()
        });
        section
            .child(
                div()
                    .relative()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .rounded(px(6.))
                            .border_1()
                            .border_color(p.stroke.opacity(0.55))
                            .overflow_hidden()
                            .child(header)
                            .child(rows),
                    )
                    .children(handles)
                    .children(edge_marks)
                    .children(drag_capture),
            )
            .into_any_element()
    }

    /// Records the header row's laid-out width so the name column can take
    /// the room the numeric columns leave; a change asks for one more frame.
    fn app_width_probe(&self, cx: &mut Context<Self>) -> AnyElement {
        let table_width = self.tasks.app_table_width.clone();
        let desktop = cx.entity().downgrade();
        canvas(
            move |bounds, window, cx| {
                let width = f32::from(bounds.size.width);
                if (table_width.get() - width).abs() > 0.5 {
                    table_width.set(width);
                    let desktop = desktop.clone();
                    window.defer(cx, move |_, cx| {
                        let _ = desktop.update(cx, |_, cx| cx.notify());
                    });
                }
                bounds
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0()
        .into_any_element()
    }

    fn app_head_cell(&self, column: AppColumn, width: f32, cx: &mut Context<Self>) -> AnyElement {
        let p = self.nav.palette;
        let active = self.tasks.app_sort.column == column;
        let descending = self.tasks.app_sort.descending;
        let title = label(column.label_key());
        sized_cell(width)
            .id(SharedString::from(format!(
                "task-app-head-{}",
                column.key()
            )))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(2.))
            .h_full()
            .cursor_pointer()
            .when(column != AppColumn::Name, |cell| cell.justify_end())
            .when(active, |cell| {
                cell.text_color(p.ink).font_weight(theme::LABEL_WEIGHT)
            })
            .child(div().min_w_0().truncate().child(title.clone()))
            .when(active, |cell| {
                cell.child(
                    icon(
                        if descending {
                            "ChevronDown"
                        } else {
                            "ChevronUp"
                        },
                        p.ink,
                    )
                    .size(px(12.))
                    .flex_shrink_0(),
                )
            })
            .tooltip(move |window, cx| widgets::tooltip(title.clone(), window, cx))
            .on_click(cx.listener(move |this, _, _, cx| {
                let next = this.tasks.app_sort.toggled(column);
                this.tasks.app_sort = next;
                this.prefs.set("taskApplicationSort", next.column.key());
                this.prefs
                    .set("taskApplicationSortDescending", next.descending);
                cx.notify();
            }))
            .into_any_element()
    }

    /// The invisible handle over a column's right edge: it shows the resize
    /// cursor, marks the edge on hover and drags the column's width.
    fn app_edge_handle(
        &self,
        column: AppColumn,
        edge_x: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        div()
            .id(SharedString::from(format!(
                "task-app-edge-{}",
                column.key()
            )))
            .absolute()
            .top(px(TABLE_BORDER))
            .left(px(edge_x - EDGE_REACH))
            .w(px(EDGE_REACH * 2.))
            .h(px(ROW_HEIGHT))
            .cursor_col_resize()
            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                if *hovered {
                    this.tasks.app_edge_hover = Some(column);
                    this.tasks.app_edge_since = Some(Instant::now());
                    cx.notify();
                    cx.spawn(async move |this, cx| {
                        cx.background_executor().timer(EDGE_HINT_DELAY).await;
                        let _ = this.update(cx, |this, cx| {
                            if this.tasks.app_edge_hover == Some(column)
                                && this.tasks.app_resize.is_none()
                            {
                                cx.notify();
                            }
                        });
                    })
                    .detach();
                } else if this.tasks.app_resize.is_none()
                    && this.tasks.app_edge_hover == Some(column)
                {
                    this.tasks.app_edge_hover = None;
                    this.tasks.app_edge_since = None;
                    cx.notify();
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    if event.click_count == 2 {
                        if this.tasks.app_widths.remove(&column).is_some() {
                            this.persist_app_widths();
                        }
                        this.tasks.app_resize = None;
                        this.tasks.app_edge_hover = None;
                        this.tasks.app_edge_since = None;
                        cx.notify();
                        return;
                    }
                    let widths = this.app_column_widths(window, cx);
                    let width = widths[column.index()];
                    let edge_x =
                        TABLE_BORDER + ROW_INSET + widths[..=column.index()].iter().sum::<f32>();
                    this.tasks.app_resize = Some(AppResize {
                        column,
                        start_x: f32::from(event.position.x),
                        edge_x,
                        start_width: width,
                        width,
                    });
                    this.tasks.app_edge_hover = Some(column);
                    this.tasks.app_edge_since = Some(Instant::now());
                    cx.notify();
                }),
            )
            .into_any_element()
    }

    /// The accent line marking the hovered column edge (running down the rows
    /// while the edge is dragged), and the hint once the pointer rests there.
    fn app_edge_marks(
        &self,
        widths: &[f32; 9],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let p = self.nav.palette;
        let column = self.tasks.app_edge_hover?;
        let index = column.index();
        let edge_x = TABLE_BORDER + ROW_INSET + widths[..=index].iter().sum::<f32>();
        let dragging = self
            .tasks
            .app_resize
            .is_some_and(|resize| resize.column == column);
        let mut line = div()
            .absolute()
            .top(px(2.))
            .left(px(edge_x - 1.))
            .w(px(2.))
            .rounded(px(1.))
            .bg(if dragging {
                p.accent
            } else {
                p.accent.opacity(0.8)
            });
        line = if dragging {
            line.bottom(px(8.))
        } else {
            line.h(px(ROW_HEIGHT - 12.))
        };
        let line = if cx.reduce_motion() {
            line.into_any_element()
        } else {
            line.with_animation(
                ("task-app-edge-line", index),
                Animation::new(Duration::from_millis(120)).with_easing(theme::ease_out),
                |element, t| element.opacity(t),
            )
            .into_any_element()
        };
        let rested = self
            .tasks
            .app_edge_since
            .is_some_and(|since| Instant::now() >= since + EDGE_HINT_DELAY);
        let hint = (rested && !dragging).then(|| {
            let hint = div()
                .absolute()
                .top(px(ROW_HEIGHT - 2.))
                .left(px(edge_x - HINT_SPAN / 2.))
                .w(px(HINT_SPAN))
                .flex()
                .justify_center()
                .child(widgets::tooltip(
                    label("processes.columns.edgeHint"),
                    window,
                    cx,
                ));
            if cx.reduce_motion() {
                hint.into_any_element()
            } else {
                hint.with_animation(
                    ("task-app-edge-hint", index),
                    Animation::new(Duration::from_millis(160)).with_easing(theme::ease_out),
                    |element, t| element.opacity(t),
                )
                .into_any_element()
            }
        });
        Some(
            div()
                .absolute()
                .inset_0()
                .child(line)
                .children(hint)
                .into_any_element(),
        )
    }

    /// Follows the pointer while a column edge is dragged, keeping the column
    /// within the table's room and no narrower than the minimum.
    fn app_resize_move(&mut self, pointer_x: f32, cx: &mut Context<Self>) {
        let Some(resize) = self.tasks.app_resize.as_mut() else {
            return;
        };
        let room = self.tasks.app_table_width.get();
        let dragged = resize.column.index();
        // The name column yields its slack before a numeric column stops
        // growing, so its room counts from its automatic width while it
        // follows that width.
        let name_fixed = self.tasks.app_widths.contains_key(&AppColumn::Name);
        let others: f32 = match (
            self.tasks.app_rendered_widths.try_borrow(),
            self.tasks.app_auto_widths.try_borrow(),
        ) {
            (Ok(rendered), Ok(auto)) => rendered
                .iter()
                .enumerate()
                .filter(|(index, _)| *index != dragged)
                .map(|(index, width)| {
                    if index == 0 && !name_fixed {
                        auto[0]
                    } else {
                        *width
                    }
                })
                .sum(),
            _ => 0.,
        };
        let max = if room > 0. {
            (room - ROW_INSET * 2. - others).clamp(MIN_COLUMN_WIDTH, MAX_COLUMN_WIDTH)
        } else {
            MAX_COLUMN_WIDTH
        };
        let width = (resize.start_width + (pointer_x - resize.start_x))
            .round()
            .clamp(MIN_COLUMN_WIDTH, max);
        if resize.width != width {
            resize.width = width;
            cx.notify();
        }
    }

    /// Keeps the dragged width and saves it for the next frame and the next
    /// launch; a press without movement leaves the column as it was, and the
    /// edge line clears once the pointer is no longer on the edge.
    fn app_resize_end(&mut self, pointer_x: f32, cx: &mut Context<Self>) {
        let Some(resize) = self.tasks.app_resize.take() else {
            return;
        };
        if resize.width != resize.start_width {
            self.tasks.app_widths.insert(resize.column, resize.width);
            self.persist_app_widths();
        }
        let edge_x = resize.edge_x + (resize.width - resize.start_width);
        if (pointer_x - edge_x).abs() > EDGE_REACH {
            self.tasks.app_edge_hover = None;
            self.tasks.app_edge_since = None;
        }
        cx.notify();
    }

    fn persist_app_widths(&mut self) {
        let widths: std::collections::BTreeMap<&'static str, f32> = self
            .tasks
            .app_widths
            .iter()
            .map(|(column, width)| (column.key(), *width))
            .collect();
        self.prefs.set("taskApplicationWidths", widths);
    }
}

#[cfg(test)]
mod tests {
    use super::{
        APP_COLUMNS, AppColumn, AppSort, ApplicationTotal, load_widths, relative_heat,
        sort_applications,
    };

    fn total(name: &str, cpu_ms: u64, memory: u64) -> ApplicationTotal {
        ApplicationTotal {
            name: name.to_owned(),
            instances: 1,
            cpu_ms,
            memory_peak_bytes: memory,
            ..ApplicationTotal::default()
        }
    }

    fn names(totals: &[ApplicationTotal]) -> Vec<&str> {
        totals.iter().map(|app| app.name.as_str()).collect()
    }

    #[test]
    fn applications_read_largest_first_and_break_ties_by_name() {
        let mut totals = vec![
            total("beta.exe", 1000, 0),
            total("alpha.exe", 1000, 0),
            total("gamma.exe", 3000, 0),
        ];
        sort_applications(&mut totals, AppSort::default());
        assert_eq!(names(&totals), ["gamma.exe", "alpha.exe", "beta.exe"]);
    }

    #[test]
    fn toggling_flips_the_active_column_or_switches_to_the_new_one() {
        let sort = AppSort::default();
        assert_eq!(sort.column, AppColumn::CpuTime);
        assert!(sort.descending);
        let flipped = sort.toggled(AppColumn::CpuTime);
        assert!(!flipped.descending);
        let switched = flipped.toggled(AppColumn::Name);
        assert_eq!(switched.column, AppColumn::Name);
        assert!(!switched.descending, "the name reads A to Z first");
        let numeric = switched.toggled(AppColumn::MemoryPeak);
        assert_eq!(numeric.column, AppColumn::MemoryPeak);
        assert!(numeric.descending);
    }

    #[test]
    fn missing_readings_stay_last_in_both_directions() {
        let mut totals = vec![
            ApplicationTotal {
                name: "unknown.exe".into(),
                disk_read_bytes: None,
                disk_write_bytes: None,
                ..ApplicationTotal::default()
            },
            ApplicationTotal {
                name: "known.exe".into(),
                disk_read_bytes: Some(1),
                disk_write_bytes: Some(1),
                ..ApplicationTotal::default()
            },
        ];
        for descending in [true, false] {
            sort_applications(
                &mut totals,
                AppSort {
                    column: AppColumn::DiskTotal,
                    descending,
                },
            );
            assert_eq!(names(&totals), ["known.exe", "unknown.exe"]);
        }
    }

    #[test]
    fn energy_sorts_measured_first_and_flips_with_direction() {
        let mut totals = vec![
            ApplicationTotal {
                name: "measured-low.exe".into(),
                estimated_cpu_joules: 10.,
                cpu_energy_measured: true,
                ..ApplicationTotal::default()
            },
            ApplicationTotal {
                name: "unmeasured.exe".into(),
                estimated_cpu_joules: 500.,
                cpu_energy_measured: false,
                ..ApplicationTotal::default()
            },
            ApplicationTotal {
                name: "measured-high.exe".into(),
                estimated_cpu_joules: 40.,
                cpu_energy_measured: true,
                ..ApplicationTotal::default()
            },
        ];
        sort_applications(
            &mut totals,
            AppSort {
                column: AppColumn::CpuEnergy,
                descending: true,
            },
        );
        assert_eq!(
            names(&totals),
            ["measured-high.exe", "measured-low.exe", "unmeasured.exe"]
        );
        sort_applications(
            &mut totals,
            AppSort {
                column: AppColumn::CpuEnergy,
                descending: false,
            },
        );
        assert_eq!(
            names(&totals),
            ["measured-low.exe", "measured-high.exe", "unmeasured.exe"]
        );
    }

    #[test]
    fn saved_columns_round_trip() {
        for column in APP_COLUMNS {
            let saved = serde_json::Value::String(column.key().to_owned());
            assert_eq!(AppColumn::parse(Some(&saved)), Some(column));
        }
        assert_eq!(AppColumn::parse(None), None);
        let bogus = serde_json::Value::String("bogus".into());
        assert_eq!(AppColumn::parse(Some(&bogus)), None);
    }

    #[test]
    fn saved_order_loads_or_falls_back_to_cpu_time() {
        let empty = std::collections::BTreeMap::new();
        let sort = AppSort::load(&empty);
        assert_eq!(sort.column, AppColumn::CpuTime);
        assert!(sort.descending);

        let mut saved = std::collections::BTreeMap::new();
        saved.insert(
            "taskApplicationSort".to_owned(),
            serde_json::Value::String("name".into()),
        );
        let sort = AppSort::load(&saved);
        assert_eq!(sort.column, AppColumn::Name);
        assert!(!sort.descending, "a saved name column reads A to Z");

        saved.insert(
            "taskApplicationSortDescending".to_owned(),
            serde_json::Value::Bool(true),
        );
        let sort = AppSort::load(&saved);
        assert_eq!(sort.column, AppColumn::Name);
        assert!(sort.descending, "an explicit direction wins");
    }

    #[test]
    fn heat_is_zero_without_a_positive_maximum() {
        assert_eq!(relative_heat(10., 0.), 0.);
        assert_eq!(relative_heat(0., 10.), 0.);
        assert!(relative_heat(10., 10.) > 0.);
        assert!(relative_heat(5., 10.) < relative_heat(10., 10.));
    }

    #[test]
    fn saved_widths_load_within_limits_only() {
        let mut saved = std::collections::BTreeMap::new();
        saved.insert(
            "taskApplicationWidths".to_owned(),
            serde_json::json!({
                "cpuTime": 140.0,
                "bogus": 90.0,
                "memoryPeak": 10.0,
                "gpuActivity": 4000.0
            }),
        );
        let widths = load_widths(&saved);
        assert_eq!(widths.get(&AppColumn::CpuTime), Some(&140.));
        assert!(!widths.contains_key(&AppColumn::MemoryPeak));
        assert!(!widths.contains_key(&AppColumn::GpuActivity));
        assert_eq!(widths.len(), 1);
    }
}
