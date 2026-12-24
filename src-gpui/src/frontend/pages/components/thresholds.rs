//! The thresholds: when the readings of the monitors and the tray icon
//! count as high (amber) or critical (red), and how long a value must stay
//! past a limit before its colour changes. One table, a row for each
//! metric with limits (`Metric::LIMITED`): its value now, coloured as the
//! monitors colour it at once, its limits and its hold.
use super::*;
use crate::frontend::monitors::{
    Gauge, Level, MonitorPatch, metric_key, offered_anywhere, pair_level,
};
use crate::frontend::pages::settings::BODY_INDENT;
use crate::frontend::widgets::ButtonExt;
use crate::settings::{LIMIT_HOLDS, Limit, ThresholdsPatch};
use argus_view_logic::heat::{GPU_HOT, HIGH, LOW_BATTERY};
use argus_view_logic::units::{ByteUnit, MEGA};
use gpui_kit::base::ElementExt;

/// The columns' widths beside the reading's name, a limit's box and what
/// comes before it (a check box, a "≤").
const NOW: f32 = 80.;
const LIMIT: f32 = 142.;
const HOLD: f32 = 96.;
const RESET: f32 = 28.;
const BOX: f32 = 60.;
const LEAD: f32 = 30.;
/// The least width of a reading's name, beside its limits on one line: the
/// whole row then fits the page at the window's default width.
const NAME: f32 = 110.;
/// Between a row's columns, and between its lines once it wraps.
const GAP: f32 = 8.;
/// Inside a row (and the header) at either end.
const SIDE: f32 = 8.;
/// Before a row's limits: on a line of their own, they start under the
/// name past its dot.
const INDENT: f32 = 16.;
/// The dot of a reading's colour before its name.
const DOT: f32 = 8.;

/// A row's reading and its value now, with `name_width` for the name (every
/// row's the same, see `threshold_table`). Its limits ([`limits_part`]) go
/// on a line of their own where the row has no room for both. Alone on a
/// line narrower than that (a long name in the smallest window), the name is
/// cut short rather than the value now being pushed past the table's edge,
/// where it would be cut off.
fn reading_part(name: impl IntoElement, now: impl IntoElement, name_width: f32) -> Div {
    div()
        .flex_1()
        .flex_basis(px(name_width + GAP + NOW))
        .min_w_0()
        .flex()
        .items_center()
        .gap(px(GAP))
        .child(name)
        .child(now)
}

/// What a metric's row is called: its device ("CPU") and its reading on it
/// ("温度"), as the monitors' readings are named on this page.
fn reading_names(metric: Metric) -> (String, String) {
    let device = match metric {
        Metric::Cpu | Metric::CpuTemperature | Metric::CpuClock | Metric::CpuPower => {
            label("components.metrics.group.cpu")
        }
        Metric::Memory | Metric::Swap | Metric::MemoryTemperature => {
            label("components.metrics.group.memory")
        }
        Metric::Gpu
        | Metric::GpuTemperature
        | Metric::GpuHotspot
        | Metric::GpuMemoryTemperature
        | Metric::GpuMemory
        | Metric::GpuClock
        | Metric::GpuPower
        | Metric::GpuFan => label("components.metrics.group.gpu"),
        Metric::Disk | Metric::DiskActive | Metric::DiskTemperature => {
            label("components.metrics.group.disk")
        }
        Metric::Network | Metric::IpAddress | Metric::LocalIp => {
            label("components.metrics.group.network")
        }
        Metric::BoardFan => label("components.metrics.group.board"),
        _ => label("components.metric.battery.name"),
    };
    let option = label(&format!("components.metric.{}.option", metric_key(metric)));
    (device, option)
}

/// A row's limits, its hold and its reset, kept together on a line where
/// it has room, as in the window's default width; in a narrower window
/// they go on as many lines as they need rather than past its edge, from
/// the row's start in a compact table.
fn limits_part(cells: impl IntoIterator<Item = AnyElement>, compact: bool) -> Div {
    div()
        .flex_initial()
        .min_w_0()
        .when(!compact, |part| part.ml(px(INDENT)))
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(GAP))
        .children(cells)
}

/// Whether the thresholds' table, `width` logical pixels wide under its
/// card's title, is laid out compactly: where a limit's cell would not fit
/// on a line of its own past a row's indent (zoomed in, in the smallest
/// window). The table then takes the card's indent back, its rows' limits
/// lose theirs, and the columns' cells shrink to their line (`cell`).
fn compact_at(width: f32) -> bool {
    width > 0. && width - 2. * SIDE - INDENT < LIMIT
}

/// A column's cell `width` wide, as its heading is: narrower where a
/// compact table's line is (`compact_at`).
fn cell(width: f32, compact: bool) -> Div {
    let cell = div().w(px(width));
    if compact {
        cell.flex_initial().min_w_0()
    } else {
        cell.flex_none()
    }
}

