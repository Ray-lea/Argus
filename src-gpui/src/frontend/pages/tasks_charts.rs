//! Shared-cursor resource charts for the task timeline.
//!
//! Unlike the live performance cards these lines use the task window's
//! absolute timestamps. The machine and hovered task are drawn on one scale;
//! unknown samples break the line rather than becoming zero.

use super::*;
use crate::frontend::charts::MetricFormat;
use crate::frontend::layout::anchor_probe;
use crate::frontend::scrollbar;
use crate::frontend::widgets::Tone;
use argus_app::tasks_timeline::TaskView;
use argus_app::tasks_timeline::{TaskResourceSample, TaskSeriesView};
use argus_view_logic::task_charts::TaskMetric;
use argus_view_logic::task_timeline::TimeWindow;
use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

#[derive(Clone, Copy)]
pub(super) enum SeriesScope {
    Machine,
    Task(u64),
    Process(u64, u32, i64),
}

pub(super) fn metric_name(metric: TaskMetric) -> String {
    label(match metric {
        TaskMetric::Cpu => "tasksTimeline.metric.cpu",
        TaskMetric::Memory => "tasksTimeline.metric.memory",
        TaskMetric::Gpu => "tasksTimeline.metric.gpu",
        TaskMetric::GpuMemory => "tasksTimeline.metric.gpuMemory",
        TaskMetric::Disk => "tasksTimeline.metric.disk",
        TaskMetric::Network => "tasksTimeline.metric.network",
        TaskMetric::CpuPower => "tasksTimeline.metric.cpuPower",
        TaskMetric::GpuPower => "tasksTimeline.metric.gpuPower",
        TaskMetric::CpuTemperature => "tasksTimeline.metric.cpuTemperature",
        TaskMetric::GpuTemperature => "tasksTimeline.metric.gpuTemperature",
    })
}

pub(super) fn metric_format(metric: TaskMetric, network_bits: bool) -> MetricFormat {
    match metric {
        TaskMetric::Cpu | TaskMetric::Gpu => MetricFormat::Percent,
        TaskMetric::Memory | TaskMetric::GpuMemory => MetricFormat::Memory,
        TaskMetric::Disk => MetricFormat::ByteRate,
        TaskMetric::Network => MetricFormat::Network(network_bits),
        TaskMetric::CpuPower | TaskMetric::GpuPower => MetricFormat::Watts,
        TaskMetric::CpuTemperature | TaskMetric::GpuTemperature => MetricFormat::Celsius,
    }
}

/// Width of the value scale to the right of every curve plot. The scale sits
/// outside the plot so its labels never cover a line; the timeline ruler,
/// lanes and the range selector reserve the same gutter.
pub(super) const AXIS_WIDTH: f32 = 52.;

/// Height of one chart row: card height in pixels, its limits and the step
/// the row-height control moves it by.
pub(super) const CHART_HEIGHT_DEFAULT: f32 = 60.;
pub(super) const CHART_HEIGHT_MIN: f32 = 48.;
pub(super) const CHART_HEIGHT_MAX: f32 = 160.;
pub(super) const CHART_HEIGHT_STEP: f32 = 8.;

/// A saved or stepped chart row height within its limits.
pub(super) fn clamp_chart_height(height: f32) -> f32 {
    if height.is_finite() {
        height.round().clamp(CHART_HEIGHT_MIN, CHART_HEIGHT_MAX)
    } else {
        CHART_HEIGHT_DEFAULT
    }
}

/// Teal for the machine-wide curve and warm amber for the hovered task or
/// process, kept apart in both dark and light themes.
pub(super) fn chart_colors(p: Palette) -> (Hsla, Hsla) {
    if p.dark {
        (
            Hsla {
                h: 0.455,
                s: 0.58,
                l: 0.61,
                a: 1.0,
            },
            Hsla {
                h: 0.085,
                s: 0.86,
                l: 0.67,
                a: 1.0,
            },
        )
    } else {
        (
            Hsla {
                h: 0.49,
                s: 0.66,
                l: 0.40,
                a: 1.0,
            },
            Hsla {
                h: 0.075,
                s: 0.78,
                l: 0.46,
                a: 1.0,
            },
        )
    }
}

