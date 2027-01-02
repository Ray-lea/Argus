//! Battery and NPU performance detail views.
use super::super::super::*;
use super::{Device, HALF_MIN, MAIN_MIN, duration, gb, gb_symbol, missing, or_missing};
use charts::{ChartHeight, Line, Look, MetricFormat, Scale};

/// Whole-percent utilization of an NPU, or `None` when no reading is available.
pub(in crate::frontend::pages::performance) fn npu_percent(
    npu: &argus_core::hardware::NpuStats,
) -> Option<u64> {
    npu.util
        .map(f64::from)
        .filter(|v| v.is_finite())
        .map(|v| v.clamp(0., 100.).round() as u64)
}

/// Valid NPU power in watts (preserving `0.0`), or `None` when absent.
pub(in crate::frontend::pages::performance) fn npu_power_watts(
    npu: &argus_core::hardware::NpuStats,
) -> Option<f64> {
    npu.power_watts.map(f64::from).filter(|v| v.is_finite())
}

/// Locale key naming the source of `NpuStats::power_watts`, if present.
pub(in crate::frontend::pages::performance) fn npu_power_source_key(
    npu: &argus_core::hardware::NpuStats,
) -> Option<String> {
    npu_power_watts(npu)?;
    npu.power_source
        .map(|source| format!("performance.npu.sources.{}", source.as_str()))
}

pub(super) fn battery_state(state: &str) -> String {
    label(&format!("performance.battery.state.{state}"))
}

fn chemistry(code: &str) -> String {
    let id = match code.to_uppercase().as_str() {
        "LION" | "LI-I" => "liIon",
        "LIP" | "LIPO" => "liPoly",
        "PBAC" => "leadAcid",
        "NICD" => "niCd",
        "NIMH" => "niMh",
        "RAM" => "alkaline",
        _ if code.is_empty() => return missing(),
        _ => return code.into(),
    };
    label(&format!("performance.battery.chemistries.{id}"))
}

fn watt_hours(milliwatt_hours: Option<u32>) -> String {
    milliwatt_hours
        .map(f64::from)
        .filter(|v| *v > 0.)
        .map(|v| crate::regional::number!("{:.1} Wh", v / 1000.))
        .unwrap_or_else(missing)
}

impl Desktop {
    pub(super) fn npu_view(
        &self,
        device: &Device,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let p = self.nav.palette;
        let Some(npu) = self
            .snapshot
            .as_deref()
            .and_then(|snap| snap.hardware.npus.get(device.index))
        else {
            return Vec::new();
        };
        let util = npu_percent(npu);
        let power = npu_power_watts(npu);
        let info = npu.info.as_deref();
        let memory = |key: &str, used: Option<u64>, total: Option<u64>| {
            if used.is_none() && total.is_none() {
                return self.stat(label(key), missing(), None, None);
            }
            let amount = |bytes: Option<u64>| bytes.map(|v| gb(v as f64)).unwrap_or_else(missing);
            self.stat(
                label(key),
                format!("{} / {}", amount(used), amount(total)),
                Some(gb_symbol()),
                None,
            )
        };
        let mut stats = vec![
            self.stat(
                label("performance.npu.utilization"),
                util.map(|v| v.to_string()).unwrap_or_else(missing),
                util.map(|_| "%".into()),
                None,
            ),
            memory(
                "performance.npu.sharedMemory",
                npu.shared_used,
                info.and_then(|i| i.shared_total),
            ),
            memory(
                "performance.npu.totalMemory",
                npu.memory_used,
                info.and_then(|i| i.memory_total),
            ),
        ];
        if let Some(watts) = power {
            stats.push(self.stat(
                label("performance.gpu.power"),
                units::watts(watts),
                Some("W".into()),
                None,
            ));
        }
        let mut specs: Vec<(String, AnyElement)> = Vec::new();
        if let Some(source_key) = npu_power_source_key(npu) {
            specs.push((
                label("performance.gpu.powerSource"),
                div().child(label(&source_key)).into_any_element(),
            ));
        }
        specs.extend(
            [
                (
                    "performance.gpu.driverVersion",
                    info.and_then(|i| i.driver_version.as_deref()),
                ),
                (
                    "performance.gpu.driverDate",
                    info.and_then(|i| i.driver_date.as_deref()),
                ),
                (
                    "performance.npu.physicalLocation",
                    info.and_then(|i| i.physical_location.as_deref()),
                ),
            ]
            .into_iter()
            .map(|(key, value)| {
                let text = or_missing(value.unwrap_or_default().trim());
                (label(key), div().child(text).into_any_element())
            }),
        );
        let mut out = vec![
            self.perf_head(device.title.clone(), Some(device.model.clone()), None),
            self.chart_view(
                "npu-utilization",
                &[Line::new(
                    format!("hardware.npus.{}.util", device.index),
                    p.npu,
                )],
                Some(Scale::Fixed(100.)),
                ChartHeight::Fill,
                Look::boxed(label("performance.npu.utilizationChart"))
                    .top("100%")
                    .format(MetricFormat::RoundPercent)
                    .min_height(px(if power.is_some() { HALF_MIN } else { MAIN_MIN })),
                cx,
            ),
        ];
        if power.is_some() {
            out.push(
                div()
                    .mt(px(18.))
                    .flex_1()
                    .flex()
                    .flex_col()
                    .child(
                        self.chart_view(
                            "npu-power",
                            &[Line::new(
                                format!("hardware.npus.{}.powerWatts", device.index),
                                p.npu,
                            )],
                            Some(Scale::Round {
                                floor: 5.,
                                unit: "W",
                            }),
                            ChartHeight::Fill,
                            Look::boxed(label("performance.gpu.power"))
                                .format(MetricFormat::Watts)
                                .min_height(px(HALF_MIN)),
                            cx,
                        ),
                    )
                    .into_any_element(),
            );
        }
        out.push(self.perf_stats(stats, specs, false, window));
        out
    }

