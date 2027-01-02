//! The CPU details page: processor information, sensor charts and driver readings as
//! cards that stay open, in display order.
use super::*;
use argus_view_logic::sensor_gap::skipped_probes;

/// Per-core table columns: timeline field, label, scale, digits and unit.
struct Column {
    field: &'static str,
    label: &'static str,
    scale: f64,
    digits: usize,
    unit: &'static str,
    /// Short name in the idle summary.
    short: &'static str,
}
const fn column(
    field: &'static str,
    label: &'static str,
    scale: f64,
    digits: usize,
    unit: &'static str,
    short: &'static str,
) -> Column {
    Column {
        field,
        label,
        scale,
        digits,
        unit,
        short,
    }
}
const CORE_COLUMNS: [Column; 9] = [
    column(
        "clockMhz",
        "performance.cpu.columnClock",
        0.001,
        2,
        "GHz",
        "",
    ),
    column(
        "effectiveMhz",
        "performance.cpu.columnEffective",
        0.001,
        2,
        "GHz",
        "",
    ),
    column(
        "celsius",
        "performance.cpu.columnTemperature",
        1.,
        0,
        "°C",
        "",
    ),
    column(
        "distanceToLimit",
        "performance.cpu.columnHeadroom",
        1.,
        0,
        "°C",
        "",
    ),
    column("watts", "performance.cpu.columnPower", 1., 2, "W", ""),
    column("vid", "performance.cpu.columnVid", 1., 3, "V", ""),
    column("voltage", "performance.cpu.columnVoltage", 1., 3, "V", ""),
    column(
        "multiplier",
        "performance.cpu.columnMultiplier",
        1.,
        2,
        "×",
        "",
    ),
    column(
        "c0Percent",
        "performance.cpu.columnActivity",
        1.,
        1,
        "%",
        "",
    ),
];
const IDLE_COLUMNS: [Column; 6] = [
    column(
        "smuC0Percent",
        "performance.cpu.columnSmuC0",
        1.,
        1,
        "%",
        "C0",
    ),
    column("c1Percent", "performance.cpu.columnC1", 1., 1, "%", "C1"),
    column("c6Percent", "performance.cpu.columnC6", 1., 1, "%", "CC6"),
    column(
        "osC1Percent",
        "performance.cpu.columnOsC1",
        1.,
        1,
        "%",
        "C1",
    ),
    column(
        "osC2Percent",
        "performance.cpu.columnOsC2",
        1.,
        1,
        "%",
        "C2",
    ),
    column(
        "osC3Percent",
        "performance.cpu.columnOsC3",
        1.,
        1,
        "%",
        "C3",
    ),
];
const GROUPS: [(&str, &str); 4] = [
    ("power", "performance.cpu.telemetryPower"),
    ("voltage", "performance.cpu.telemetryVoltage"),
    ("clock", "performance.cpu.telemetryClock"),
    ("temperature", "performance.cpu.telemetryTemperature"),
];
const OS_IDLE: [&str; 3] = ["c1", "c2", "c3"];
const CORE_TABLE: &str = "core-readings";
const LIMIT_TABLE: &str = "package-limits";
const IDLE_TABLE: &str = "idle-readings";

/// Which CPU power curves the current reading can draw.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct PowerChart {
    package: bool,
    cores: bool,
}
/// One power curve: its timeline key, legend label and whether it is secondary.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PowerLine {
    key: &'static str,
    label: &'static str,
    dashed: bool,
}
impl PowerChart {
    fn of(power: &argus_core::hardware::CpuPower) -> Self {
        Self {
            package: power.package.is_some(),
            cores: power.cores.is_some(),
        }
    }
    fn any(self) -> bool {
        self.package || self.cores
    }
    /// The series summarized in the card header: package when present, else cores.
    fn summary_series(self) -> Option<model::SeriesKey> {
        if self.package {
            Some(model::SeriesKey::PowerPackage)
        } else if self.cores {
            Some(model::SeriesKey::PowerCores)
        } else {
            None
        }
    }
    /// Only the curves with a current reading. Cores become secondary only beside a package.
    fn lines(self) -> Vec<PowerLine> {
        let mut lines = Vec::new();
        if self.package {
            lines.push(PowerLine {
                key: "hardware.power.package",
                label: "performance.cpu.powerSeries.package",
                dashed: false,
            });
        }
        if self.cores {
            lines.push(PowerLine {
                key: "hardware.power.cores",
                label: "performance.cpu.powerSeries.cores",
                dashed: self.package,
            });
        }
        lines
    }
}