fn value(sample: &TaskResourceSample, metric: TaskMetric) -> Option<f64> {
    match metric {
        TaskMetric::Cpu => sample.cpu_percent.map(f64::from),
        TaskMetric::Memory => sample.memory_bytes.map(|value| value as f64),
        TaskMetric::Gpu => sample.gpu_percent.map(f64::from),
        TaskMetric::GpuMemory => sample.gpu_memory_bytes.map(|value| value as f64),
        TaskMetric::Disk => sample.disk_bytes_per_second,
        TaskMetric::Network => sample.network_bytes_per_second,
        TaskMetric::CpuPower => sample.cpu_watts,
        TaskMetric::GpuPower => sample.gpu_watts,
        TaskMetric::CpuTemperature => sample.cpu_celsius,
        TaskMetric::GpuTemperature => sample.gpu_celsius,
    }
}

fn points(samples: &[TaskResourceSample], metric: TaskMetric) -> Vec<(i64, Option<f64>, bool)> {
    samples
        .iter()
        .map(|sample| {
            (
                sample.at,
                value(sample, metric).filter(|v| v.is_finite()),
                sample.gap_before,
            )
        })
        .collect()
}

pub(super) fn scope_name(scope: SeriesScope, task: Option<&TaskView>) -> String {
    match scope {
        SeriesScope::Machine => label("tasksTimeline.scope.machine"),
        SeriesScope::Task(_) => task.map_or_else(
            || label("tasksTimeline.scope.task"),
            |task| task.title.clone(),
        ),
        SeriesScope::Process(task_id, pid, _) => task
            .filter(|task| task.id == task_id)
            .and_then(|task| {
                task.processes
                    .iter()
                    .find(|process| process.pid == pid)
                    .map(|process| {
                        if process.name.is_empty() {
                            argus_core::tr!("history.table.pid", pid = pid)
                        } else {
                            process.name.clone()
                        }
                    })
            })
            .unwrap_or_else(|| argus_core::tr!("history.table.pid", pid = pid)),
    }
}

#[derive(Clone)]
struct ChartLine {
    points: Arc<Vec<(i64, Option<f64>, bool)>>,
    color: Hsla,
    dashed: bool,
    name: String,
}

#[derive(Clone, Copy)]
pub(super) struct MetricDrag(pub TaskMetric);

pub(super) struct DragGhost;

impl Render for DragGhost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

