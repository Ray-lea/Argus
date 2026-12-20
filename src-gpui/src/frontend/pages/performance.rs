use super::*;
use crate::frontend::units::{ByteUnit, ByteUnitExt, GIGA};
mod battery_npu;
mod cpu;
mod cpu_motion;
mod disk;
mod disk_details;
mod engines;
mod gpu_details;
mod kernel_fade;
mod memory;
mod memory_details;
mod network;
mod network_topology;
pub(in crate::frontend) mod rail;
mod rail_view;
mod telemetry;

use battery_npu::{battery_state, npu_percent};
use charts::{ChartHeight, Line, Look, MetricFormat, Scale};
use cpu::{CoreKind, has_die_temperature};
pub(in crate::frontend) use cpu::{KERNEL_TIME, cpu_power, cpu_temperature};
use rail_view::Device;
#[cfg(test)]
use rail_view::{available_devices, selected_device};

/// Live figures: `repeat(auto-fill, minmax(120px, 1fr))` with 14 × 20 gaps.
const STAT_MIN: f32 = 120.;
/// Narrowest the figures' columns go where one more of them spares a row.
const STAT_TIGHT: f32 = 112.;
const STAT_GAP_X: f32 = 20.;
const STAT_GAP_Y: f32 = 14.;
/// Gap between the figures and the specs beside them.
const STATS_GAP: f32 = 28.;
/// Gap between the figures and the specs under them.
const STACK_GAP: f32 = 20.;
/// Widest a figure's explanation runs before it wraps.
const HINT_WIDTH: f32 = 420.;
/// How far a control in a details card's head reaches above and below the
/// title's line (a segmented control is 32 px tall).
const CARD_CONTROL_OVERHANG: f32 = 6.;
/// Figures and specs go side by side once the figures' share holds this many
/// columns: with fewer, the figures take more rows beside the specs than both
/// take stacked.
const SIDE_COLUMNS: usize = 3;
/// Narrowest a column of the specs under the figures at the base font size.
const SPECS_MIN: f32 = 280.;
/// Smallest chart heights before the page scrolls (main, half, small).
const MAIN_MIN: f32 = 120.;
const HALF_MIN: f32 = 80.;
const SMALL_MIN: f32 = 64.;

/// How a view arranges its live figures and its specs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct StatsLayout {
    /// The specs go under the figures instead of beside them.
    stacked: bool,
    /// The figures' columns.
    columns: u16,
    /// The columns the specs are spread over: one beside the figures.
    spec_columns: u16,
}

/// Arranges `figures` and `specs` rows in `width`. The fewer rows they take,
/// the more of the card's height the charts keep before the view scrolls.
fn stats_layout(
    width: f32,
    cpu: bool,
    text_scale: f32,
    figures: usize,
    specs: usize,
) -> StatsLayout {
    let fit = |width: f32, min: f32, gap: f32| {
        ((width + gap) / (min * text_scale + gap)).floor().max(1.) as usize
    };
    let share = if cpu {
        (width - STATS_GAP) / 2.
    } else {
        (width - STATS_GAP) * 1.1 / 2.1
    };
    let stacked = fit(share, STAT_MIN, STAT_GAP_X) < SIDE_COLUMNS;
    let stats_width = if stacked { width } else { share };
    let base = fit(stats_width, STAT_MIN, STAT_GAP_X);
    let tight = fit(stats_width, STAT_TIGHT, STAT_GAP_X);
    // Tighter columns only where they spare a row. Several rows are as even
    // as they go, so that the last one is not left with a figure or two; a
    // single row keeps the usual columns.
    let rows = figures.div_ceil(tight);
    let columns = if rows > 1 {
        figures.div_ceil(rows)
    } else {
        base.max(figures)
    };
    // Under the figures the specs use the width too. No column for one row.
    let spec_columns = if stacked {
        fit(width, SPECS_MIN, STAT_GAP_X).min(specs.div_ceil(2).max(1))
    } else {
        1
    };
    StatsLayout {
        stacked,
        columns: columns as u16,
        spec_columns: spec_columns as u16,
    }
}

// ---- Formatting ------------------------------------------------