/// A row's reading and its value now ([`reading_part`]); in a compact
/// table (`compact_at`) the value goes on a line of its own where the name
/// leaves it no room, at the end as beside the name.
fn row_reading(
    name: impl IntoElement,
    now: impl IntoElement,
    name_width: f32,
    compact: bool,
) -> Div {
    if compact {
        reading_part(name, div().ml_auto().flex_none().child(now), name_width).flex_wrap()
    } else {
        reading_part(name, now, name_width)
    }
}

/// A row's height.
const ROW: f32 = 44.;

/// What a metric's limits are measured in.
#[derive(Clone, Copy, PartialEq)]
enum Unit {
    Percent,
    Celsius,
    Gigahertz,
    Watts,
    Rpm,
    /// Bytes a second, shown in megabytes or megabits a second.
    Rate,
}

impl Unit {
    fn of(metric: Metric) -> Self {
        match metric {
            Metric::CpuTemperature
            | Metric::MemoryTemperature
            | Metric::GpuTemperature
            | Metric::GpuHotspot
            | Metric::GpuMemoryTemperature
            | Metric::DiskTemperature => Unit::Celsius,
            Metric::CpuClock | Metric::GpuClock => Unit::Gigahertz,
            Metric::CpuPower | Metric::GpuPower => Unit::Watts,
            Metric::GpuFan | Metric::BoardFan => Unit::Rpm,
            Metric::Disk | Metric::Network => Unit::Rate,
            _ => Unit::Percent,
        }
    }

    /// The largest figure a box takes.
    fn most(self) -> f64 {
        match self {
            Unit::Percent => 100.,
            Unit::Celsius => 150.,
            Unit::Gigahertz => 20.,
            Unit::Watts => 2000.,
            Unit::Rpm => 20_000.,
            Unit::Rate => 1_000_000.,
        }
    }
}

/// Which limit a box holds.
#[derive(Clone, Copy, PartialEq)]
enum Edge {
    High,
    Critical,
}

/// What a limit's box is kept by (`overlay.inputs`).
fn box_key(metric: Metric, edge: Edge) -> String {
    let edge = match edge {
        Edge::High => "high",
        Edge::Critical => "critical",
    };
    format!("limit-{}-{edge}", metric_key(metric))
}

/// The high limit a metric keeps with none set; none for a disk's
/// temperature (its own warning temperature) and a rate (none at all).
fn built_in(metric: Metric) -> Option<f64> {
    match metric {
        Metric::Battery => Some(LOW_BATTERY),
        Metric::GpuHotspot | Metric::GpuMemoryTemperature => Some(GPU_HOT),
        Metric::DiskTemperature
        | Metric::CpuClock
        | Metric::CpuPower
        | Metric::GpuClock
        | Metric::GpuPower
        | Metric::GpuFan
        | Metric::BoardFan
        | Metric::Disk
        | Metric::Network => None,
        _ => Some(HIGH),
    }
}

/// What a rate's figure stands for, in bytes a second, and what it is
/// called: megabytes as the byte units count them, or megabits.
fn rate_scale(metric: Metric, network_bits: bool) -> (f64, String) {
    if metric == Metric::Network && network_bits {
        (1_000_000. / 8., "Mbps".into())
    } else {
        let units = ByteUnit::current();
        (units.multiple(MEGA), units.rate_symbol(MEGA).to_string())
    }
}

/// `limit` with one of its limits turned off, keeping its value for when it
/// is turned on again, or turned on, at the value it had or else at the one
/// `offered`; none where there is none to turn on at.
fn toggled(mut limit: Limit, edge: Edge, offered: impl FnOnce() -> Option<f64>) -> Option<Limit> {
    let (value, off) = match edge {
        Edge::High => (&mut limit.high, &mut limit.high_off),
        Edge::Critical => (&mut limit.critical, &mut limit.critical_off),
    };
    match value.take() {
        Some(set) => *off = Some(set),
        None => *value = Some(off.take().or_else(offered)?),
    }
    Some(limit)
}

fn ordered_critical(preferred: f64, high: Option<f64>, maximum: f64, falling: bool) -> Option<f64> {
    let preferred = preferred.clamp(0., maximum);
    let Some(high) = high else {
        return Some(preferred);
    };
    let tenths = high * 10.;
    let offered = if falling {
        preferred.min((tenths.ceil() - 1.) / 10.)
    } else {
        preferred.max((tenths.floor() + 1.) / 10.)
    };
    (0. ..=maximum).contains(&offered).then_some(offered)
}