pub(super) fn chart_manager(
    desktop: &Desktop,
    range_modes: AnyElement,
    cx: &mut Context<Desktop>,
) -> AnyElement {
    use argus_view_logic::task_charts::TaskMetric;
    let p = desktop.nav.palette;
    let prefs = desktop.tasks.chart_prefs.clone().unwrap_or_default();
    let available = TaskMetric::ALL
        .into_iter()
        .filter(|metric| !prefs.is_shown(*metric))
        .collect::<Vec<_>>();
    let chart_height = desktop.chart_height();
    let height_control = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(4.))
        .flex_shrink_0()
        .child(
            div()
                .text_size(theme::font(10.5))
                .text_color(p.faint)
                .child(label("tasksTimeline.chartHeight")),
        )
        .child(
            desktop
                .btn_small_icon_named(
                    "task-chart-height-down",
                    label("tasksTimeline.chartHeightLower"),
                    "MinusIcon",
                    12.,
                    Tone::Plain,
                )
                .h(px(28.))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.adjust_chart_height(-CHART_HEIGHT_STEP, cx);
                })),
        )
        .child(
            div()
                .id("task-chart-height-value")
                .w(px(42.))
                .flex()
                .items_center()
                .justify_center()
                .text_size(theme::font(11.))
                .text_color(p.muted)
                .font_features(theme::tabular())
                .aria_label(label("tasksTimeline.chartHeightHint"))
                .tooltip({
                    let tip = label("tasksTimeline.chartHeightHint");
                    move |window, cx| widgets::tooltip(tip.clone(), window, cx)
                })
                .child(format!("{} px", chart_height.round() as i32)),
        )
        .child(
            desktop
                .btn_small_icon_named(
                    "task-chart-height-up",
                    label("tasksTimeline.chartHeightHigher"),
                    "PlusIcon",
                    12.,
                    Tone::Plain,
                )
                .h(px(28.))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.adjust_chart_height(CHART_HEIGHT_STEP, cx);
                })),
        );
    let add_select = if available.is_empty() {
        div()
            .text_size(theme::font(10.5))
            .text_color(p.faint)
            .child(label("tasksTimeline.allChartsShown"))
            .into_any_element()
    } else {
        desktop.select_small(
            "task-chart-add",
            label("tasksTimeline.addChart"),
            std::iter::once(label("tasksTimeline.addChart"))
                .chain(available.iter().map(|metric| metric_name(*metric)))
                .collect(),
            Some(0),
            move |this, index, _, cx| {
                if let Some(metric) = index.checked_sub(1).and_then(|index| available.get(index))
                    && let Some(prefs) = &mut this.tasks.chart_prefs
                {
                    prefs.set_shown(*metric, true);
                    this.prefs.set("taskCharts", prefs);
                }
                this.close_select();
                cx.notify();
            },
            cx,
        )
    };
    div()
        .relative()
        .flex()
        .flex_col()
        .gap(px(6.))
        .px(px(10.))
        .py(px(7.))
        .border_b_1()
        .border_color(p.stroke.opacity(0.45))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(theme::font(11.))
                        .font_weight(theme::LABEL_WEIGHT)
                        .text_color(p.muted)
                        .child(label("tasksTimeline.chartsTitle")),
                )
                .child(range_modes)
                .child(height_control)
                .child(
                    desktop
                        .btn_small_glyph(
                            "task-chart-arrange",
                            label(if desktop.tasks.arrange_charts {
                                "tasksTimeline.doneArrange"
                            } else {
                                "tasksTimeline.unlockArrange"
                            }),
                            if desktop.tasks.arrange_charts {
                                "LockIcon"
                            } else {
                                "GripIcon"
                            },
                            16.,
                            Tone::Plain,
                        )
                        .h(px(28.))
                        .text_size(theme::font(12.))
                        .line_height(px(16.))
                        .items_center()
                        .justify_center()
                        .flex_shrink_0()
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.tasks.arrange_charts = !this.tasks.arrange_charts;
                            cx.notify();
                        })),
                )
                .child(add_select),
        )
        .into_any_element()
}