fn missing() -> String {
    label("format.missing")
}
fn ghz(mhz: f64) -> String {
    crate::regional::number!("{:.2} GHz", mhz / 1000.)
}
/// Gigabytes to a tenth, without the symbol (`gb_symbol`).
fn gb(bytes: f64) -> String {
    ByteUnit::current().gigabytes(bytes)
}
fn gb_symbol() -> String {
    ByteUnit::current().symbol(GIGA).into()
}
fn fmt_cache(bytes: f64) -> String {
    ByteUnit::current().cache(bytes)
}
/// A drive's capacity in the chosen byte units.
fn fmt_capacity(bytes: f64) -> String {
    ByteUnit::current().capacity(bytes)
}
/// A figure split into number and unit: "912.0" + "MB".
fn split(value: String) -> (String, Option<String>) {
    match value.split_once(' ') {
        Some((number, unit)) => (number.into(), Some(unit.into())),
        None => (value, None),
    }
}
fn duration(seconds: f64) -> String {
    let seconds = if seconds.is_finite() {
        seconds.max(0.)
    } else {
        0.
    };
    let total_minutes = (seconds / 60.).round() as u64;
    let hours = total_minutes / 60;
    let minutes = total_minutes % 60;
    if hours > 0 {
        tr!(
            "performance.battery.hoursMinutes",
            hours = hours,
            minutes = minutes
        )
    } else {
        tr!("performance.battery.minutes", minutes = minutes)
    }
}
fn or_missing(value: &str) -> String {
    if value.is_empty() {
        missing()
    } else {
        value.into()
    }
}
/// How a grid's cards move. They glide only once this display has been laid
/// out at its real size (`measured`): entering the page or switching device or
/// view places them at once, while later resizes and layout changes animate.
fn settle_policy(
    id: &'static str,
    measured: bool,
    window: &mut Window,
    cx: &mut App,
) -> gpui_kit::base::motion::Transition {
    let settled = window.use_keyed_state(id, cx, |_, _| false);
    if *settled.read(cx) {
        return theme::transition();
    }
    if measured {
        settled.update(cx, |settled, _| *settled = true);
    }
    gpui_kit::base::motion::Transition::new(std::time::Duration::ZERO)
}
/// Splits text such as "5<u>d</u> 14:00:00" into plain and small runs.
fn rich_runs(template: &str) -> Vec<(String, bool)> {
    let mut runs = Vec::new();
    let mut rest = template;
    while let Some(start) = rest.find("<u>") {
        if start > 0 {
            runs.push((rest[..start].to_owned(), false));
        }
        let tail = &rest[start + 3..];
        let end = tail.find("</u>").unwrap_or(tail.len());
        runs.push((tail[..end].to_owned(), true));
        rest = tail.get(end + 4..).unwrap_or("");
    }
    if !rest.is_empty() {
        runs.push((rest.to_owned(), false));
    }
    runs
}