/// Whether a box's text changes the limit `set`: anything but the limit as
/// written for `scale`. A box left as filled saves nothing, so a rate rounded
/// for display never replaces the limit it shows.
fn edits(text: &str, set: Option<f64>, scale: f64) -> bool {
    text != written_limit(set, scale)
}

fn written_limit(value: Option<f64>, scale: f64) -> String {
    let Some(value) = value else {
        return String::new();
    };
    let figure = value / scale;
    if (figure - figure.round()).abs() < 0.05 {
        crate::regional::number!("{:.0}", figure.round())
    } else {
        crate::regional::number!("{figure:.1}")
    }
}

/// The value now: a single value's text, or a pair's faster rate with its
/// mark, and the level it reaches.
fn now_text(gauge: &Gauge) -> (String, Level) {
    match gauge.parts.as_slice() {
        [part] => (part.text.clone(), gauge.level),
        parts => {
            let faster = (0..parts.len())
                .max_by(|a, b| {
                    let rate = |at: &usize| parts[*at].value.unwrap_or(0.);
                    rate(a).total_cmp(&rate(b))
                })
                .unwrap_or(0);
            let part = &parts[faster];
            (
                format!("{} {}", part.mark, part.text),
                pair_level(gauge, faster),
            )
        }
    }
}