#[allow(clippy::too_many_arguments)]
pub(super) fn chart_card(
    desktop: &Desktop,
    cx: &mut Context<Desktop>,
    metric: TaskMetric,
    series: Option<&TaskSeriesView>,
    task: Option<&TaskView>,
    scope: SeriesScope,
    window: &mut Window,
    time_window: &TimeWindow,
    cursor_at: Option<i64>,
    directory_width: f32,
    estimated_plot_width: f32,
    height: f32,
) -> AnyElement {
    let p = desktop.nav.palette;
    let measured = window.use_keyed_state(
        SharedString::from(format!("task-chart-width-{}", metric.key())),
        cx,
        |_, _| None::<f32>,
    );
    let plot_width = measured.read(cx).unwrap_or(estimated_plot_width).max(80.);
    let network_bits = desktop.prefs.get::<String>("netUnit", "bytes".into()) == "bits";
    let format = metric_format(metric, network_bits);
    let machine = series
        .map(|series| points(&series.machine, metric))
        .unwrap_or_default();
    let other = match scope {
        SeriesScope::Machine => Vec::new(),
        SeriesScope::Task(id) => series
            .and_then(|series| series.tasks.get(&id))
            .map(|samples| points(samples, metric))
            .unwrap_or_default(),
        SeriesScope::Process(task_id, pid, create_time) => task
            .filter(|task| task.id == task_id)
            .and_then(|task| series.and_then(|series| series.processes.get(&task.id)))
            .and_then(|processes| {
                processes
                    .iter()
                    .find(|process| process.pid == pid && process.create_time == create_time)
            })
            .map(|process| points(&process.samples, metric))
            .unwrap_or_default(),
    };
    let has_samples = machine
        .iter()
        .chain(&other)
        .any(|(_, value, _)| value.is_some());
    let observed = machine
        .iter()
        .chain(&other)
        .filter_map(|(_, value, _)| *value)
        .fold(0f64, f64::max);
    let max = match metric {
        TaskMetric::Cpu | TaskMetric::Gpu => observed.max(100.),
        TaskMetric::Memory | TaskMetric::GpuMemory => nice_bytes(observed),
        TaskMetric::Disk | TaskMetric::Network => nice_rate(observed),
        TaskMetric::CpuPower | TaskMetric::GpuPower => nice_watts(observed),
        TaskMetric::CpuTemperature | TaskMetric::GpuTemperature => nice_temperature(observed),
    }
    .max(f64::EPSILON);
    let (machine_color, other_color) = chart_colors(p);
    let mut lines = vec![ChartLine {
        points: Arc::new(machine),
        color: machine_color,
        dashed: false,
        name: label("tasksTimeline.scope.machine"),
    }];
    let paired = !matches!(scope, SeriesScope::Machine)
        && !matches!(
            metric,
            TaskMetric::CpuTemperature | TaskMetric::GpuTemperature
        );
    if paired {
        lines.push(ChartLine {
            points: Arc::new(other),
            color: other_color,
            dashed: true,
            name: scope_name(scope, task),
        });
    }
    let cursor_x = cursor_at.and_then(|at| {
        time_window
            .interval(at, at)
            .map(|(left, _)| left * plot_width)
    });
    let values = cursor_at.map(|at| {
        lines
            .iter()
            .map(|line| {
                (
                    line,
                    argus_view_logic::task_charts::value_at_marked(&line.points, at),
                )
            })
            .collect::<Vec<_>>()
    });
    let readout_width = (plot_width - 10.)
        .max(40.)
        .min(if paired { 168. } else { 146. });
    let readout_left =
        cursor_x.map(|x| argus_view_logic::task_charts::readout_left(x, plot_width, readout_width));
    let plot_height = (height - 8.).max(24.);
    let plot = div()
        .relative()
        .h(px(plot_height))
        .w_full()
        .overflow_hidden()
        .bg(p.chart_surface)
        .rounded(px(4.))
        .child(grid(p, plot_height))
        .child(
            div()
                .absolute()
                .inset_0()
                .rounded(px(4.))
                .border_1()
                .border_color(p.stroke_strong.opacity(0.45)),
        )
        .when(!has_samples, |plot| {
            plot.child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(theme::font(9.5))
                    .text_color(p.faint)
                    .child(label("tasksTimeline.notMeasured")),
            )
        })
        .children(
            lines.iter().map(|line| {
                curve_element(line.clone(), time_window.start_ms, time_window.end_ms, max)
            }),
        )
        .when_some(cursor_x, |this, x| {
            this.children(
                values
                    .as_ref()
                    .into_iter()
                    .flatten()
                    .enumerate()
                    .filter_map(|(index, (line, value))| {
                        let value = (*value)?;
                        let y = plot_height
                            - ((value / max).clamp(0., 1.) * f64::from(plot_height - 8.)) as f32
                            - 4.;
                        Some(
                            div()
                                .absolute()
                                .left(px(x - 3.))
                                .top(px(y - 3.))
                                .size(px(6.))
                                .rounded_full()
                                .bg(line.color)
                                .border_1()
                                .border_color(p.tip)
                                .child(anchor_probe(
                                    SharedString::from(format!(
                                        "task-chart-dot-{}-{index}",
                                        metric.key()
                                    )),
                                    desktop.nav.anchors.clone(),
                                )),
                        )
                    }),
            )
        });
    let readout = if let (Some(left), Some(values)) = (readout_left, values) {
        Some(
            div()
                .absolute()
                .top(px(3.))
                .left(px(left))
                .w(px(readout_width))
                .px(px(6.))
                .py(px(4.))
                .rounded(px(5.))
                .border_1()
                .border_color(p.stroke_strong)
                .bg(p.tip)
                .flex()
                .flex_col()
                .gap(px(2.))
                .children(values.into_iter().map(|(line, value)| {
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(5.))
                        .text_size(theme::font(10.))
                        .child(div().size(px(5.)).rounded_full().bg(line.color))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .font_family(theme::display_font())
                                .text_color(line.color.opacity(0.9))
                                .child(line.name.clone()),
                        )
                        .child(
                            div()
                                .flex_shrink_0()
                                .font_family(theme::mono_font())
                                .font_features(theme::tabular())
                                .text_color(p.ink)
                                .child(value.map_or_else(
                                    || label("tasksTimeline.notMeasured"),
                                    |value| format.value(value),
                                )),
                        )
                })),
        )
    } else {
        None
    };
    let arrange = desktop.tasks.arrange_charts;
    let mut header = div().flex().flex_row().items_center().gap(px(3.)).child(
        div()
            .flex_1()
            .min_w_0()
            .truncate()
            .text_size(theme::font(10.5))
            .font_weight(theme::LABEL_WEIGHT)
            .text_color(p.muted)
            .child(metric_name(metric)),
    );
    if arrange {
        header = header
            .child(
                desktop
                    .btn_small_icon_named(
                        SharedString::from(format!("task-chart-up-{}", metric.key())),
                        label("tasksTimeline.moveChartUp"),
                        "ChevronUp",
                        12.,
                        Tone::Ghost,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(prefs) = &mut this.tasks.chart_prefs {
                            prefs.move_visible_by(metric, -1);
                            this.prefs.set("taskCharts", prefs);
                        }
                        cx.notify();
                    })),
            )
            .child(
                desktop
                    .btn_small_icon_named(
                        SharedString::from(format!("task-chart-down-{}", metric.key())),
                        label("tasksTimeline.moveChartDown"),
                        "ChevronDown",
                        12.,
                        Tone::Ghost,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(prefs) = &mut this.tasks.chart_prefs {
                            prefs.move_visible_by(metric, 1);
                            this.prefs.set("taskCharts", prefs);
                        }
                        cx.notify();
                    })),
            );
    }
    header = header.child(
        desktop
            .btn_small_icon_named(
                SharedString::from(format!("task-chart-remove-{}", metric.key())),
                label("tasksTimeline.removeChart"),
                "CloseIcon",
                12.,
                Tone::Ghost,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                if let Some(prefs) = &mut this.tasks.chart_prefs {
                    prefs.set_shown(metric, false);
                    this.prefs.set("taskCharts", prefs);
                }
                cx.notify();
            })),
    );
    let drop_after = Rc::new(Cell::new(false));
    let chart_anchor = SharedString::from(format!("task-chart-{}", metric.key()));
    let directory = div()
        .relative()
        .w(px(directory_width))
        .flex_shrink_0()
        .h_full()
        .pl(px(10.))
        .pr(px(6.))
        .py(px(4.))
        .border_r_1()
        .border_color(p.stroke.opacity(0.55))
        .flex()
        .flex_col()
        .justify_center()
        .gap(px(2.))
        .child(header)
        .child(
            div()
                .truncate()
                .text_size(theme::font(8.5))
                .text_color(p.faint)
                .child(if paired {
                    format!(
                        "{} / {}",
                        label("tasksTimeline.scope.machine"),
                        scope_name(scope, task)
                    )
                } else {
                    label("tasksTimeline.machineOnly")
                }),
        );
    let plot_area = div()
        .flex_1()
        .min_w_0()
        .h_full()
        .flex()
        .flex_row()
        .child(
            div()
                .relative()
                .flex_1()
                .min_w_0()
                .h_full()
                .py(px(3.))
                .child(div().relative().size_full().child(plot).children(readout))
                .child(
                    canvas(
                        {
                            let measured = measured.clone();
                            move |bounds, _, cx| {
                                let width = f32::from(bounds.size.width);
                                if width > 1.
                                    && measured
                                        .read(cx)
                                        .is_none_or(|previous| (previous - width).abs() > 0.5)
                                {
                                    measured.update(cx, |previous, _| *previous = Some(width));
                                }
                                bounds
                            }
                        },
                        |_, _, _, _| {},
                    )
                    .absolute()
                    .inset_0(),
                )
                .child(anchor_probe(
                    SharedString::from(format!("task-chart-plot-{}", metric.key())),
                    desktop.nav.anchors.clone(),
                )),
        )
        .child(axis_labels(p, plot_height, max, format));
    let mut card = div()
        .id(chart_anchor.clone())
        .w_full()
        .h(px(height))
        .flex()
        .flex_row()
        .pr(px(scrollbar::SIZE))
        .border_b_1()
        .border_color(if arrange {
            p.accent.opacity(0.6)
        } else {
            p.stroke_strong.opacity(0.55)
        })
        .when(arrange, |row| row.bg(p.accent.opacity(0.045)))
        .child(directory)
        .child(plot_area)
        .child(anchor_probe(chart_anchor, desktop.nav.anchors.clone()));
    if arrange {
        card = card
            .cursor_grab()
            .on_drag(MetricDrag(metric), |_, _, _, cx| cx.new(|_| DragGhost))
            .on_drag_move({
                let drop_after = drop_after.clone();
                move |event: &DragMoveEvent<MetricDrag>, _, _| {
                    drop_after.set(event.event.position.y > event.bounds.center().y);
                }
            })
            .on_drop(cx.listener(move |this, drag: &MetricDrag, _, cx| {
                if let Some(prefs) = &mut this.tasks.chart_prefs {
                    if drop_after.get() {
                        let index = prefs
                            .order
                            .iter()
                            .position(|item| *item == metric)
                            .unwrap_or(0);
                        let before = prefs.order.get(index + 1).copied();
                        prefs.move_metric(drag.0, before);
                    } else {
                        prefs.move_metric(drag.0, Some(metric));
                    }
                    this.prefs.set("taskCharts", prefs);
                }
                cx.notify();
            }));
    }
    card.into_any_element()
}