fn reading(value: Option<f64>, digits: usize) -> String {
    value
        .filter(|v| v.is_finite())
        .map(|v| crate::regional::number!("{v:.digits$}"))
        .unwrap_or_else(missing)
}
fn core_reading(core: &argus_core::hardware::CpuCoreSensors, field: &str) -> Option<f64> {
    let val = match field {
        "clockMhz" => core.clock_mhz,
        "effectiveMhz" => core.effective_mhz,
        "celsius" => core.celsius,
        "distanceToLimit" => core.distance_to_limit,
        "watts" => core.watts,
        "vid" => core.vid,
        "voltage" => core.voltage,
        "multiplier" => core.multiplier,
        "c0Percent" => core.c0_percent,
        "smuC0Percent" => core.smu_c0_percent,
        "c1Percent" => core.c1_percent,
        "c6Percent" => core.c6_percent,
        "osC1Percent" => core.os_c1_percent,
        "osC2Percent" => core.os_c2_percent,
        "osC3Percent" => core.os_c3_percent,
        _ => None,
    };
    val.map(f64::from)
}
fn columns_of<'a>(
    list: &'a [Column],
    cores: &[argus_core::hardware::CpuCoreSensors],
    mask: &model::SensorFieldMask,
) -> Vec<&'a Column> {
    list.iter()
        .filter(|column| {
            cores
                .iter()
                .any(|core| core_reading(core, column.field).is_some())
                || mask.has_core_field(column.field)
        })
        .collect()
}
fn cell(core: &argus_core::hardware::CpuCoreSensors, column: &Column) -> String {
    reading(
        core_reading(core, column.field).map(|v| v * column.scale),
        column.digits,
    )
}
fn join(parts: Vec<Option<String>>) -> String {
    parts.into_iter().flatten().collect::<Vec<_>>().join(" · ")
}
/// "54 – 61 °C": two readings with a spaced dash between them, so that the
/// figures of each end stay apart; one value when they agree.
fn range(low: String, high: String, unit: &str) -> String {
    if low == high {
        format!("{low} {unit}")
    } else {
        format!("{low} – {high} {unit}")
    }
}
/// The lowest and highest readings (`range`).
fn extent(values: impl Iterator<Item = f64>, digits: usize, unit: &str) -> Option<String> {
    let list = values.filter(|v| v.is_finite()).collect::<Vec<_>>();
    if list.is_empty() {
        return None;
    }
    let low = reading(list.iter().copied().reduce(f64::min), digits);
    let high = reading(list.iter().copied().reduce(f64::max), digits);
    Some(range(low, high, unit))
}
/// Mean of a Windows idle class across logical processors, or none if any lacks it.
fn os_idle(idle: &[argus_core::hardware::CpuIdle], key: &str) -> Option<f64> {
    let get = |value: &argus_core::hardware::CpuIdle| match key {
        "c1" => value.c1,
        "c2" => value.c2,
        "c3" => value.c3,
        _ => None,
    };
    if idle.is_empty() || idle.iter().any(|value| get(value).is_none()) {
        return None;
    }
    Some(idle.iter().filter_map(get).map(f64::from).sum::<f64>() / idle.len() as f64)
}
fn limit_text(flags: &[argus_core::hardware::CpuLimitStatus], history: bool) -> String {
    if flags.is_empty() {
        return missing();
    }
    let reasons = flags
        .iter()
        .filter(|flag| if history { flag.occurred } else { flag.active })
        .map(|flag| label(&format!("performance.cpu.limits.{}", flag.reason.as_str())))
        .collect::<Vec<_>>();
    if reasons.is_empty() {
        label(if history {
            "performance.cpu.limitNever"
        } else {
            "performance.cpu.throttleInactive"
        })
    } else {
        reasons.join(&label("common.listSeparator"))
    }
}
fn metric_metadata() -> &'static Value {
    static METRICS: std::sync::OnceLock<Value> = std::sync::OnceLock::new();
    METRICS.get_or_init(|| {
        serde_json::from_str(include_str!("../../../../../resources/cpu-metrics.json"))
            .expect("CPU metric metadata")
    })
}

