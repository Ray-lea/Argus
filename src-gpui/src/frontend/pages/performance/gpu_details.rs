//! Adapter details share the CPU page's sensor cards and live chart.
use super::*;
use argus_core::hardware::{GpuDetails, GpuPolicy, GpuStats};

// Spread a partial row over the available width. Six metrics, for example,
// use two rows of three when only five would fit across.
fn columns(count: usize, width: f32) -> u16 {
    let fit = ((width + 18.) / 143.).floor().max(1.) as usize;
    count.div_ceil(count.div_ceil(fit).max(1)).max(1) as u16
}

fn grid(items: Vec<AnyElement>, width: f32) -> AnyElement {
    div()
        .grid()
        .grid_cols(columns(items.len(), width))
        .gap_x(px(18.))
        .gap_y(px(12.))
        .children(items)
        .into_any_element()
}

fn policy_names(policy: GpuPolicy) -> Vec<&'static str> {
    let (bits, mapping): (u64, &[(u64, &str)]) = match policy {
        GpuPolicy::Adl(v) => (v.into(), &[(1, "power"), (2, "thermal"), (4, "current")]),
        GpuPolicy::Igcl(v) => (
            v.into(),
            &[
                (1, "power"),
                (2, "thermal"),
                (4, "current"),
                (8, "voltageLimit"),
                (16, "idle"),
            ],
        ),
        GpuPolicy::Nvml(v) => (
            v,
            &[
                (1, "idle"),
                (2, "clockPolicy"),
                (4, "power"),
                (8, "slowdown"),
                (16, "sync"),
                (32 | 64, "thermal"),
                (128, "brake"),
                (256, "display"),
                (512, "boardLimit"),
                (1024, "reliability"),
            ],
        ),
    };
    let mut unknown = bits;
    let mut names = Vec::new();
    for &(mask, key) in mapping {
        if bits & mask != 0 {
            names.push(key)
        }
        unknown &= !mask;
    }
    if unknown != 0 {
        names.push("otherPolicy")
    }
    names
}

fn policy_text(policy: GpuPolicy) -> String {
    let names = policy_names(policy);
    if names.is_empty() {
        return label("performance.gpu.noLimit");
    }
    names
        .into_iter()
        .map(|name| match name {
            "current" | "thermal" | "power" => label(&format!("performance.cpu.limits.{name}")),
            _ => label(&format!("performance.gpu.{name}")),
        })
        .collect::<Vec<_>>()
        .join(&label("common.listSeparator"))
}

fn gpu_has_power_card(gpu: &GpuStats, d: &GpuDetails) -> bool {
    gpu.board_power.is_some() || d.instant_watts.is_some() || d.average_watts.is_some()
}