fn grid(p: Palette, height: f32) -> AnyElement {
    let mut grid = div().absolute().inset_0();
    for index in 0..5 {
        let top = height * index as f32 / 4.;
        let edge = index == 0 || index == 4;
        let line = div().absolute().left_0().right_0().top(px(top));
        grid = grid.child(if edge {
            line.h(px(1.)).bg(p.stroke_strong.opacity(0.85))
        } else {
            line.h(px(0.))
                .border_t_1()
                .border_dashed()
                .border_color(p.stroke_strong.opacity(0.55))
        });
    }
    grid.into_any_element()
}

/// The value scale beside a plot, aligned with its grid lines. Keeping it in
/// its own column keeps labels off the curves.
fn axis_labels(p: Palette, height: f32, max: f64, format: MetricFormat) -> AnyElement {
    let mut column = div().relative().w(px(AXIS_WIDTH)).flex_shrink_0().h_full();
    for index in [0usize, 2, 4] {
        let top = (3. + height * index as f32 / 4. - 5.).max(0.);
        let value = max * (4 - index) as f64 / 4.;
        column = column.child(
            div()
                .absolute()
                .left(px(6.))
                .top(px(top))
                .line_height(px(10.))
                .text_size(theme::font(8.5))
                .font_features(theme::tabular())
                .text_color(p.faint.opacity(0.9))
                .whitespace_nowrap()
                .child(format.value(value)),
        );
    }
    column.into_any_element()
}