impl Desktop {
    /// The thresholds section: the table of limits.
    pub(super) fn threshold_cards(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<super::super::section_rail::SectionCard> {
        if self.monitors.threshold_rate_scales != Some(self.threshold_rate_scales()) {
            self.refill_limit_boxes(window, cx);
        }
        let body = self.threshold_table(window, cx);
        let metric_terms = self.limited_metrics().into_iter().flat_map(|metric| {
            let (device, option) = reading_names(metric);
            [
                label(&format!("components.metric.{}.name", metric_key(metric))),
                format!("{device} {option}"),
            ]
        });
        vec![
            self.setting_with_body(
                "thresholds",
                "WarningIcon",
                "components.thresholds.title",
                "components.thresholds.desc",
                body,
            )
            .with_terms(metric_terms),
        ]
    }

    /// The metrics the table lists: those with limits, but for the readings
    /// this computer does not report, unless one has limits set or a monitor
    /// shows it.
    fn limited_metrics(&self) -> Vec<Metric> {
        let settings = &self.held.settings;
        let chosen = |readings: &[Reading], metric: Metric| {
            readings.iter().any(|reading| reading.metric == metric)
        };
        Metric::LIMITED
            .into_iter()
            .filter(|&metric| {
                offered_anywhere(self.snapshot.as_deref(), metric)
                    || self.set_limit(metric) != Limit::default()
                    || chosen(&settings.desktop_monitor.metrics, metric)
                    || chosen(&settings.taskbar_monitor.metrics, metric)
            })
            .collect()
    }

    /// A metric's limits as set: the default (the built-in ones) when none.
    fn set_limit(&self, metric: Metric) -> Limit {
        self.held
            .settings
            .thresholds
            .0
            .get(&metric.name())
            .copied()
            .unwrap_or_default()
    }

    fn threshold_rate_scales(&self) -> [f64; 2] {
        [Metric::Disk, Metric::Network].map(|metric| self.limit_scale(metric))
    }

    fn limit_scale(&self, metric: Metric) -> f64 {
        match Unit::of(metric) {
            Unit::Rate => rate_scale(metric, self.bits()).0,
            _ => 1.,
        }
    }

    fn limit_text(&self, metric: Metric, value: Option<f64>) -> String {
        written_limit(value, self.limit_scale(metric))
    }

    /// The limit a box's text gives: none for an empty box, an error for
    /// text that is no figure in range.
    fn limit_value(&self, metric: Metric, text: &str) -> Result<Option<f64>, ()> {
        let text = text.trim();
        if text.is_empty() {
            return Ok(None);
        }
        let figure: f64 = text.replace(',', ".").parse().map_err(|_| ())?;
        let unit = Unit::of(metric);
        if !figure.is_finite() || figure < 0. || figure > unit.most() {
            return Err(());
        }
        let figure = (figure * 10.).round() / 10.;
        Ok(Some(figure * self.limit_scale(metric)))
    }

    fn power_limit(&self, metric: Metric) -> Option<f64> {
        let snap = self.snapshot.as_deref()?;
        match metric {
            Metric::CpuPower => {
                use argus_core::hardware::CpuMetricKind;
                let sensors = snap.hardware.cpu_sensors.as_ref()?;
                sensors
                    .metrics
                    .iter()
                    .find(|m| m.kind == CpuMetricKind::Pl1Watts)
                    .or_else(|| {
                        sensors
                            .metrics
                            .iter()
                            .find(|m| m.kind == CpuMetricKind::TdpWatts)
                    })
                    .map(|m| f64::from(m.value))
                    .filter(|w| w.is_finite() && *w > 0.)
            }
            Metric::GpuPower => argus_view_logic::monitor_projection::main_gpu(&snap.hardware)
                .and_then(|g| g.board_power_limit)
                .map(f64::from)
                .filter(|w| w.is_finite() && *w > 0.),
            _ => None,
        }
    }

    fn offered_high(&self, metric: Metric) -> f64 {
        match metric {
            Metric::CpuClock => 4.5,
            Metric::GpuClock => 2.2,
            Metric::CpuPower => self.power_limit(metric).map_or(65., |w| (w * 0.8).round()),
            Metric::GpuPower => self.power_limit(metric).map_or(80., |w| (w * 0.8).round()),
            Metric::GpuFan | Metric::BoardFan => 2500.,
            Metric::Disk => 50. * self.limit_scale(metric),
            Metric::Network => self.offered_rate(),
            _ => built_in(metric).unwrap_or(HIGH),
        }
    }

    /// The critical limit offered as it is turned on.
    fn offered_critical(&self, metric: Metric) -> Option<f64> {
        let high = self.set_limit(metric).high;
        let preferred = match metric {
            Metric::Battery => 10.,
            Metric::CpuClock => 5.2,
            Metric::GpuClock => 2.6,
            Metric::CpuPower | Metric::GpuPower => self.power_limit(metric).map_or_else(
                || {
                    if metric == Metric::CpuPower {
                        85.
                    } else {
                        100.
                    }
                },
                |w| (w * 0.95).round(),
            ),
            Metric::GpuFan | Metric::BoardFan => 3200.,
            Metric::GpuHotspot | Metric::GpuMemoryTemperature => 105.,
            Metric::Disk | Metric::Network => {
                high.unwrap_or_else(|| self.offered_high(metric)) * 4.
            }
            _ => 95.,
        };
        let scale = self.limit_scale(metric);
        ordered_critical(
            preferred / scale,
            high.or_else(|| built_in(metric)).map(|value| value / scale),
            Unit::of(metric).most(),
            metric == Metric::Battery,
        )
        .map(|value| value * scale)
    }

    /// The rate limit offered as it is turned on: 5 in the box's unit.
    fn offered_rate(&self) -> f64 {
        5. * self.limit_scale(Metric::Network)
    }

    fn save_limit(
        &mut self,
        metric: Metric,
        limit: Limit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let limit = limit.sanitized();
        if limit == self.set_limit(metric) {
            return;
        }
        self.change_monitor(
            MonitorPatch::Thresholds(ThresholdsPatch {
                limits: [(metric.name(), Some(limit))].into(),
                ..Default::default()
            }),
            window,
            cx,
        );
    }

    /// Puts `text` in a limit's box, where it has one.
    fn fill_box(
        &mut self,
        metric: Metric,
        edge: Edge,
        text: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(input) = self.overlay.inputs.get(&box_key(metric, edge)).cloned()
            && input.read(cx).value() != text.as_str()
        {
            input.update(cx, |state, cx| state.set_value(text, window, cx));
        }
    }

    /// Puts the limits as set into the boxes not being typed in, after they
    /// changed elsewhere than in their boxes (a test's control) or the rate
    /// units changed. A rate box being typed in is refilled too when its
    /// units change: its text was written for the old ones.
    pub(in crate::frontend) fn refill_limit_boxes(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let scales = self.threshold_rate_scales();
        let old_scales = self.monitors.threshold_rate_scales.replace(scales);
        for metric in Metric::LIMITED {
            let units_changed = match metric {
                Metric::Disk => old_scales.is_none_or(|old| old[0] != scales[0]),
                Metric::Network => old_scales.is_none_or(|old| old[1] != scales[1]),
                _ => false,
            };
            let set = self.set_limit(metric);
            for (edge, value) in [(Edge::High, set.high), (Edge::Critical, set.critical)] {
                let typing = self
                    .overlay
                    .inputs
                    .get(&box_key(metric, edge))
                    .is_some_and(|input| input.read(cx).focus_handle(cx).is_focused(window));
                if !typing || units_changed {
                    let text = self.limit_text(metric, value);
                    self.fill_box(metric, edge, text, window, cx);
                }
            }
        }
    }

    /// Roll back only the submitted text. A newer draft must survive the failed save.
    pub(in crate::frontend) fn restore_limit_boxes(
        &mut self,
        previous: &crate::settings::Thresholds,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        for metric in Metric::LIMITED {
            let old = previous.limit(metric);
            let set = self.set_limit(metric);
            for (edge, before, after) in [
                (Edge::High, old.high, set.high),
                (Edge::Critical, old.critical, set.critical),
            ] {
                if before != after
                    && let Some(input) = self.overlay.inputs.get(&box_key(metric, edge))
                    && !edits(&input.read(cx).value(), before, self.limit_scale(metric))
                {
                    self.fill_box(metric, edge, self.limit_text(metric, after), window, cx);
                }
            }
        }
    }

    /// Saves what a limit's box holds, as Enter is pressed or it is left; a
    /// figure out of range puts back the limit as set. A high limit typed
    /// as the built-in one is the built-in one. A box still holding the
    /// limit as set, refilled when the rate units change, saves nothing.
    fn save_limit_box(
        &mut self,
        metric: Metric,
        edge: Edge,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(input) = self.overlay.inputs.get(&box_key(metric, edge)).cloned() else {
            return;
        };
        let text = input.read(cx).value().to_string();
        let mut limit = self.set_limit(metric);
        let set = match edge {
            Edge::High => limit.high,
            Edge::Critical => limit.critical,
        };
        if !edits(&text, set, self.limit_scale(metric)) {
            return;
        }
        let kept = match self.limit_value(metric, &text) {
            Ok(value) => {
                match edge {
                    Edge::High => {
                        limit.high = value.filter(|value| Some(*value) != built_in(metric))
                    }
                    Edge::Critical => limit.critical = value,
                }
                true
            }
            Err(()) => false,
        };
        let shown = match edge {
            Edge::High => limit.high,
            Edge::Critical => limit.critical,
        };
        let shown = self.limit_text(metric, shown);
        self.fill_box(metric, edge, shown, window, cx);
        if kept {
            self.save_limit(metric, limit, window, cx);
        }
    }

    /// A limit's box, made once and kept: Enter or leaving it saves it.
    fn limit_box(
        &mut self,
        metric: Metric,
        edge: Edge,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<InputState> {
        let key = box_key(metric, edge);
        if let Some(input) = self.overlay.inputs.get(&key).cloned() {
            return input;
        }
        let set = self.set_limit(metric);
        let text = self.limit_text(
            metric,
            match edge {
                Edge::High => set.high,
                Edge::Critical => set.critical,
            },
        );
        let input = cx.new(|cx| {
            let mut state = InputState::new(window, cx);
            state.set_value(text, window, cx);
            state
        });
        self.subscriptions.push(cx.subscribe_in(
            &input,
            window,
            move |this, _, event, window, cx| match event {
                InputEvent::PressEnter { .. } | InputEvent::Blur => {
                    this.save_limit_box(metric, edge, window, cx);
                    cx.notify();
                }
                _ => {}
            },
        ));
        self.overlay.inputs.insert(key, input.clone());
        input
    }

    /// Turns a limit off, keeping its value, or on again, at the value it
    /// had or, never set, at the value offered.
    fn toggle_limit(
        &mut self,
        metric: Metric,
        edge: Edge,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(limit) = toggled(self.set_limit(metric), edge, || match edge {
            Edge::High => Some(self.offered_high(metric)),
            Edge::Critical => self.offered_critical(metric),
        }) else {
            return;
        };
        let value = match edge {
            Edge::High => limit.high,
            Edge::Critical => limit.critical,
        };
        let text = self.limit_text(metric, value);
        self.fill_box(metric, edge, text, window, cx);
        self.save_limit(metric, limit, window, cx);
    }

    /// Puts back a metric's built-in limits, or every metric's.
    fn reset_limits(
        &mut self,
        metric: Option<Metric>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let patch = match metric {
            Some(metric) => ThresholdsPatch {
                limits: [(metric.name(), None)].into(),
                ..Default::default()
            },
            None => ThresholdsPatch {
                reset: true,
                ..Default::default()
            },
        };
        for each in Metric::LIMITED {
            if metric.is_none_or(|metric| metric == each) {
                for edge in [Edge::High, Edge::Critical] {
                    self.fill_box(each, edge, String::new(), window, cx);
                }
            }
        }
        self.change_monitor(MonitorPatch::Thresholds(patch), window, cx);
    }

    /// Whether the thresholds' table is laid out compactly (`compact_at`),
    /// as wide as it was last laid out.
    fn thresholds_compact(&self) -> bool {
        compact_at(self.monitors.threshold_width.get())
    }

    /// The limits' table: a header, a row for each metric with limits, and
    /// a line of notes with the button that puts back every limit.
    fn threshold_table(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.nav.palette;
        let metrics = self.limited_metrics();
        let readings = metrics.iter().copied().map(Reading::from);
        let now = self.preview_gauges(&readings.collect::<Vec<_>>());
        // Room for the longest name: where it does not fit beside the
        // limits, every row's limits go on a line of their own (in some
        // languages already at the window's default width) rather than the
        // name being cut.
        let font = theme::font(13.);
        let name_width = metrics.iter().fold(NAME, |width, metric| {
            let (device, option) = reading_names(*metric);
            let text = theme::text_width(&device, font, window, cx)
                + theme::text_width(&option, font, window, cx);
            width.max(DOT + 2. * GAP + f32::from(text.ceil()))
        });
        let compact = self.thresholds_compact();
        // A column's heading, after a dot of its colour where it has one.
        let head = |key: &str, width: f32, dot: Option<Hsla>| {
            cell(width, compact)
                .flex()
                .items_center()
                .gap(px(6.))
                .children(dot.map(|color| div().size(px(8.)).rounded_full().bg(color)))
                .child(label(key))
        };
        // Wraps as the rows do, so that its headings stay over their columns.
        let header = div()
            .flex()
            .flex_wrap()
            .items_center()
            .min_h(px(30.))
            .py(px(6.))
            .px(px(SIDE))
            .gap(px(GAP))
            .border_b_1()
            .border_color(p.stroke)
            .text_size(theme::font(12.))
            .text_color(p.faint)
            .child(row_reading(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(label("components.thresholds.reading")),
                head("components.thresholds.now", NOW, None).justify_end(),
                name_width,
                compact,
            ))
            .child(limits_part(
                [
                    head("components.thresholds.high", LIMIT, Some(p.heat)).into_any_element(),
                    head("components.thresholds.critical", LIMIT, Some(p.danger))
                        .into_any_element(),
                    head("components.thresholds.hold", HOLD, None).into_any_element(),
                    cell(RESET, compact).into_any_element(),
                ],
                compact,
            ));
        let rows = metrics
            .iter()
            .zip(&now)
            .map(|(metric, gauge)| self.threshold_row(*metric, gauge, name_width, window, cx))
            .collect::<Vec<_>>();
        let any_set = !self.held.settings.thresholds.0.is_empty();
        let reset_label = label("components.thresholds.resetAll");
        let reset_all = self
            .btn_small("thresholds-reset", "", None, Tone::Plain)
            .accessibility_label(reset_label.clone())
            .child(div().min_w_0().whitespace_normal().child(reset_label))
            .max_w_full()
            .whitespace_normal()
            .min_h(px(24.))
            .h_auto()
            .inert(!any_set)
            .child(crate::frontend::layout::anchor_probe(
                "thresholds-reset",
                self.nav.anchors.clone(),
            ))
            .on_click(cx.listener(|this, _, window, cx| this.reset_limits(None, window, cx)));
        // The button goes under the note, at the end, where beside it the
        // note would be left less than this.
        const NOTE: f32 = 120.;
        let footer = div()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_x(px(16.))
            .gap_y(px(8.))
            .pt(px(10.))
            .child(
                div()
                    .flex_1()
                    .flex_basis(px(NOTE))
                    .min_w_0()
                    .text_size(theme::font(12.))
                    .text_color(p.faint)
                    .child(label("components.thresholds.note")),
            )
            .child(div().ml_auto().max_w_full().child(reset_all));
        // Measured as laid out, as wide as under the card's title: where
        // that calls for the other layout, the page is drawn again.
        let width = self.monitors.threshold_width.clone();
        let owner = cx.entity().downgrade();
        div()
            .flex()
            .flex_col()
            .when(compact, |table| table.ml(px(-BODY_INDENT)))
            .text_size(theme::font(13.))
            .child(header)
            .children(rows)
            .child(footer)
            .on_prepaint(move |bounds, window, cx| {
                let laid =
                    table_width(f32::from(bounds.size.width), compact, window.scale_factor());
                if width.replace(laid) != laid && compact_at(laid) != compact {
                    window.defer(cx, move |_, cx| {
                        let _ = owner.update(cx, |_, cx| cx.notify());
                    });
                }
            })
            .into_any_element()
    }

    /// A metric's row: its name (`name_width` where it has room), its value
    /// now, its limits, its hold, and a button to put back its built-in
    /// limits once any is set.
    fn threshold_row(
        &mut self,
        metric: Metric,
        gauge: &Gauge,
        name_width: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.nav.palette;
        let key = metric_key(metric);
        let set = self.set_limit(metric);
        let unit = match Unit::of(metric) {
            Unit::Percent => "%".to_owned(),
            Unit::Celsius => "°C".to_owned(),
            Unit::Gigahertz => "GHz".to_owned(),
            Unit::Watts => "W".to_owned(),
            Unit::Rpm => "RPM".to_owned(),
            Unit::Rate => rate_scale(metric, self.bits()).1,
        };
        // A battery is low (high) going down.
        let below = metric == Metric::Battery;
        let (device, option) = reading_names(metric);
        let compact = self.thresholds_compact();
        // In a compact table the name asks for its whole width: the value
        // now goes on a line of its own where it has no room beside it
        // (`reading_part`).
        let name = if compact {
            div().flex_auto()
        } else {
            div().flex_1()
        };
        let name = name
            .min_w_0()
            .flex()
            .items_center()
            .gap(px(GAP))
            .child(
                div()
                    .flex_none()
                    .size(px(DOT))
                    .rounded_full()
                    .bg(metric_color(metric, p)),
            )
            .child(div().flex_none().child(device))
            .child(div().min_w_0().truncate().text_color(p.muted).child(option));
        let (text, level) = now_text(gauge);
        let now = div()
            .w(px(NOW))
            .flex_none()
            .text_right()
            .truncate()
            .font_weight(FontWeight::MEDIUM)
            .text_color(match level {
                Level::Normal => p.ink,
                Level::High => p.heat,
                Level::Critical => p.danger,
            })
            .child(text);
        // A limit turned off shows the value it comes back at.
        let high = self.limit_cell(
            metric,
            Edge::High,
            (built_in(metric).is_none() && metric != Metric::DiskTemperature)
                .then_some(set.high.is_some()),
            match metric {
                Metric::DiskTemperature => label("components.thresholds.reported"),
                _ => self.limit_text(
                    metric,
                    Some(set.high_off.unwrap_or_else(|| self.offered_high(metric))),
                ),
            },
            below,
            &unit,
            window,
            cx,
        );
        let critical = self.limit_cell(
            metric,
            Edge::Critical,
            Some(set.critical.is_some()),
            self.limit_text(
                metric,
                set.critical_off.or_else(|| self.offered_critical(metric)),
            ),
            below,
            &unit,
            window,
            cx,
        );
        let holds = LIMIT_HOLDS
            .iter()
            .map(|seconds| match seconds {
                0 => label("components.thresholds.atOnce"),
                seconds => {
                    argus_core::tr!("components.thresholds.seconds", seconds = *seconds).to_string()
                }
            })
            .collect::<Vec<_>>();
        let hold = self.select(
            format!("thresholds-{key}-hold"),
            label("components.thresholds.hold"),
            holds,
            LIMIT_HOLDS.iter().position(|seconds| *seconds == set.hold),
            false,
            move |this, index, window, cx| {
                let mut limit = this.set_limit(metric);
                limit.hold = LIMIT_HOLDS[index];
                this.save_limit(metric, limit, window, cx);
            },
            cx,
        );
        let reset = (set != Limit::default()).then(|| {
            self.btn_small_glyph(
                format!("thresholds-{key}-reset"),
                "",
                "ResetIcon",
                14.,
                Tone::Ghost,
            )
            .accessibility_label(label("components.thresholds.reset"))
            .tooltip(move |window, cx| {
                widgets::tooltip(label("components.thresholds.reset"), window, cx)
            })
            .child(crate::frontend::layout::anchor_probe(
                format!("thresholds-{key}-reset"),
                self.nav.anchors.clone(),
            ))
            .on_click(
                cx.listener(move |this, _, window, cx| this.reset_limits(Some(metric), window, cx)),
            )
        });
        div()
            .id(SharedString::from(format!("thresholds-{key}")))
            .flex()
            .flex_wrap()
            .items_center()
            .min_h(px(ROW))
            .py(px(6.))
            .px(px(SIDE))
            .gap(px(GAP))
            .border_b_1()
            .border_color(p.stroke.opacity(0.7))
            .child(row_reading(name, now, name_width, compact))
            .child(limits_part(
                [
                    high,
                    critical,
                    cell(HOLD, compact).child(hold).into_any_element(),
                    cell(RESET, compact)
                        .flex()
                        .justify_center()
                        .children(reset)
                        .into_any_element(),
                ],
                compact,
            ))
            .into_any_element()
    }

    /// A limit's cell: a box to check where the limit can be off (`on`), a
    /// "≤" before a limit reached going down, the box (`placeholder` what
    /// holds while it is empty, or what checking it puts in) and the unit.
    #[allow(clippy::too_many_arguments)]
    fn limit_cell(
        &mut self,
        metric: Metric,
        edge: Edge,
        on: Option<bool>,
        placeholder: String,
        below: bool,
        unit: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.nav.palette;
        let input = self.limit_box(metric, edge, window, cx);
        let enabled = on.unwrap_or(true);
        let key = box_key(metric, edge);
        let check = on.map(|on| {
            Button::new(SharedString::from(format!("{key}-on")))
                .flex_none()
                .role(Role::CheckBox)
                .aria_toggled(if on { Toggled::True } else { Toggled::False })
                .accessibility_label(label(match edge {
                    Edge::High => "components.thresholds.high",
                    Edge::Critical => "components.thresholds.critical",
                }))
                .inert(!on && placeholder.is_empty())
                .child(self.check_box(on, false))
                .child(crate::frontend::layout::anchor_probe(
                    format!("{key}-on"),
                    self.nav.anchors.clone(),
                ))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.toggle_limit(metric, edge, window, cx)
                }))
        });
        let field = self.text_field(
            &input,
            widgets::input(&input).disabled(!enabled),
            placeholder.into(),
            enabled,
            window,
            cx,
        );
        let sign = below.then(|| {
            div()
                .flex_none()
                .text_color(p.muted)
                .when(!enabled, |sign| sign.opacity(0.45))
                .child("≤")
        });
        // A compact table's cell narrower than its content cuts the unit
        // short.
        let compact = self.thresholds_compact();
        cell(LIMIT, compact)
            .flex()
            .items_center()
            .gap(px(6.))
            // Before the box in every row, so that the boxes line up: the
            // check box at the start, the "≤" against the box.
            .child(
                div()
                    .w(px(LEAD))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(div().flex_none().children(check))
                    .children(sign),
            )
            .child(div().w(px(BOX)).flex_none().child(field.child(
                crate::frontend::layout::anchor_probe(key, self.nav.anchors.clone()),
            )))
            .child(
                div()
                    .when(compact, |text| text.min_w_0())
                    .when(!compact, |text| text.flex_none())
                    .truncate()
                    .text_color(p.muted)
                    .when(!enabled, |text| text.opacity(0.45))
                    .child(unit.to_owned()),
            )
            .into_any_element()
    }
}