impl Desktop {
    pub(super) fn gpu_details(
        &self,
        gpu: &GpuStats,
        prefix: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.nav.palette;
        let mut cards = Vec::new();
        let blank = GpuDetails::default();
        let d = gpu.details.as_deref().unwrap_or(&blank);
        let width = (self.detail_width(window) - 34.) * 13. / f32::from(theme::font(13.));
        let source = match d.policy {
            Some(GpuPolicy::Adl(_)) => Some("AMD ADL"),
            Some(GpuPolicy::Igcl(_)) => Some("Intel IGCL"),
            Some(GpuPolicy::Nvml(_)) => Some("NVIDIA NVML"),
            None => None,
        };
        let reading = |key: &str, v: f32, digits, unit: &str| {
            self.sensor_reading(
                label(&format!("performance.gpu.{key}")),
                crate::regional::decimal(f64::from(v), digits),
                unit,
            )
            .into_any_element()
        };
        let mut stats = Vec::new();
        if gpu.low_power {
            return self.perf_note(label("performance.gpu.lowPowerHint"));
        }
        for (key, value, digits, unit) in [
            (
                "coreClock",
                gpu.clock_mhz.filter(|_| d.effective_mhz.is_some()),
                1,
                "MHz",
            ),
            ("effective", d.effective_mhz, 1, "MHz"),
            ("vramVoltage", d.memory_mv.map(|mv| mv / 1000.), 3, "V"),
            ("activity", d.memory_activity, 1, "%"),
            ("readBandwidth", d.read_gbps, 2, "GB/s"),
            ("writeBandwidth", d.write_gbps, 2, "GB/s"),
        ] {
            if let Some(v) = value {
                stats.push(reading(key, v, digits, unit))
            }
        }
        let mut policy_row = d.policy.map(|policy| {
            let key = if matches!(policy, GpuPolicy::Adl(_)) {
                "lastPolicy"
            } else {
                "policy"
            };
            let policy_row = div()
                .flex()
                .flex_wrap()
                .items_baseline()
                .gap_2()
                .child(
                    div()
                        .text_color(p.muted)
                        .child(label(&format!("performance.gpu.{key}"))),
                )
                .child(div().min_w_0().child(policy_text(policy)));
            self.hinted(
                "gpu-policy-source",
                source.map(str::to_owned),
                policy_row.into_any_element(),
            )
        });
        if !stats.is_empty() {
            let body = div()
                .flex()
                .flex_col()
                .gap(px(12.))
                .child(grid(stats, width))
                .children(policy_row.take());
            cards.push(self.card(
                label("performance.gpu.sensors"),
                None,
                source.map(str::to_owned),
                false,
                body,
            ));
        }
        let mut thermal = Vec::new();
        for (key, temp) in [
            // The overview has the temperature; here it stands beside the
            // readings it is compared with.
            (
                "temperature",
                gpu.temperature
                    .filter(|_| d.hotspot_c.is_some() || d.thermal_margin_c.is_some()),
            ),
            ("hotspot", d.hotspot_c),
            ("vramTemp", d.memory_c),
            ("coreVr", d.core_vr_c),
            ("memoryVr", d.memory_vr_c),
            ("socVr", d.soc_vr_c),
            ("thermalMargin", d.thermal_margin_c),
        ] {
            if let Some(v) = temp {
                thermal.push(reading(key, v, 1, "°C"))
            }
        }
        if let Some(rpm) = gpu.fan_rpm.filter(|_| d.fan_percent.is_some()) {
            thermal.push(reading("fan", rpm as f32, 0, "RPM"))
        }
        if let Some(pct) = d.fan_percent {
            thermal.push(reading("fanRatio", pct, 0, "%"))
        }
        if !thermal.is_empty() {
            let title = if d.fan_percent.is_some() {
                "performance.gpu.thermal"
            } else {
                "common.resource.temperature"
            };
            let body = div()
                .flex()
                .flex_col()
                .gap(px(12.))
                .child(grid(thermal, width))
                .children(policy_row.take());
            cards.push(self.card(label(title), None, None, false, body));
        }

        if gpu_has_power_card(gpu, d) {
            let mut lines = Vec::new();
            let mut legend = Vec::new();
            // Older NVML drivers report instantaneous power via the generic
            // call too. Only compare two series with explicit, distinct scopes.
            if let Some(v) = d
                .average_watts
                .or(gpu.board_power.filter(|_| d.instant_watts.is_none()))
            {
                let (field, caption) = if d.average_watts.is_some() {
                    ("averagePower", "average")
                } else {
                    ("boardPower", "power")
                };
                lines.push(
                    Line::new(format!("{prefix}.{field}"), p.gpu)
                        .label(label(&format!("performance.gpu.{caption}"))),
                );
                if d.instant_watts.is_some() || d.average_watts.is_some() {
                    legend.push((
                        format!(
                            "{}  {} W",
                            label(&format!("performance.gpu.{caption}")),
                            crate::regional::decimal(v.into(), 2)
                        ),
                        false,
                    ));
                }
            }
            if let Some(v) = d.instant_watts {
                let line = Line::new(format!("{prefix}.instantPower"), p.gpu)
                    .label(label("performance.gpu.instant"));
                lines.push(if lines.is_empty() {
                    line
                } else {
                    line.dashed()
                });
                legend.push((
                    format!(
                        "{}  {} W",
                        label("performance.gpu.instant"),
                        crate::regional::decimal(v.into(), 2)
                    ),
                    lines.len() > 1,
                ));
            }
            let height = self
                .perf_card_height(window)
                .unwrap_or_else(|| window.viewport_size().height);
            let plot = self.chart_view(
                "gpu-detail-power",
                &lines,
                Some(Scale::Round {
                    floor: 5.,
                    unit: "W",
                }),
                px((f32::from(height) * 0.22).clamp(110., 220.)),
                Look::boxed(String::new())
                    .format(MetricFormat::Watts)
                    .legend(legend),
                cx,
            );
            let power_source = gpu
                .power_source
                .map(|s| label(&format!("performance.gpu.sources.{}", s.as_str())));
            cards.push(
                self.card(
                    label("performance.cpu.charts.power"),
                    None,
                    power_source,
                    false,
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(10.))
                        .child(plot)
                        .children(policy_row.take()),
                ),
            );
        }
        if let Some(row) = policy_row {
            cards.push(self.card_frame(false).child(row).into_any_element());
        }
        if let Some(slowdown) = d.slowdown {
            let times = [
                ("powerCapTime", slowdown.power_cap),
                ("driverThermalTime", slowdown.software_thermal),
                ("hardwareThermalTime", slowdown.hardware_thermal),
                ("brake", slowdown.power_brake),
            ]
            .into_iter()
            .filter_map(|(key, seconds)| Some(reading(key, seconds?, 1, "s")))
            .collect::<Vec<_>>();
            if !times.is_empty() {
                cards.push(self.card(
                    label("performance.gpu.slowdownTime"),
                    None,
                    Some(label("performance.gpu.sinceStart")),
                    false,
                    grid(times, width),
                ));
            }
        }
        let mut link = Vec::new();
        let connection = match (d.generation, d.lanes) {
            (Some(g), Some(n)) => Some(format!("Gen{g} ×{n}")),
            (Some(g), _) => Some(format!("Gen{g}")),
            (_, Some(n)) => Some(format!("×{n}")),
            _ => None,
        };
        if let Some(value) = connection {
            link.push(
                self.sensor_reading(label("performance.gpu.link"), value, "")
                    .into_any_element(),
            );
        }
        for (key, value) in [("send", d.tx_kbps), ("receive", d.rx_kbps)] {
            if let Some(kb) = value {
                link.push(
                    self.sensor_reading(
                        label(&format!("performance.network.{key}")),
                        theme::count(kb.into()),
                        "KB/s",
                    )
                    .into_any_element(),
                );
            }
        }
        if let Some(v) = d.replays {
            link.push(
                self.sensor_reading(label("performance.gpu.replays"), theme::count(v.into()), "")
                    .into_any_element(),
            );
        }
        if !link.is_empty() {
            let timing = (d.tx_kbps.is_some() || d.rx_kbps.is_some())
                .then(|| label("performance.gpu.pcieWindow"));
            cards.push(self.card(
                label("performance.gpu.pcie"),
                None,
                timing,
                false,
                grid(link, width),
            ));
        }
        if cards.is_empty() {
            cards.push(self.perf_note(label("performance.gpu.noSensors")));
        }
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .children(cards)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{GpuDetails, GpuPolicy, GpuStats, columns, gpu_has_power_card, policy_names};
    use argus_core::hardware::GpuPowerSource;