impl Desktop {
    /// The device list, the CPU graphs' view, core type and kernel time layer,
    /// and the logical processors' grid as tests see them (test control
    /// `inspectLayout`).
    pub(in crate::frontend) fn performance_test_state(&self) -> Value {
        let devices = self.listed_devices();
        let shown = self.shown_devices(&devices);
        let selected = rail_view::selected_device(&devices, &shown, &self.perf.device);
        let mut hidden = self.hidden_devices().into_iter().collect::<Vec<_>>();
        hidden.sort();
        // The listed devices whose rows show their names.
        let nameless = self.nameless_devices();
        let named = devices
            .iter()
            .zip(&shown)
            .filter(|(device, shown)| **shown && Self::shown_model(device, &nameless).is_some())
            .map(|(device, _)| device.id.as_str())
            .collect::<Vec<_>>();
        let (room, shows) = self.perf.core_grid_size.get();
        let kinds = self
            .snapshot
            .as_deref()
            .map(|snap| CoreKind::present(&snap.hardware.cpu))
            .unwrap_or_default();
        let canvas_bounds = self.perf.topology_scroll.bounds();
        let canvas_origin = [
            f32::from(canvas_bounds.origin.x),
            f32::from(canvas_bounds.origin.y),
        ];
        let scroll_offset = self.perf.topology_scroll.offset();
        let scroll_offset = [f32::from(scroll_offset.x), f32::from(scroll_offset.y)];
        json!({
            "devices": devices
                .iter()
                .zip(&shown)
                .filter(|(_, shown)| **shown)
                .map(|(device, _)| device.id.as_str())
                .collect::<Vec<_>>(),
            "hidden": hidden,
            "named": named,
            "diskOrder": self.disk_order().key(),
            "arranged": self.prefs.get::<Vec<String>>(rail::ORDER, Vec::new()),
            "selected": devices.get(selected).map(|device| device.id.as_str()),
            "kernelTime": self.prefs.get(KERNEL_TIME, true),
            "cpuMode": self.perf.cpu_mode,
            "coreFilter": self.core_filter(&kinds),
            "overallSeries": self.chart_series("cpu-overall-plot"),
            "coreSeries": self.chart_series("cpu-0"),
            "coreColumns": self.perf.core_columns.get(),
            "coreRoom": [f32::from(room.width), f32::from(room.height), f32::from(shows)],
            "coreCaption": match self.perf.core_caption.get() {
                model::CoreCaption::Full => "full",
                model::CoreCaption::Short => "short",
                model::CoreCaption::Hidden => "hidden",
            },
            "coreKinds": kinds
                .into_iter()
                .map(CoreKind::key)
                .collect::<Vec<_>>(),
            "diskDetails": self.disk_details_test_state(),
            "networkTopology": self.perf.network_topology,
            "topologyNodes": self
                .snapshot
                .as_deref()
                .map(|snapshot| snapshot.hardware.topology.ports.len())
                .unwrap_or(0),
            "topologyFirewallHits": self
                .snapshot
                .as_deref()
                .and_then(|snapshot| snapshot.hardware.topology.firewall.hits),
            "topologyFirewallBlockedHits": self
                .snapshot
                .as_deref()
                .and_then(|snapshot| snapshot.hardware.topology.firewall.blocked_hits),
            "topologyFirewallBlockedHitsRate": self
                .snapshot
                .as_deref()
                .and_then(|snapshot| snapshot.hardware.topology.firewall.blocked_hits_rate),
            "topologyBlockedEdges": self
                .snapshot
                .as_deref()
                .map(|snapshot| {
                    snapshot
                        .hardware
                        .topology
                        .edges
                        .iter()
                        .filter(|edge| edge.blocked)
                        .count()
                })
                .unwrap_or(0),
            "topologyZoom": self.perf.topology_layout.zoom,
            "topologySelected": self.perf.topology_selected.len(),
            "topologySelection": self
                .perf
                .topology_selected
                .iter()
                .cloned()
                .collect::<std::collections::BTreeSet<_>>()
                .into_iter()
                .collect::<Vec<_>>(),
            "topologyNodesAt": self
                .perf
                .topology_layout
                .nodes
                .iter()
                .map(|node| {
                    json!({
                        "id": node.id,
                        "x": node.x,
                        "y": node.y,
                        "collapsed": node.collapsed,
                    })
                })
                .collect::<Vec<_>>(),
            "topologyMarquee": self.perf.topology_marquee.map(|marquee| {
                json!({
                    "start": [f32::from(marquee.start.x), f32::from(marquee.start.y)],
                    "end": [f32::from(marquee.end.x), f32::from(marquee.end.y)],
                })
            }),
            "topologyCanvasOrigin": canvas_origin,
            "topologyScrollOffset": scroll_offset,
            "networkAnalysisExpanded": self.perf.network_analysis.expanded,
            "networkAnalysisDetectAttempted": self.perf.network_analysis.detect_attempted,
            "networkAnalysisDetecting": self.perf.network_analysis.detecting,
            "networkAnalysisInstalled": self.perf.network_analysis.install.is_some(),
            "networkAnalysisGui": self
                .perf
                .network_analysis
                .install
                .as_ref()
                .is_some_and(|install| install.gui_available()),
            "networkAnalysisHasFile": self.perf.network_analysis.file_path.is_some(),
            "networkAnalysisPackets": self
                .perf
                .network_analysis
                .summary
                .as_ref()
                .map(|summary| summary.packets.len())
                .unwrap_or(0),
            "networkAnalysisConversations": self
                .perf
                .network_analysis
                .summary
                .as_ref()
                .map(|summary| summary.conversations.len())
                .unwrap_or(0),
            "networkAnalysisTab": match self.perf.network_analysis.tab {
                state::NetworkAnalysisTab::Packets => "packets",
                state::NetworkAnalysisTab::Conversations => "conversations",
            },
            "networkAnalysisHasError": self.perf.network_analysis.error.is_some(),
            "firewallCenterExpanded": self.perf.firewall_center.expanded,
            "firewallCenterDetectAttempted": self.perf.firewall_center.detect_attempted,
            "firewallCenterDetecting": self.perf.firewall_center.detecting,
            "firewallCenterProductCount": self.perf.firewall_center.products.len(),
            "firewallCenterInstalledCount": self
                .perf
                .firewall_center
                .products
                .iter()
                .filter(|product| product.installed)
                .count(),
            "firewallCenterRunningCount": self
                .perf
                .firewall_center
                .products
                .iter()
                .filter(|product| product.running)
                .count(),
            "firewallCenterHasError": self.perf.firewall_center.error.is_some(),
        })
    }