fn table_width(width: f32, compact: bool, scale: f32) -> f32 {
    let device = gpui_kit::gpui::round_to_device_pixel;
    let indent = if compact {
        device(BODY_INDENT, scale)
    } else {
        0.
    };
    (device(width, scale) - indent) / scale
}

#[cfg(test)]
mod tests {
    use super::{Edge, Limit, Metric, edits, ordered_critical, rate_scale, toggled, written_limit};

    #[test]
    fn a_limit_turned_off_and_on_again_comes_back_as_it_was() {
        let typed = Limit {
            critical: Some(42.),
            hold: 3,
            ..Default::default()
        };
        let off = toggled(typed, Edge::Critical, || Some(95.)).unwrap();
        assert_eq!(
            (off.critical, off.critical_off, off.hold),
            (None, Some(42.), 3)
        );
        let on = toggled(off, Edge::Critical, || Some(95.)).unwrap();
        assert_eq!(on, typed);
        // Never set, it comes on at the value offered, or not at all.
        let fresh = toggled(Limit::default(), Edge::High, || Some(5e6)).unwrap();
        assert_eq!((fresh.high, fresh.high_off), (Some(5e6), None));
        assert_eq!(toggled(Limit::default(), Edge::Critical, || None), None);
        // The other limit is left as it is.
        let both = Limit {
            high: Some(4.8),
            critical_off: Some(5.6),
            ..Default::default()
        };
        assert_eq!(
            toggled(both, Edge::High, || None).unwrap(),
            Limit {
                high_off: Some(4.8),
                critical_off: Some(5.6),
                ..Default::default()
            }
        );
    }