    #[test]
    fn gpu_details_power_card_shows_for_energy_meter_zero_baseline_without_vendor_details() {
        let blank = GpuDetails::default();
        assert!(!gpu_has_power_card(&GpuStats::default(), &blank));
        let arm_gpu = GpuStats {
            board_power: Some(0.0),
            power_source: Some(GpuPowerSource::EnergyMeter),
            ..Default::default()
        };
        assert!(gpu_has_power_card(&arm_gpu, &blank));
    }
    #[test]
    fn readings_share_available_space() {
        assert_eq!(columns(6, 780.), 3);
        assert_eq!(columns(3, 950.), 3);
        assert_eq!(columns(6, 250.), 1);
    }
    #[test]
    fn domains_have_different_masks_and_thermal_is_not_duplicated() {
        assert_eq!(policy_names(GpuPolicy::Nvml(1)), ["idle"]);
        assert_eq!(policy_names(GpuPolicy::Nvml(0x64)), ["power", "thermal"]);
        assert_eq!(policy_names(GpuPolicy::Adl(5)), ["power", "current"]);
        assert_eq!(policy_names(GpuPolicy::Igcl(24)), ["voltageLimit", "idle"]);
        assert_eq!(policy_names(GpuPolicy::Nvml(1 << 28)), ["otherPolicy"]);
        assert!(policy_names(GpuPolicy::Nvml(0)).is_empty());
    }
}