    // ---- Shared building blocks ------------------------------------------------

    /// A view's title, the controls that follow it, and the model on the right.
    fn perf_head(
        &self,
        title: String,
        model: Option<String>,
        controls: Option<AnyElement>,
    ) -> AnyElement {
        // `.perf-head`: the model on the title's baseline. Short of room, the
        // model gives way first, then the controls go on under the title,
        // and a title too long for the row alone ends in an ellipsis.
        div()
            .flex()
            .flex_shrink_0()
            .items_baseline()
            .justify_between()
            .gap_4()
            .mb(px(14.))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .min_w_0()
                    .items_center()
                    .gap_x(px(14.))
                    .gap_y(px(8.))
                    // Cut across only: the large title's glyphs may reach
                    // above and below its line.
                    .child(
                        div()
                            .min_w_0()
                            .overflow_x_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .font_family(theme::display_font())
                            .text_size(theme::font_dimension("pageTitleSize"))
                            .font_weight(theme::LABEL_WEIGHT)
                            .child(title),
                    )
                    .children(controls.map(|controls| div().flex_shrink_0().child(controls))),
            )
            .when_some(model.filter(|m| !m.is_empty()), |d, model| {
                d.child(
                    div()
                        .min_w_0()
                        .flex_shrink(1000.)
                        .truncate()
                        .text_size(theme::font(15.))
                        .text_color(self.nav.palette.muted)
                        .text_right()
                        .child(model),
                )
            })
            .into_any_element()
    }
    /// A live figure: label, large value with a small unit, and an optional note in another unit.
    fn stat(
        &self,
        title: impl Into<SharedString>,
        value: impl Into<SharedString>,
        unit: Option<String>,
        note: Option<String>,
    ) -> AnyElement {
        let value = left_to_right(div().flex().items_baseline().child(value.into()).when_some(
            unit,
            |d, unit| {
                d.child(
                    div()
                        .ml(px(2.))
                        .text_size(theme::font(13.))
                        .text_color(self.nav.palette.muted)
                        .child(unit),
                )
            },
        ))
        .into_any_element();
        self.stat_element(title, value, note)
    }
    fn stat_element(
        &self,
        title: impl Into<SharedString>,
        value: AnyElement,
        note: Option<String>,
    ) -> AnyElement {
        // A long label (often a translation) wraps to a second line instead of
        // being cut off. Tiles stay top-aligned: some carry a note under the
        // value, so pushing values to the row's bottom would misalign them.
        div()
            .min_w_0()
            .flex()
            .flex_col()
            .child(
                div()
                    .text_size(theme::font(12.))
                    .text_color(self.nav.palette.muted)
                    .line_clamp(2)
                    .text_ellipsis()
                    .child(title.into()),
            )
            .child(
                div()
                    .font_family(theme::display_font())
                    .text_size(theme::font_dimension("metricSize"))
                    .whitespace_nowrap()
                    .child(value),
            )
            .when_some(note, |d, note| {
                d.child(
                    div()
                        .mt(px(1.))
                        .text_size(theme::font(12.))
                        .text_color(self.nav.palette.faint)
                        .child(note),
                )
            })
            .into_any_element()
    }
    /// A figure explained on hover, as the interface's `title` does. The
    /// explanation wraps like a system tooltip instead of running off the window.
    fn hinted(&self, id: &'static str, hint: Option<String>, stat: AnyElement) -> AnyElement {
        let hint = hint.map(SharedString::from);
        match hint {
            Some(hint) => div()
                .id(id)
                .relative()
                .min_w_0()
                .child(stat)
                // Where tests hover the figure.
                .when(self.options.test, |d| {
                    let anchors = self.nav.anchors.clone();
                    d.child(
                        canvas(
                            move |bounds, _, _| {
                                anchors.borrow_mut().insert(id.into(), bounds);
                            },
                            |_, _, _, _| {},
                        )
                        .absolute()
                        .inset_0(),
                    )
                })
                .tooltip(move |window, cx| {
                    widgets::wrapping_tooltip(hint.clone(), px(HINT_WIDTH), window, cx)
                })
                .into_any_element(),
            None => stat,
        }
    }
    /// A figure split into number and unit.
    fn stat_parts(&self, title: String, value: String) -> AnyElement {
        let (number, unit) = split(value);
        self.stat(title, number, unit, None)
    }
    /// Uptime to the second: days, then hh:mm:ss, which keeps its width as it ticks.
    fn uptime_value(&self, milliseconds: f64) -> AnyElement {
        let seconds = (milliseconds / 1000.).floor() as u64;
        let days = seconds / 86400;
        let clock = format!(
            "{:02}:{:02}:{:02}",
            seconds % 86400 / 3600,
            seconds % 3600 / 60,
            seconds % 60
        );
        if days == 0 {
            return div().child(clock).into_any_element();
        }
        let text = tr!("format.uptimeExact", days = days, clock = clock);
        div()
            .flex()
            .items_baseline()
            .children(rich_runs(&text).into_iter().map(|(run, small)| {
                if small {
                    div()
                        .ml(px(2.))
                        .text_size(theme::font(13.))
                        .text_color(self.nav.palette.muted)
                        .child(run)
                } else {
                    div().whitespace_nowrap().child(run.replace(' ', "\u{a0}"))
                }
            }))
            .into_any_element()
    }
    /// Labels and values in two columns: the labels as wide as the longest, the values the rest.
    fn info_list(&self, rows: Vec<(String, AnyElement)>) -> AnyElement {
        div()
            .grid()
            .grid_cols_max_content(2)
            .gap_x(px(20.))
            .gap_y(px(6.))
            .items_start()
            .children(rows.into_iter().flat_map(|(name, value)| {
                [
                    div()
                        .text_color(self.nav.palette.muted)
                        .whitespace_nowrap()
                        .child(name)
                        .into_any_element(),
                    div().min_w_0().child(value).into_any_element(),
                ]
            }))
            .into_any_element()
    }
    /// A view's live figures and its specs (`info_list` rows): side by side in
    /// a wide card, the specs in columns under the figures in a narrower one
    /// (`stats_layout`).
    fn perf_stats(
        &self,
        stats: Vec<AnyElement>,
        specs: Vec<(String, AnyElement)>,
        cpu: bool,
        window: &Window,
    ) -> AnyElement {
        let width = self.detail_width(window);
        let StatsLayout {
            stacked,
            columns,
            spec_columns,
        } = stats_layout(
            width,
            cpu,
            f32::from(theme::font(13.)) / 13.,
            stats.len(),
            specs.len(),
        );
        let grid = div()
            .min_w_0()
            .grid()
            .grid_cols(columns)
            .gap_x(px(STAT_GAP_X))
            .gap_y(px(STAT_GAP_Y))
            .content_start()
            .children(stats);
        if specs.is_empty() {
            return div()
                .mt(px(20.))
                .flex_shrink_0()
                .child(grid)
                .into_any_element();
        }
        let info = if spec_columns > 1 {
            // In reading order down each column, the columns as even as they go.
            let rows = specs.len().div_ceil(usize::from(spec_columns));
            let mut specs = specs.into_iter().peekable();
            let mut lists = Vec::new();
            while specs.peek().is_some() {
                lists.push(self.info_list(specs.by_ref().take(rows).collect()));
            }
            // The figures' column gap: the columns line up with an even grid of figures.
            div()
                .grid()
                .grid_cols(lists.len() as u16)
                .gap_x(px(STAT_GAP_X))
                // A shorter column keeps its row spacing.
                .items_start()
                .children(lists)
                .into_any_element()
        } else {
            self.info_list(specs)
        };
        let info = div().min_w_0().child(info);
        div()
            .mt(px(20.))
            .flex_shrink_0()
            .flex()
            .map(|d| {
                if stacked {
                    d.flex_col()
                        .gap(px(STACK_GAP))
                        .child(grid.w_full())
                        .child(info.w_full())
                } else {
                    d.gap(px(STATS_GAP))
                        .items_start()
                        .child(
                            grid.flex_grow(if cpu { 1. } else { 1.1 })
                                .flex_shrink(1.)
                                .flex_basis(px(0.)),
                        )
                        .child(info.flex_grow(1.).flex_shrink(1.).flex_basis(px(0.)))
                }
            })
            .into_any_element()
    }
    fn perf_note(&self, note: String) -> AnyElement {
        div()
            .mt(px(18.))
            .flex_shrink_0()
            .max_w(px(640.))
            .text_size(theme::font(12.))
            .text_color(self.nav.palette.faint)
            .child(note)
            .into_any_element()
    }
    /// A details card's surface: its padding, border and fill.
    fn card_frame(&self, alert: bool) -> Div {
        let p = self.nav.palette;
        div()
            .min_w_0()
            .pt(px(14.))
            .px(px(16.))
            .pb(px(16.))
            .border_1()
            .border_color(if alert {
                p.danger.opacity(0.45)
            } else {
                p.stroke
            })
            .rounded(px(8.))
            .bg(p.layer)
    }
    /// A details card's title (with an optional note), a one-line summary on the right, and its body.
    fn card(
        &self,
        title: String,
        note: Option<String>,
        summary: Option<String>,
        alert: bool,
        body: impl IntoElement,
    ) -> AnyElement {
        let p = self.nav.palette;
        let summary = div()
            .flex_1()
            .min_w_0()
            .truncate()
            .text_right()
            .text_size(theme::font(12.))
            .text_color(if alert { p.danger } else { p.muted })
            .child(summary.unwrap_or_default());
        self.card_headed(title, note, summary.into_any_element(), alert, body)
    }
    /// A details card whose head ends in a control in place of the summary.
    /// The control overhangs the title's line rather than heighten the head,
    /// so the card's body stays where a card without one puts it. Where the
    /// title leaves it too little room it takes a line of its own, at the
    /// right: it keeps its width (no `min_w_0`), and the head wraps.
    fn card_with_control(
        &self,
        title: String,
        note: Option<String>,
        control: AnyElement,
        body: impl IntoElement,
    ) -> AnyElement {
        let control = div()
            .flex_1()
            .flex()
            .justify_end()
            .my(px(-CARD_CONTROL_OVERHANG))
            .child(control);
        self.card_headed(title, note, control.into_any_element(), false, body)
    }
    fn card_headed(
        &self,
        title: String,
        note: Option<String>,
        trailing: AnyElement,
        alert: bool,
        body: impl IntoElement,
    ) -> AnyElement {
        let p = self.nav.palette;
        self.card_frame(alert)
            .child(
                div()
                    .flex()
                    // Only a control wraps: a summary shrinks and truncates.
                    .flex_wrap()
                    .items_baseline()
                    .gap_4()
                    .mb(px(12.))
                    .child(
                        div()
                            .flex_none()
                            .flex()
                            .items_baseline()
                            .text_size(theme::font(14.))
                            .font_weight(theme::LABEL_WEIGHT)
                            .child(title)
                            .when_some(note, |d, note| {
                                d.child(
                                    div()
                                        .ml(px(6.))
                                        .text_size(theme::font(12.))
                                        .font_weight(FontWeight::NORMAL)
                                        .text_color(p.muted)
                                        .child(note),
                                )
                            }),
                    )
                    .child(trailing),
            )
            .child(body)
            .into_any_element()
    }
    /// The toolbar above a view's charts: right-aligned controls.
    fn perf_toolbar(&self, controls: Vec<AnyElement>) -> AnyElement {
        div()
            .flex()
            // Controls too wide for a narrow view take a row each rather
            // than run out of it on the left.
            .flex_wrap()
            .flex_shrink_0()
            .justify_end()
            .gap_2()
            .mt(px(-6.))
            .mb(px(8.))
            .children(controls)
            .into_any_element()
    }

    // ---- Detail views ------------------------------------------------------------

    fn hardware_page(&self, key: &str) -> DevicePage {
        DevicePage::saved(&self.prefs.get::<String>(key, String::new()))
    }

    fn hardware_tabs(&self, key: &'static str, page: DevicePage, cx: &Context<Self>) -> AnyElement {
        self.segments(
            key,
            DevicePage::ALL
                .iter()
                .map(|&choice| {
                    (
                        label(&format!("performance.cpu.page.{choice}")),
                        None,
                        FrontendAction::Preference(key.into(), json!(choice)),
                        page == choice,
                    )
                })
                .collect(),
            cx,
        )
    }

    fn device_view(
        &mut self,
        device: &Device,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let details = match device.kind {
            "cpu" => self.perf.cpu_page == DevicePage::Details,
            "disk" => self.perf.disk_page == DevicePage::Details,
            "memory" => self.hardware_page("memoryPage") == DevicePage::Details,
            "gpu" => self.hardware_page("gpuPage") == DevicePage::Details,
            _ => false,
        };
        let body = div()
            .flex()
            .flex_col()
            .pt(px(16.))
            .px(px(20.))
            .pb(px(20.))
            .when(!details, |d| d.flex_1().flex_shrink_0());
        let content = match device.kind {
            "cpu" => self.cpu_view(window, cx),
            "memory" => self.memory_view(window, cx),
            "disk" => self.disk_view(device, window, cx),
            "network" => {
                if self.perf.network_topology {
                    if self.snapshot.is_some() {
                        let topology = self
                            .snapshot
                            .as_deref()
                            .map(|snapshot| snapshot.hardware.topology.clone())
                            .unwrap_or_default();
                        self.topology_view(&topology, window, cx)
                    } else {
                        Vec::new()
                    }
                } else {
                    self.nic_view(device, window, cx)
                }
            }
            "gpu" => self.gpu_view(device, window, cx),
            "npu" => self.npu_view(device, window, cx),
            "battery" => self.battery_view(device, window, cx),
            _ => Vec::new(),
        };
        body.children(content).into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Palette, StatsLayout, available_devices, cpu_power, npu_percent, selected_device,
        stats_layout,
    };

    #[test]
    fn the_cpu_shows_one_power_figure() {
        use argus_core::hardware::CpuPower;
        let both = CpuPower {
            package: Some(88.4),
            cores: Some(73.1),
            graphics: Some(2.0),
            memory: None,
        };
        assert_eq!(
            cpu_power(&both),
            Some((88.4f32 as f64, "performance.cpu.packagePower"))
        );
        let cores = CpuPower {
            package: None,
            cores: Some(12.5),
            graphics: None,
            memory: None,
        };
        assert_eq!(cpu_power(&cores), Some((12.5, "performance.cpu.corePower")));
        // A valid zero is a reading; graphics power is not the CPU's.
        assert_eq!(
            cpu_power(&CpuPower {
                package: Some(0.0),
                ..Default::default()
            }),
            Some((0.0, "performance.cpu.packagePower"))
        );
        assert_eq!(
            cpu_power(&CpuPower {
                graphics: Some(3.0),
                ..Default::default()
            }),
            None
        );
        assert_eq!(cpu_power(&CpuPower::default()), None);
    }

    #[test]
    fn performance_figures_and_specs_stack_before_large_text_collides() {
        for cpu in [false, true] {
            let layout = |width, scale| stats_layout(width, cpu, scale, 10, 8);
            assert!(layout(480., 1.).stacked);
            assert!(!layout(900., 1.).stacked);
            // Large text stacks them, in columns no narrower than it allows.
            let large = layout(900., 20. / 13.);
            let columns = f32::from(large.columns);
            let column = (900. - (columns - 1.) * super::STAT_GAP_X) / columns;
            assert!(large.stacked && column >= super::STAT_TIGHT * 20. / 13.);
            assert_eq!(layout(80., 20. / 13.).columns, 1);
        }
    }

    /// Rows of figures and of specs a layout takes, and whether one is under the other.
    fn rows(layout: StatsLayout, figures: usize, specs: usize) -> (usize, usize) {
        (
            figures.div_ceil(usize::from(layout.columns)),
            specs.div_ceil(usize::from(layout.spec_columns)),
        )
    }

    #[test]
    fn the_default_window_spreads_figures_and_specs_over_its_width() {
        // The detail card of a 1000 px window beside the default device list.
        let width = 664.;
        // A hybrid CPU with sensors: ten figures in two rows, the specs in two columns.
        let cpu = stats_layout(width, true, 1., 10, 8);
        assert!(cpu.stacked);
        assert_eq!(rows(cpu, 10, 8), (2, 4));
        // Tighter columns only where they spare a row; several rows are even.
        assert_eq!(stats_layout(width, false, 1., 7, 8).columns, 4);
        assert_eq!(stats_layout(width, false, 1., 6, 4).columns, 3);
        assert_eq!(stats_layout(width, false, 1., 5, 4).columns, 5);
        assert_eq!(stats_layout(width, false, 1., 2, 5).columns, 4);
        // No column of specs for a single row.
        assert_eq!(stats_layout(width, false, 1., 2, 2).spec_columns, 1);
        assert_eq!(stats_layout(width, false, 1., 2, 3).spec_columns, 2);
        // A narrow card keeps the specs in one list.
        assert_eq!(stats_layout(464., true, 1., 10, 8).spec_columns, 1);
    }

    #[test]
    fn a_wider_card_takes_no_more_height() {
        // A figure is 44 px with 14 px between rows, a spec 18 px with 6 px.
        let height = |layout: StatsLayout, figures: usize, specs: usize| {
            let (figure_rows, spec_rows) = rows(layout, figures, specs);
            let figures = figure_rows as f32 * 58. - 14.;
            let specs = spec_rows as f32 * 24. - 6.;
            if layout.stacked {
                figures + super::STACK_GAP + specs
            } else {
                figures.max(specs)
            }
        };
        for cpu in [false, true] {
            for (figures, specs) in [
                (11, 8),
                (10, 8),
                (8, 8),
                (7, 8),
                (7, 7),
                (6, 4),
                (5, 4),
                (2, 5),
            ] {
                let mut previous = (f32::INFINITY, true);
                for width in (300..=1600).map(|width| width as f32) {
                    let layout = stats_layout(width, cpu, 1., figures, specs);
                    let now = height(layout, figures, specs);
                    // Going side by side may cost the gap of a row of figures:
                    // the arrangement follows the width alone, the same for
                    // every device.
                    let allowed = if layout.stacked == previous.1 {
                        0.
                    } else {
                        super::STAT_GAP_Y
                    };
                    assert!(
                        now <= previous.0 + allowed,
                        "{figures} figures and {specs} specs grow from {} to {now} at {width}",
                        previous.0
                    );
                    previous = (now, layout.stacked);
                    if !layout.stacked {
                        assert_eq!(layout.spec_columns, 1);
                    }
                }
            }
        }
    }

    #[test]
    fn npu_selection_survives_another_adapter_leaving() {
        use argus_core::{
            Snapshot,
            hardware::{Hardware, NpuStats},
        };
        let adapter = |id: &str| NpuStats {
            id: id.into(),
            name: "Example NPU".into(),
            util: None,
        };
        let list = |npus: Vec<NpuStats>| {
            let snapshot = Snapshot {
                hardware: Hardware {
                    npus,
                    ..Default::default()
                },
                ..Default::default()
            };
            available_devices(Some(&snapshot), Palette::default())
        };
        let listed = list(vec![adapter("a"), adapter("b")]);
        let npus: Vec<_> = listed.iter().filter(|d| d.kind == "npu").collect();
        assert_eq!(
            [npus[0].id.as_str(), npus[1].id.as_str()],
            ["npu:a", "npu:b"]
        );
        assert_ne!(npus[0].stable, npus[1].stable);
        for (devices, expected) in [(vec![adapter("b")], "npu:b"), (vec![], "cpu")] {
            let listed = list(devices);
            let index = selected_device(&listed, &vec![true; listed.len()], "npu:b");
            assert_eq!(listed[index].id, expected);
        }
        assert_eq!(
            npu_percent(&NpuStats {
                util: None,
                ..Default::default()
            }),
            None
        );
        assert_eq!(
            npu_percent(&NpuStats {
                util: Some(0.0),
                ..Default::default()
            }),
            Some(0)
        );
    }
}