    #[test]
    fn disk_thresholds_keep_byte_units_when_network_uses_bits() {
        assert_eq!(
            rate_scale(Metric::Disk, true),
            rate_scale(Metric::Disk, false)
        );
        assert_eq!(rate_scale(Metric::Network, true), (125_000., "Mbps".into()));
    }

    #[test]
    fn suggested_critical_thresholds_keep_the_warning_range() {
        assert_eq!(ordered_critical(5.2, Some(6.), 20., false), Some(6.1));
        assert_eq!(
            ordered_critical(3200., Some(4000.), 20_000., false),
            Some(4000.1)
        );
        assert_eq!(ordered_critical(10., Some(8.), 100., true), Some(7.9));
        assert_eq!(ordered_critical(5.2, Some(20.), 20., false), None);
        assert_eq!(ordered_critical(10., Some(0.), 100., true), None);
    }

    #[test]
    fn compact_table_stays_compact_after_reclaiming_the_indent() {
        let scale = 1.4375;
        assert!(super::compact_at(super::table_width(
            250. / scale,
            false,
            scale
        )));
        assert!(super::compact_at(super::table_width(
            302. / scale,
            true,
            scale
        )));
    }

    #[test]
    fn a_box_refilled_for_new_rate_units_and_left_saves_nothing() {
        let (bytes, bits) = (1_000_000., 125_000.);
        let saved = Some(5_000_001.);
        let written = |scale| written_limit(saved, scale).parse::<f64>().unwrap();
        // Saving the rounded figure would move the limit to 5,000,000.
        assert_eq!((written(bytes), written(bits)), (5., 40.));
        for scale in [bytes, bits] {
            assert!(!edits(&written_limit(saved, scale), saved, scale));
        }
        assert!(edits("41", saved, bits));
        assert!(edits("", saved, bits));
        assert!(!edits("", None, bits));
    }
}