    pub(super) fn battery_view(
        &self,
        device: &Device,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let p = self.nav.palette;
        let Some(battery) = self
            .snapshot
            .as_deref()
            .and_then(|snap| snap.hardware.batteries.get(device.index))
        else {
            return Vec::new();
        };
        let info = &battery.info;
        let prefix = format!("hardware.batteries.{}", device.index);
        let state = battery.state;
        let flow = label(if state == "charging" {
            "performance.battery.chargeRate"
        } else {
            "performance.battery.dischargeRate"
        });
        let health = info
            .full_capacity
            .map(f64::from)
            .zip(info.designed_capacity.map(f64::from))
            .filter(|(full, design)| *full > 0. && *design > 0.)
            .map(|(full, design)| full / design * 100.);
        let mut stats = vec![
            self.stat(
                label("performance.battery.level"),
                format!("{}", f64::from(battery.percent).round()),
                Some("%".into()),
                None,
            ),
            self.stat_element(
                label("common.status"),
                div()
                    .min_w_0()
                    .whitespace_normal()
                    .child(battery_state(state))
                    .into_any_element(),
                None,
            ),
        ];
        if let Some(rate) = battery.rate.map(f64::from) {
            stats.push(self.stat(
                flow.clone(),
                units::watts(rate.abs() / 1000.),
                Some("W".into()),
                None,
            ));
        }
        if let Some(voltage) = battery.voltage.map(f64::from).filter(|v| *v > 0.) {
            stats.push(self.stat(
                label("performance.battery.voltage"),
                crate::regional::number!("{:.2}", voltage / 1000.),
                Some("V".into()),
                None,
            ));
        }
        if let Some(remaining) = battery.remaining.map(f64::from).filter(|v| *v > 0.) {
            stats.push(self.stat(
                label("performance.battery.remaining"),
                duration(remaining),
                None,
                None,
            ));
        }
        if let Some(health) = health {
            stats.push(self.stat(
                label("performance.battery.health"),
                format!("{}", health.round()),
                Some("%".into()),
                None,
            ));
        }
        if let Some(cycles) = info.cycle_count.filter(|v| *v > 0) {
            stats.push(self.stat(
                label("performance.battery.cycles"),
                format!("{cycles}"),
                None,
                None,
            ));
        }
        if let Some(celsius) = battery.temperature.map(f64::from).filter(|v| *v != 0.) {
            stats.push(self.stat(
                label("common.resource.temperature"),
                format!("{}", celsius.round()),
                Some("°C".into()),
                None,
            ));
        }
        let plain = |value: String| div().child(value).into_any_element();
        let mut rows = vec![
            (
                label("performance.battery.capacity"),
                plain(watt_hours(battery.capacity)),
            ),
            (
                label("performance.battery.fullCapacity"),
                plain(watt_hours(info.full_capacity)),
            ),
            (
                label("performance.battery.designCapacity"),
                plain(watt_hours(info.designed_capacity)),
            ),
            (
                label("performance.battery.chemistry"),
                plain(chemistry(&info.chemistry)),
            ),
            (
                label("performance.battery.manufacturer"),
                plain(or_missing(&info.manufacturer)),
            ),
            (
                label("performance.battery.model"),
                plain(or_missing(&info.name)),
            ),
            (
                label("performance.battery.serial"),
                plain(or_missing(&info.serial)),
            ),
        ];
        if let Some(date) = info.manufactured.as_deref().filter(|d| !d.is_empty()) {
            rows.push((
                label("performance.battery.manufactured"),
                plain(date.into()),
            ));
        }
        let model = [info.manufacturer.as_str(), info.name.as_str()]
            .into_iter()
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        let mut out = vec![
            self.perf_head(label("performance.battery.title"), Some(model), None),
            self.chart_view(
                "battery-level",
                &[Line::new(format!("{prefix}.percent"), p.battery)],
                Some(Scale::Fixed(100.)),
                ChartHeight::Fill,
                Look::boxed(label("performance.battery.level"))
                    .top("100%")
                    .format(MetricFormat::RoundPercent)
                    .min_height(px(HALF_MIN)),
                cx,
            ),
        ];
        if battery.rate.is_some() {
            out.push(
                div()
                    .mt(px(18.))
                    .flex_1()
                    .flex()
                    .flex_col()
                    .child(
                        self.chart_view(
                            "battery-rate",
                            &[
                                Line::new(format!("{prefix}.rate"), p.battery)
                                    .magnitude(1. / 1000.),
                            ],
                            Some(Scale::Round {
                                floor: 5.,
                                unit: "W",
                            }),
                            ChartHeight::Fill,
                            Look::boxed(flow)
                                .format(MetricFormat::Watts)
                                .min_height(px(HALF_MIN)),
                            cx,
                        ),
                    )
                    .into_any_element(),
            );
        }
        out.push(self.perf_stats(stats, rows, false, window));
        if let Some(health) = health.filter(|h| *h < 80.) {
            out.push(self.perf_note(tr!(
                "performance.battery.wornNote",
                percent = health.round()
            )));
        }
        out
    }
}