impl Desktop {
    pub(in crate::frontend) fn cpu_details(
        &self,
        hw: &argus_core::hardware::Hardware,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.nav.palette;
        let cpu = &hw.cpu;
        let sensors = self.charts.sensor_layout.current();
        let width = self.detail_width(window);
        // Subtract the detail card's padding and border on both sides.
        let card_width = (width - 34.).max(0.);
        let text_scale = f32::from(theme::font(13.)) / 13.;
        let mut cards = Vec::new();

        // Processor information.
        let plain = |value: String| div().child(value).into_any_element();
        let mut rows = Vec::new();
        if !cpu.vendor.is_empty() {
            rows.push((label("performance.cpu.vendor"), plain(cpu.vendor.clone())));
            rows.push((
                label("performance.cpu.identity"),
                plain(format!(
                    "0x{:X} / 0x{:X} / {}",
                    cpu.family, cpu.model, cpu.stepping
                )),
            ));
        }
        if let Some(microcode) = cpu.microcode {
            rows.push((
                label("performance.cpu.microcode"),
                plain(format!("0x{microcode:X}")),
            ));
        }
        rows.push((
            label("performance.cpu.thermalSource"),
            plain(if !has_die_temperature(hw) {
                label("performance.cpu.thermalNone")
            } else if sensors.and_then(|s| s.package_source)
                == Some(argus_core::hardware::CpuSensorSource::Acpi)
            {
                label("performance.cpu.acpiSource")
            } else {
                label("performance.cpu.driverSource")
            }),
        ));
        if let Some(sensors) = sensors {
            rows.push((
                label("performance.cpu.driverStatus"),
                plain(label(&format!(
                    "performance.cpu.sensorState.{}",
                    sensors.state.as_str()
                ))),
            ));
        }
        let mut info = self.info_list(rows);
        if !cpu.instructions.is_empty() {
            // Instruction sets as tags under their label, across both columns.
            info = div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(info)
                .child(
                    div()
                        .text_color(p.muted)
                        .child(label("performance.cpu.instructions")),
                )
                .child(div().flex().flex_wrap().gap(px(4.)).mt(px(-4.)).children(
                    cpu.instructions.iter().map(|&name| {
                        div()
                            .px(px(6.))
                            .py(px(1.))
                            .rounded(px(4.))
                            .bg(p.ink.opacity(0.06))
                            .text_color(p.muted)
                            .text_size(theme::font(11.))
                            .line_height(px(16.))
                            .child(name)
                    }),
                ))
                .into_any_element();
        }
        // Where no readings follow, what is missing is said here.
        if sensors.is_none_or(|s| s.state != argus_core::hardware::SensorState::Ready)
            && let Some(hint) = self.support_hint(hardware_support::SupportScope::Processor, cx)
        {
            info = div()
                .flex()
                .flex_col()
                .gap(px(10.))
                .child(info)
                .child(hint)
                .into_any_element();
        }
        cards.push(self.card(
            label("performance.cpu.sectionInfo"),
            None,
            None,
            false,
            info,
        ));

        // Temperature and power charts.
        let temperature = self
            .charts
            .timeline
            .samples
            .contains_key(&model::SeriesKey::CpuTemperature)
            .then_some(model::CPU_TEMPERATURE_SERIES);
        let power = PowerChart::of(&hw.power);
        if temperature.is_some() || power.any() {
            let span = charts::span_label(self.interval);
            let series = |key: model::SeriesKey| {
                self.charts
                    .timeline
                    .samples
                    .get(&key)
                    .map(|list| {
                        list.iter()
                            .rev()
                            .take(60)
                            .filter_map(|(_, v)| *v)
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or_default()
            };
            let summary = join(vec![
                temperature.and_then(|_| {
                    extent(
                        series(model::SeriesKey::CpuTemperature).into_iter(),
                        0,
                        "°C",
                    )
                }),
                power.summary_series().and_then(|key| {
                    let list = series(key);
                    if list.is_empty() {
                        return None;
                    }
                    let low = units::watts(list.iter().copied().fold(f64::INFINITY, f64::min));
                    let high = units::watts(list.iter().copied().fold(0., f64::max));
                    Some(range(low, high, "W"))
                }),
            ]);
            let title = label(match (temperature.is_some(), power.any()) {
                (false, _) => "performance.cpu.charts.power",
                (true, false) => "performance.cpu.charts.temperature",
                (true, true) => "performance.cpu.charts.both",
            });
            // `clamp(110px, 22cqh, 220px)` of the detail card (until it is
            // laid out, of the viewport).
            let card = self
                .perf_card_height(window)
                .unwrap_or_else(|| window.viewport_size().height);
            let chart_height = px((f32::from(card) * 0.22).clamp(110., 220.));
            // Each chart needs room for its label and scale on the same line.
            let beside =
                temperature.is_some() && power.any() && card_width >= 2. * 160. * text_scale + 16.;
            let mut pair = div()
                .grid()
                .grid_cols(if beside { 2 } else { 1 })
                .gap(px(16.));
            if let Some(key) = temperature {
                pair = pair.child(
                    self.chart_view(
                        "cpu-temperature",
                        &[Line::new(key, p.cpu)],
                        Some(Scale::Fixed(100.)),
                        chart_height,
                        Look::boxed(label("common.resource.temperature"))
                            .top("100 °C")
                            .format(MetricFormat::Celsius),
                        cx,
                    ),
                );
            }
            let lines = power
                .lines()
                .into_iter()
                .map(|line| {
                    let styled = Line::new(line.key, p.cpu).label(label(line.label));
                    if line.dashed { styled.dashed() } else { styled }
                })
                .collect::<Vec<_>>();
            if !lines.is_empty() {
                pair = pair.child(self.chart_view(
                    "cpu-power",
                    &lines,
                    Some(Scale::Round {
                        floor: 5.,
                        unit: "W",
                    }),
                    chart_height,
                    Look::boxed(label("performance.cpu.power")).format(MetricFormat::Watts),
                    cx,
                ));
            }
            cards.push(
                self.card(
                    title,
                    None,
                    (!summary.is_empty())
                        .then(|| tr!("performance.cpu.chartsRange", span = span, values = summary)),
                    false,
                    pair,
                ),
            );
        }

        if let Some(sensors) = sensors {
            if let Some(groups) = self.sensor_groups(sensors, card_width, cx) {
                cards.push(
                    self.card(
                        label("performance.cpu.telemetryTitle"),
                        None,
                        Some(self.sensor_summary(sensors, cpu_power(&hw.power)))
                            .filter(|s| !s.is_empty()),
                        false,
                        groups,
                    ),
                );
            }
            let cores = &sensors.cores;
            if !cores.is_empty()
                && !columns_of(&CORE_COLUMNS, cores, &self.charts.sensor_layout).is_empty()
            {
                let summary = join(vec![
                    Some(tr!("performance.cpu.coreCount", count = cores.len())),
                    extent(
                        cores
                            .iter()
                            .filter_map(|c| c.clock_mhz.map(f64::from))
                            .map(|v| v / 1000.),
                        2,
                        "GHz",
                    ),
                    extent(
                        cores.iter().filter_map(|c| c.celsius.map(f64::from)),
                        0,
                        "°C",
                    ),
                ]);
                cards.push(self.card(
                    label("performance.cpu.perCore"),
                    None,
                    Some(summary),
                    false,
                    self.core_table(cores, &cpu.core_sockets, cx),
                ));
            }
            let board = !sensors.board_fans.is_empty() || !sensors.board_metrics.is_empty();
            let limits = &sensors.limits;
            if board || !limits.is_empty() {
                let beside = board && !limits.is_empty() && width >= 2. * 340. + 12.;
                let mut pair = Vec::new();
                if board {
                    let fans = &sensors.board_fans;
                    let temperature = sensors
                        .board_metrics
                        .iter()
                        .find(|metric| metric.kind.as_str().ends_with("Celsius"));
                    let summary = join(vec![
                        (!fans.is_empty())
                            .then(|| tr!("performance.cpu.fanCount", count = fans.len())),
                        temperature.map(|metric| {
                            format!(
                                "{} {} °C",
                                label(&format!(
                                    "performance.cpu.boardMetrics.{}",
                                    metric.kind.as_str()
                                )),
                                reading(Some(f64::from(metric.value)), 1)
                            )
                        }),
                    ]);
                    let board_width = if beside {
                        (width - 12.) / 2. - 34.
                    } else {
                        card_width
                    };
                    pair.push(self.card(
                        label("performance.cpu.boardSensor"),
                        sensors.board_sensor.clone(),
                        Some(summary),
                        false,
                        self.board_sensors(sensors, board_width / text_scale),
                    ));
                }
                if !limits.is_empty() {
                    let active = limits.iter().any(|flag| flag.active == Some(true));
                    let reasons = limits
                        .iter()
                        .filter(|flag| flag.active == Some(true))
                        .map(|flag| {
                            label(&format!("performance.cpu.limits.{}", flag.reason.as_str()))
                        })
                        .collect::<Vec<_>>();
                    let summary = if limits.iter().all(|flag| flag.active.is_none()) {
                        missing()
                    } else if reasons.is_empty() {
                        label("performance.cpu.limitsNone")
                    } else {
                        tr!(
                            "performance.cpu.limitsActive",
                            reasons = reasons.join(&label("common.listSeparator"))
                        )
                    };
                    pair.push(self.card(
                        label("performance.cpu.packageLimits"),
                        None,
                        Some(summary),
                        active,
                        self.package_limits(limits, cx),
                    ));
                }
                // Two short cards side by side where they fit; a lone one takes the row.
                cards.push(
                    div()
                        .grid()
                        .grid_cols(if beside { 2 } else { 1 })
                        .gap(px(12.))
                        .children(pair)
                        .into_any_element(),
                );
            }
        }

        let skipped = hw.cpu_sensors.as_ref().map(skipped_probes);
        if let Some(texts) = skipped.filter(|texts| !texts.is_empty()) {
            cards.push(self.skipped_probe_note("board-probe", &texts, cx));
        }

        let idle = &hw.cpu_idle;
        if let Some(summary) = self.idle_summary(sensors, idle) {
            cards.push(self.card(
                label("performance.cpu.idleTitle"),
                None,
                Some(summary),
                false,
                self.idle_states(sensors, idle, card_width / text_scale, cx),
            ));
        }
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .children(cards)
            .into_any_element()
    }
    fn sensor_summary(
        &self,
        sensors: &model::PresentedCpuSensors,
        power: Option<(f64, &'static str)>,
    ) -> String {
        let temperature = sensors
            .control_celsius
            .or(sensors.package_celsius)
            .map(f64::from);
        join(vec![
            temperature.map(|t| {
                format!(
                    "{} {} °C",
                    label("common.resource.temperature"),
                    reading(Some(t), 0)
                )
            }),
            sensors
                .core_voltage
                .map(f64::from)
                .map(|v| {
                    format!(
                        "{} {} V",
                        label("performance.cpu.coreVoltage"),
                        reading(Some(v), 3)
                    )
                })
                .or_else(|| {
                    sensors.core_vid.map(f64::from).map(|v| {
                        format!(
                            "{} {} V",
                            label("performance.cpu.coreVid"),
                            reading(Some(v), 3)
                        )
                    })
                }),
            power.map(|(watts, source)| format!("{} {} W", label(source), reading(Some(watts), 1))),
        ])
    }
    /// A reading: small label, larger value with its unit.
    pub(super) fn sensor_reading(&self, name: String, value: String, unit: &str) -> Div {
        div()
            .min_w_0()
            .flex()
            .flex_col()
            // Long names wrap to two lines instead of being cut off. The name
            // takes up the spare row height, so values in a grid row share a
            // baseline (readings carry no note below the value).
            .child(
                div()
                    .flex_grow(1.)
                    .text_size(theme::font(11.))
                    .text_color(self.nav.palette.muted)
                    .line_clamp(2)
                    .text_ellipsis()
                    .child(name),
            )
            .child(left_to_right(
                div()
                    .mt(px(2.))
                    .flex()
                    .items_baseline()
                    .gap_1()
                    .text_size(theme::font(16.))
                    .child(value)
                    .child(
                        div()
                            .text_size(theme::font(12.))
                            .text_color(self.nav.palette.muted)
                            .child(unit.to_owned()),
                    ),
            ))
    }
    /// Readings in columns at least 125 px wide.
    pub(super) fn reading_grid(&self, readings: Vec<AnyElement>, width: f32) -> AnyElement {
        let columns = ((width + 18.) / (125. + 18.)).floor().max(1.) as u16;
        Self::reading_columns(readings, columns)
    }
    fn reading_columns(readings: Vec<AnyElement>, columns: u16) -> AnyElement {
        div()
            .grid()
            .grid_cols(columns)
            .gap_x(px(18.))
            .gap_y(px(12.))
            .children(readings)
            .into_any_element()
    }
    fn sensor_groups(
        &self,
        sensors: &model::PresentedCpuSensors,
        width: f32,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let p = self.nav.palette;
        let metadata = metric_metadata();
        let metrics = &sensors.metrics;
        let core_voltage = (sensors.core_voltage.is_some()
            || self.charts.sensor_layout.has_field("coreVoltage"))
            && !metrics
                .iter()
                .any(|m| m.kind == argus_core::hardware::CpuMetricKind::CoreVoltage);
        let mut groups = Vec::new();
        for (group, title) in GROUPS {
            let mut readings = Vec::new();
            if group == "voltage" {
                if core_voltage {
                    readings.push(
                        self.sensor_reading(
                            label("performance.cpu.coreVoltage"),
                            reading(sensors.core_voltage.map(f64::from), 3),
                            "V",
                        )
                        .into_any_element(),
                    );
                }
                if sensors.core_vid.is_some() || self.charts.sensor_layout.has_field("coreVid") {
                    readings.push(
                        self.sensor_reading(
                            label("performance.cpu.coreVid"),
                            reading(sensors.core_vid.map(f64::from), 3),
                            "V",
                        )
                        .into_any_element(),
                    );
                }
            }
            if group == "temperature" {
                for (index, celsius) in sensors.socket_celsius.iter().enumerate() {
                    readings.push(
                        self.sensor_reading(
                            format!("{} {index}", label("common.resource.cpu")),
                            reading(celsius.map(f64::from), 0),
                            "°C",
                        )
                        .into_any_element(),
                    );
                }
                if sensors.control_celsius.is_some()
                    || self.charts.sensor_layout.has_field("controlCelsius")
                {
                    readings.push(
                        self.sensor_reading(
                            label("performance.cpu.controlTemperature"),
                            reading(sensors.control_celsius.map(f64::from), 0),
                            "°C",
                        )
                        .into_any_element(),
                    );
                }
                for ccd in &sensors.ccd_temperatures {
                    readings.push(
                        self.sensor_reading(
                            tr!(
                                "performance.cpu.ccdTemperature",
                                index = u32::from(ccd.index) + 1
                            ),
                            reading(Some(f64::from(ccd.celsius)), 0),
                            "°C",
                        )
                        .into_any_element(),
                    );
                }
            }
            // Keep the metric order of the shared metadata. Core power is already
            // shown above; graphics power belongs to the GPU view.
            if let Some(kinds) = metadata.as_object() {
                for (kind, spec) in kinds {
                    if text(spec, "group") != group
                        || matches!(kind.as_str(), "coresWatts" | "graphicsWatts")
                    {
                        continue;
                    }
                    let Some(metric) = metrics.iter().find(|m| m.kind.as_str() == kind) else {
                        continue;
                    };
                    let source = match metric.source {
                        argus_core::hardware::CpuSensorSource::Smu => "SMU",
                        argus_core::hardware::CpuSensorSource::Smn => "SMN",
                        argus_core::hardware::CpuSensorSource::Svi2 => "SVI2",
                        argus_core::hardware::CpuSensorSource::Svi3 => "SVI3",
                        argus_core::hardware::CpuSensorSource::Msr => "MSR",
                        argus_core::hardware::CpuSensorSource::Acpi => "ACPI",
                    };
                    let tip = tr!("performance.cpu.source", source = source);
                    readings.push(
                        self.sensor_reading(
                            label(&format!("performance.cpu.metrics.{kind}")),
                            reading(
                                metric.value.map(f64::from),
                                spec["digits"].as_u64().unwrap_or(1) as usize,
                            ),
                            text(spec, "unit"),
                        )
                        .id(SharedString::from(format!("cpu-metric-{kind}")))
                        .tooltip(move |window, cx| widgets::tooltip(tip.clone(), window, cx))
                        .into_any_element(),
                    );
                }
            }
            if !readings.is_empty() {
                groups.push((title, readings));
            }
        }
        let hint = (sensors.state == argus_core::hardware::SensorState::Ready)
            .then(|| self.support_hint(hardware_support::SupportScope::Processor, cx))
            .flatten();
        // A table that is not decoded is one of the gaps.
        let status = sensors.smu_state.and_then(|state| {
            use argus_core::hardware::SmuState;
            match state {
                SmuState::Ready | SmuState::UnsupportedTable => None,
                SmuState::Pending => Some(label("performance.cpu.smuPending")),
                _ => Some(label("performance.cpu.smuUnavailable")),
            }
        });
        if groups.is_empty() && status.is_none() && hint.is_none() {
            return None;
        }
        // Size each group by the readings it shows, including known gaps.
        const GROUP_GAP: f32 = 24.;
        let column_width = f32::from(theme::font(STAT_MIN));
        let fit = ((width + GROUP_GAP) / (column_width + GROUP_GAP)).floor() as usize;
        let counts = groups
            .iter()
            .map(|(_, items)| items.len())
            .collect::<Vec<_>>();
        let mut groups = groups.into_iter();
        let mut body = div().flex().flex_col().gap(px(20.));
        for spans in model::sensor_group_rows(&counts, fit) {
            let mut row = div()
                .grid()
                .grid_cols(spans.iter().sum::<usize>() as u16)
                .gap_x(px(GROUP_GAP));
            for span in spans {
                let (title, readings) = groups.next().unwrap();
                row = row.child(
                    div()
                        .col_span(span as u16)
                        .min_w_0()
                        .child(
                            div()
                                .mb(px(12.))
                                .text_size(theme::font(13.))
                                .font_weight(theme::LABEL_WEIGHT)
                                .child(label(title)),
                        )
                        .child(Self::reading_columns(readings, span as u16)),
                );
            }
            body = body.child(row);
        }
        Some(
            div()
                .flex()
                .flex_col()
                .when_some(status, |d, status| {
                    d.child(
                        div()
                            .mb(px(12.))
                            .text_size(theme::font(12.))
                            .text_color(p.muted)
                            .child(status),
                    )
                })
                .children(hint.map(|hint| div().mb(px(12.)).child(hint)))
                .child(body)
                .into_any_element(),
        )
    }
    /// Independent table offsets and the surrounding page's position for UI tests.
    pub(super) fn sensor_scroll_state(&self) -> Value {
        let across = |id| f32::from(scrollbar::keyed_handle(id).offset().x).abs();
        json!({
            "core": across(CORE_TABLE),
            "limits": across(LIMIT_TABLE),
            "idle": across(IDLE_TABLE),
            "top": f32::from(self.perf.device_scroll.offset().y).abs(),
        })
    }
    /// A compact table: 12 px, right-aligned figures under a header in the secondary ink.
    fn sensor_table(
        &self,
        id: &str,
        header: Vec<AnyElement>,
        rows: Vec<Vec<AnyElement>>,
        cx: &Context<Self>,
    ) -> AnyElement {
        let p = self.nav.palette;
        let columns = header.len() as u16;
        let cell = |content: AnyElement, first: bool, head: bool| {
            div()
                .px(px(10.))
                .py(px(7.))
                .border_b_1()
                .border_color(p.stroke)
                .whitespace_nowrap()
                .flex()
                .when(!first, |d| d.justify_end())
                .when(head, |d| d.text_color(p.muted))
                .child(content)
                .into_any_element()
        };
        let mut cells = Vec::new();
        for (index, content) in header.into_iter().enumerate() {
            cells.push(cell(content, index == 0, true));
        }
        for row in rows {
            for (index, content) in row.into_iter().enumerate() {
                cells.push(cell(content, index == 0, false));
            }
        }
        let scroll = scrollbar::keyed_handle(id);
        div()
            .relative()
            .child(scrollbar::wheel_glide(None, &scroll, cx.entity_id()))
            .child(
                // GPUI measures direct children for the scroll range. The grid
                // itself fits the card even when its last cells extend past it.
                div()
                    .id(SharedString::from(id.to_owned()))
                    .track_scroll(&scroll)
                    .overflow_x_scroll()
                    .restrict_scroll_to_axis()
                    .pb(px(scrollbar::SIZE))
                    .grid()
                    .grid_cols_min_content(columns)
                    .text_size(theme::font(12.))
                    .children(cells),
            )
            .child(scrollbar::scrollbar(format!("{id}-scrollbar"), &scroll, p.dark).horizontal())
            .into_any_element()
    }
    fn head_cell(&self, name: String, unit: Option<&str>) -> AnyElement {
        div()
            .flex()
            .items_baseline()
            .gap_1()
            .child(name)
            .when_some(unit, |d, unit| {
                d.child(div().text_size(theme::font(10.)).child(unit.to_owned()))
            })
            .into_any_element()
    }
    fn core_table(
        &self,
        cores: &[argus_core::hardware::CpuCoreSensors],
        sockets: &[u16],
        cx: &Context<Self>,
    ) -> AnyElement {
        let p = self.nav.palette;
        let columns = columns_of(&CORE_COLUMNS, cores, &self.charts.sensor_layout);
        let hybrid = cores.iter().any(|core| core.efficient);
        let limit_flags = cores.iter().any(|core| {
            !core.limits.is_empty() || self.charts.sensor_layout.has_core_field("limits")
        });
        let throttling = cores.iter().any(|core| {
            core.thermal_throttling.is_some()
                || self
                    .charts
                    .sensor_layout
                    .has_core_field("thermalThrottling")
        });
        let mut header = vec![self.head_cell(label("performance.cpu.columnCore"), None)];
        if !sockets.is_empty() {
            header.push(self.head_cell(label("performance.cpu.sockets"), None));
        }
        if hybrid {
            header.push(self.head_cell(label("performance.cpu.columnCoreType"), None));
        }
        for column in &columns {
            header.push(self.head_cell(label(column.label), Some(column.unit)));
        }
        if limit_flags {
            header.push(self.head_cell(label("performance.cpu.limitReasons"), None));
        } else if throttling {
            header.push(self.head_cell(label("performance.cpu.thermalThrottle"), None));
        }
        let plain = |value: String| div().child(value).into_any_element();
        let threads = self
            .snapshot
            .as_deref()
            .map(|snap| snap.hardware.cpu.threads.as_slice())
            .unwrap_or(&[]);
        let rows = cores
            .iter()
            .map(|core| {
                let mut row = vec![plain(tr!(
                    "performance.cpu.coreName",
                    index = core.core + 1
                ))];
                if !sockets.is_empty() {
                    row.push(plain(
                        sockets
                            .get(core.core as usize)
                            .map_or_else(missing, u16::to_string),
                    ));
                }
                if hybrid {
                    // The sensors name efficiency cores only; the topology
                    // tells which of them are low-power ones.
                    let low_power = threads.iter().any(|thread| {
                        thread.low_power
                            && thread.group == core.group
                            && thread.processor == core.processor
                    });
                    row.push(plain(label(if !core.efficient {
                        "performance.cpu.pCore"
                    } else if low_power {
                        "performance.cpu.lpCore"
                    } else {
                        "performance.cpu.eCore"
                    })));
                }
                for column in &columns {
                    row.push(plain(cell(core, column)));
                }
                if limit_flags {
                    let flags = &core.limits;
                    let active = flags.iter().any(|flag| flag.active);
                    let tip = format!(
                        "{}\n{}: {}",
                        limit_text(flags, false),
                        label("performance.cpu.limitHistory"),
                        limit_text(flags, true)
                    );
                    row.push(
                        div()
                            .id(SharedString::from(format!("core-limit-{}", core.core)))
                            .when(active, |d| d.text_color(p.danger))
                            .child(limit_text(flags, false))
                            .tooltip(move |window, cx| widgets::tooltip(tip.clone(), window, cx))
                            .into_any_element(),
                    );
                } else if throttling {
                    let state = core.thermal_throttling;
                    row.push(
                        div()
                            .when(state == Some(true), |d| d.text_color(p.danger))
                            .child(match state {
                                None => missing(),
                                Some(true) => label("performance.cpu.throttleActive"),
                                Some(false) => label("performance.cpu.throttleInactive"),
                            })
                            .into_any_element(),
                    );
                }
                row
            })
            .collect();
        self.sensor_table(CORE_TABLE, header, rows, cx)
    }
    fn package_limits(&self, limits: &[model::PresentedLimit], cx: &Context<Self>) -> AnyElement {
        let p = self.nav.palette;
        let hint = label("performance.cpu.limitHistoryHint");
        let history_head = {
            let hint = hint.clone();
            div()
                .id("limit-history-head")
                .child(label("performance.cpu.limitHistory"))
                .tooltip(move |window, cx| widgets::tooltip(hint.clone(), window, cx))
                .into_any_element()
        };
        let header = vec![
            self.head_cell(label("performance.cpu.limitReasons"), None),
            self.head_cell(label("performance.cpu.limitCurrent"), None),
            history_head,
        ];
        let rows = limits
            .iter()
            .map(|flag| {
                let reason = flag.reason.as_str();
                let hint = hint.clone();
                vec![
                    div()
                        .child(label(&format!("performance.cpu.limits.{reason}")))
                        .into_any_element(),
                    div()
                        .when(flag.active == Some(true), |d| d.text_color(p.danger))
                        .child(match flag.active {
                            Some(true) => label("performance.cpu.throttleActive"),
                            Some(false) => label("performance.cpu.throttleInactive"),
                            None => missing(),
                        })
                        .into_any_element(),
                    div()
                        .id(SharedString::from(format!("limit-history-{reason}")))
                        .child(match flag.occurred {
                            Some(true) => label("performance.cpu.limitLogged"),
                            Some(false) => label("performance.cpu.limitNever"),
                            None => missing(),
                        })
                        .tooltip(move |window, cx| widgets::tooltip(hint.clone(), window, cx))
                        .into_any_element(),
                ]
            })
            .collect();
        self.sensor_table(LIMIT_TABLE, header, rows, cx)
    }
    fn board_sensors(&self, sensors: &model::PresentedCpuSensors, width: f32) -> AnyElement {
        let mut readings = Vec::new();
        for metric in &sensors.board_metrics {
            let kind = metric.kind.as_str();
            let temperature = kind.ends_with("Celsius");
            readings.push(
                self.sensor_reading(
                    label(&format!("performance.cpu.boardMetrics.{kind}")),
                    reading(
                        Some(f64::from(metric.value)),
                        if temperature { 1 } else { 3 },
                    ),
                    if temperature { "°C" } else { "V" },
                )
                .into_any_element(),
            );
        }
        for fan in &sensors.board_fans {
            readings.push(
                self.sensor_reading(
                    argus_view_logic::monitor_projection::board_fan_title(fan),
                    reading(Some(f64::from(fan.rpm)), 0),
                    "RPM",
                )
                .into_any_element(),
            );
        }
        self.reading_grid(readings, width.min(320.))
    }
    /// SMU residency averaged over the cores when the driver maps it, else the Windows classes.
    fn idle_summary(
        &self,
        sensors: Option<&model::PresentedCpuSensors>,
        idle: &[argus_core::hardware::CpuIdle],
    ) -> Option<String> {
        let cores = sensors.map(|s| s.cores.as_slice()).unwrap_or(&[]);
        let smu = columns_of(&IDLE_COLUMNS[..3], cores, &self.charts.sensor_layout);
        if !smu.is_empty() {
            let parts = smu
                .iter()
                .map(|column| {
                    let list = cores
                        .iter()
                        .filter_map(|core| core_reading(core, column.field))
                        .collect::<Vec<_>>();
                    Some(format!(
                        "{} {}%",
                        column.short,
                        reading(Some(list.iter().sum::<f64>() / list.len().max(1) as f64), 1)
                    ))
                })
                .collect();
            return Some(tr!(
                "performance.cpu.idleSummary",
                source = "SMU",
                values = join(parts)
            ));
        }
        let parts = OS_IDLE
            .iter()
            .map(|key| {
                os_idle(idle, key)
                    .map(|value| format!("{} {}%", key.to_uppercase(), reading(Some(value), 1)))
            })
            .collect::<Vec<_>>();
        parts.iter().any(Option::is_some).then(|| {
            tr!(
                "performance.cpu.idleSummary",
                source = "Windows",
                values = join(parts)
            )
        })
    }
    /// Windows idle classes averaged over the logical processors, then SMU residency per core.
    fn idle_states(
        &self,
        sensors: Option<&model::PresentedCpuSensors>,
        idle: &[argus_core::hardware::CpuIdle],
        width: f32,
        cx: &Context<Self>,
    ) -> AnyElement {
        let mut body = div().flex().flex_col().gap(px(20.));
        let windows = OS_IDLE
            .iter()
            .filter_map(|key| {
                os_idle(idle, key).map(|value| {
                    self.sensor_reading(key.to_uppercase(), reading(Some(value), 1), "%")
                        .into_any_element()
                })
            })
            .collect::<Vec<_>>();
        if !windows.is_empty() {
            let source = label("performance.cpu.idleSource");
            body = body.child(
                div()
                    .id("cpu-idle-windows")
                    .min_w_0()
                    .child(
                        div()
                            .mb(px(12.))
                            .text_size(theme::font(13.))
                            .font_weight(theme::LABEL_WEIGHT)
                            .child(label("performance.cpu.idleStates")),
                    )
                    .child(self.reading_grid(windows, width.min(420.)))
                    .tooltip(move |window, cx| widgets::tooltip(source.clone(), window, cx)),
            );
        }
        let cores = sensors.map(|s| s.cores.as_slice()).unwrap_or(&[]);
        let columns = columns_of(&IDLE_COLUMNS, cores, &self.charts.sensor_layout);
        if !columns.is_empty() {
            let mut header = vec![self.head_cell(label("performance.cpu.columnCore"), None)];
            for column in &columns {
                header.push(self.head_cell(label(column.label), Some("%")));
            }
            let rows = cores
                .iter()
                .map(|core| {
                    let mut row = vec![
                        div()
                            .child(tr!("performance.cpu.coreName", index = core.core + 1))
                            .into_any_element(),
                    ];
                    for column in &columns {
                        row.push(div().child(cell(core, column)).into_any_element());
                    }
                    row
                })
                .collect();
            body = body.child(
                div()
                    .min_w_0()
                    .child(
                        div()
                            .mb(px(12.))
                            .text_size(theme::font(13.))
                            .font_weight(theme::LABEL_WEIGHT)
                            .child(label("performance.cpu.idlePerCore")),
                    )
                    .child(self.sensor_table(IDLE_TABLE, header, rows, cx)),
            );
        }
        body.into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{PowerChart, PowerLine};
    use argus_core::hardware::CpuPower;
    use argus_view_logic::model::SeriesKey;

    fn package_line() -> PowerLine {
        PowerLine {
            key: "hardware.power.package",
            label: "performance.cpu.powerSeries.package",
            dashed: false,
        }
    }
    fn cores_line(dashed: bool) -> PowerLine {
        PowerLine {
            key: "hardware.power.cores",
            label: "performance.cpu.powerSeries.cores",
            dashed,
        }
    }

    #[test]
    fn arm64_core_only_power_keeps_the_power_chart_and_summarizes_cores() {
        let core_only = PowerChart::of(&CpuPower {
            package: None,
            cores: Some(13.93),
            ..Default::default()
        });
        assert!(core_only.any());
        assert_eq!(core_only.summary_series(), Some(SeriesKey::PowerCores));
        assert_eq!(core_only.lines(), vec![cores_line(false)]);

        // A valid zero is still a core power curve; it must not hide the chart.
        let zero = PowerChart::of(&CpuPower {
            package: None,
            cores: Some(0.0),
            ..Default::default()
        });
        assert!(zero.any());
        assert_eq!(zero.summary_series(), Some(SeriesKey::PowerCores));
        assert_eq!(zero.lines(), vec![cores_line(false)]);
    }

    #[test]
    fn package_and_cores_keep_the_package_summary_and_dashed_cores() {
        let both = PowerChart::of(&CpuPower {
            package: Some(88.4),
            cores: Some(73.1),
            ..Default::default()
        });
        assert!(both.any());
        assert_eq!(both.summary_series(), Some(SeriesKey::PowerPackage));
        assert_eq!(both.lines(), vec![package_line(), cores_line(true)]);
    }

    #[test]
    fn package_only_shows_no_cores_curve_and_other_power_is_not_cpu_power() {
        let package_only = PowerChart::of(&CpuPower {
            package: Some(42.0),
            ..Default::default()
        });
        assert!(package_only.any());
        assert_eq!(package_only.summary_series(), Some(SeriesKey::PowerPackage));
        assert_eq!(package_only.lines(), vec![package_line()]);

        let none = PowerChart::of(&CpuPower {
            graphics: Some(3.0),
            ..Default::default()
        });
        assert!(!none.any());
        assert_eq!(none.summary_series(), None);
        assert!(none.lines().is_empty());
    }
}