fn curve_element(line: ChartLine, start: i64, end: i64, max: f64) -> AnyElement {
    let points = line.points.clone();
    div()
        .absolute()
        .inset_0()
        .child(
            canvas(
                move |bounds, _, _| bounds,
                move |bounds, _, window, _| {
                    paint_polyline(
                        window,
                        bounds,
                        &points,
                        start,
                        end,
                        max,
                        line.color,
                        line.dashed,
                    );
                },
            )
            .size_full(),
        )
        .into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn paint_polyline(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    points: &[(i64, Option<f64>, bool)],
    start: i64,
    end: i64,
    max: f64,
    color: Hsla,
    dashed: bool,
) {
    use gpui_kit::gpui::{PathBuilder, point, px};
    let width = f32::from(bounds.size.width);
    let height = f32::from(bounds.size.height);
    let span = end.saturating_sub(start).max(1) as f32;
    if width <= 1. || height <= 1. {
        return;
    }
    let mut builder = PathBuilder::stroke(px(if dashed { 1.3 } else { 1.6 }));
    if dashed {
        builder = builder.dash_array(&[px(5.), px(3.)]);
    }
    let origin = bounds.origin;
    let mut drawing = false;
    for (at, value, gap_before) in points {
        let Some(value) = value.filter(|v| v.is_finite()) else {
            drawing = false;
            continue;
        };
        if *gap_before {
            drawing = false;
        }
        if *at < start.saturating_sub(35_000) {
            continue;
        }
        if *at > end.saturating_add(35_000) {
            break;
        }
        let x = ((*at - start) as f32 / span).clamp(0., 1.) * width;
        let y = height - 4. - ((value / max).clamp(0., 1.) as f32 * (height - 9.));
        let point = point(origin.x + px(x), origin.y + px(y));
        if !drawing {
            builder.move_to(point);
            drawing = true;
        } else {
            builder.line_to(point);
        }
    }
    let Ok(path) = builder.build() else {
        return;
    };
    window.paint_path(path, color.opacity(if dashed { 0.82 } else { 0.96 }));
}

fn nice_bytes(value: f64) -> f64 {
    if value <= 0. {
        return 1024. * 1024. * 1024.;
    }
    let base = 1024f64;
    let power = value.log(base).floor().max(0.);
    let unit = base.powf(power);
    let scaled = value / unit;
    let step = if scaled <= 1. {
        1.
    } else if scaled <= 2. {
        2.
    } else if scaled <= 5. {
        5.
    } else {
        10.
    };
    step * unit
}

fn nice_rate(value: f64) -> f64 {
    if value <= 0. {
        return 1024. * 1024.;
    }
    nice_bytes(value)
}

fn nice_temperature(value: f64) -> f64 {
    ((value.max(40.) / 10.).ceil() * 10.).clamp(40., 150.)
}

fn nice_watts(value: f64) -> f64 {
    if value <= 0. {
        return 10.;
    }
    let magnitude = 10f64.powf(value.log10().floor());
    let scaled = value / magnitude;
    let step = if scaled <= 1. {
        1.
    } else if scaled <= 2. {
        2.
    } else if scaled <= 5. {
        5.
    } else {
        10.
    };
    step * magnitude
}

#[cfg(test)]
mod tests {
    use super::{
        CHART_HEIGHT_DEFAULT, CHART_HEIGHT_MAX, CHART_HEIGHT_MIN, CHART_HEIGHT_STEP,
        clamp_chart_height,
    };

    #[test]
    fn chart_height_clamps_and_rounds() {
        assert_eq!(clamp_chart_height(0.), CHART_HEIGHT_MIN);
        assert_eq!(clamp_chart_height(500.), CHART_HEIGHT_MAX);
        assert_eq!(clamp_chart_height(60.4), 60.);
        assert_eq!(clamp_chart_height(60.6), 61.);
        assert_eq!(clamp_chart_height(f32::NAN), CHART_HEIGHT_DEFAULT);
        assert_eq!(clamp_chart_height(f32::INFINITY), CHART_HEIGHT_DEFAULT);
        assert_eq!(
            clamp_chart_height(CHART_HEIGHT_MIN - CHART_HEIGHT_STEP),
            CHART_HEIGHT_MIN
        );
        assert_eq!(
            clamp_chart_height(CHART_HEIGHT_MAX + CHART_HEIGHT_STEP),
            CHART_HEIGHT_MAX
        );
    }
}
