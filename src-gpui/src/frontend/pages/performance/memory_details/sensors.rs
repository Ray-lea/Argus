//! Live register timings and sensor addresses are separate from SMBIOS slot order.
use super::*;
use argus_core::hardware::{MemoryTiming, SensorState};
use argus_view_logic::sensor_gap::SensorGap;

fn groups(timings: &[MemoryTiming], amd: bool) -> Vec<(String, MemoryTiming)> {
    let mut out: Vec<(String, MemoryTiming)> = Vec::new();
    for t in timings {
        let where_ = if amd {
            format!("UMC{}", t.controller)
        } else {
            format!("MC{} · CH{}", t.controller, t.channel)
        };
        let mut value = t.clone();
        value.controller = 0;
        value.channel = 0;
        if let Some((name, _)) = out.iter_mut().find(|(_, v)| v == &value) {
            name.push_str(" / ");
            name.push_str(&where_);
        } else {
            out.push((where_, value))
        }
    }
    out
}

fn entries(t: &MemoryTiming, kind: Option<&str>) -> Vec<(&'static str, u32)> {
    let lp = matches!(kind, Some("LPDDR3" | "LPDDR4" | "LPDDR5"));
    let mut row = vec![("tCL", t.cl.into())];
    if let Some(wr) = t.rcd_wr {
        row.extend([("tRCDRD", t.rcd.into()), ("tRCDWR", wr.into())]);
    } else {
        row.push(("tRCD", t.rcd.into()));
    }
    row.extend([
        (if lp { "tRPpb" } else { "tRP" }, t.rp.into()),
        ("tRAS", t.ras.into()),
    ]);
    for (name, v) in [
        ("tCWL", t.cwl),
        ("tRC", t.rc),
        ("tRFC", t.rfc),
        ("tFAW", t.faw),
        ("tRRD_S", t.rrd_s),
        (
            if kind == Some("LPDDR3") {
                "tRRD"
            } else {
                "tRRD_L"
            },
            t.rrd_l,
        ),
    ] {
        if let Some(v) = v {
            row.push((name, v.into()))
        }
    }
    if let Some(v) = t.refi {
        row.push(("tREFI", v))
    }
    row
}

impl Desktop {
    pub(super) fn memory_sensor_cards(
        &self,
        window: &Window,
        cx: &Context<Self>,
    ) -> Vec<AnyElement> {
        let Some(hw) = self.snapshot.as_ref().map(|s| &s.hardware) else {
            return vec![];
        };
        let Some(data) = hw.memory_sensors.as_deref() else {
            if !self.kernel_sensors_supported() {
                return vec![];
            }
            let state = hw.cpu_sensors.as_ref().map(|c| c.state).unwrap_or_default();
            let (message, gap) = if !self.held.settings.kernel_sensors {
                (
                    label("performance.memory.enableSensors"),
                    Some(SensorGap::Off),
                )
            } else if state == SensorState::Ready
                && hw
                    .cpu_sensors
                    .as_ref()
                    .is_some_and(|c| !c.memory_snapshot_available)
            {
                (
                    label("performance.memory.updateService"),
                    Some(SensorGap::Failing(SensorState::ServiceUnavailable)),
                )
            } else if matches!(state, SensorState::Ready | SensorState::Pending) {
                (label("performance.cpu.sensorState.pending"), None)
            } else {
                (
                    label(&format!("performance.cpu.sensorState.{}", state.as_str())),
                    self.sensor_gap(),
                )
            };
            return vec![
                div()
                    .flex()
                    .flex_wrap()
                    .gap_2()
                    .items_center()
                    .text_color(self.nav.palette.muted)
                    .child(message)
                    .when_some(gap, |d, gap| {
                        d.child(
                            self.btn_small(
                                "memory-sensors-setting",
                                label(if gap == SensorGap::Off {
                                    "common.sensorGap.enable"
                                } else {
                                    "shell.page.settings"
                                }),
                                None,
                                widgets::Tone::Ghost,
                            )
                            .on_click(cx.listener(
                                move |this, _, window, cx| {
                                    this.go_to_sensors(Some(gap), window, cx)
                                },
                            )),
                        )
                    })
                    .into_any_element(),
            ];
        };
        let p = self.nav.palette;
        let width = (self.detail_width(window) - 34.) * 13. / f32::from(theme::font(13.));
        let mut cards = Vec::new();
        let amd = hw.cpu.vendor == "AuthenticAMD";
        let rows = groups(&data.timings, amd);
        if !rows.is_empty() {
            let mut tables = div().flex().flex_col().gap(px(12.));
            for (name, record) in rows {
                let timings = entries(&record, hw.memory.kind.as_deref());
                let fit = (((width + 12.) / 83.).floor() as usize).clamp(1, 12);
                let cols = timings.len().div_ceil(timings.len().div_ceil(fit));
                let row = div()
                    .grid()
                    .grid_cols(cols as u16)
                    .gap_x(px(12.))
                    .gap_y(px(10.))
                    .children(timings.into_iter().map(|(key, value)| {
                        self.sensor_reading(key.into(), value.to_string(), "")
                    }));
                tables = tables.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(8.))
                        .child(
                            div()
                                .text_size(theme::font(12.))
                                .text_color(p.muted)
                                .child(name),
                        )
                        .child(row),
                );
            }
            cards.push(self.card(
                label("performance.memory.timings"),
                None,
                Some(label("performance.memory.cycles")),
                false,
                tables,
            ));
        }
        if !data.temperatures.is_empty() {
            let cells = data
                .temperatures
                .iter()
                .map(|s| {
                    let source = if s.address >= 0x50 { "SPD5118" } else { "TSOD" };
                    self.sensor_reading(
                        format!("{source} 0x{:02X}", s.address),
                        crate::regional::decimal(f64::from(s.celsius), 4),
                        "°C",
                    )
                    .into_any_element()
                })
                .collect::<Vec<_>>();
            cards.push(self.card(
                label("performance.memory.temperatures"),
                None,
                Some(label("performance.memory.addressHint")),
                false,
                self.reading_grid(cells, width),
            ));
        }
        // Said in place of "no timings": what is missing is support for them.
        let hint = self.support_hint(hardware_support::SupportScope::Memory, cx);
        let mut notes = Vec::new();
        for (state, key) in [
            (data.timing_state, "noTiming"),
            (data.temperature_state, "noTemperature"),
        ] {
            let message = match state {
                SensorState::Ready => continue,
                SensorState::Unsupported if key == "noTiming" && hint.is_some() => continue,
                SensorState::NoData | SensorState::Unsupported => {
                    label(&format!("performance.memory.{key}"))
                }
                _ => label(&format!("performance.cpu.sensorState.{}", state.as_str())),
            };
            if !notes.contains(&message) {
                notes.push(message)
            }
        }
        if !notes.is_empty() {
            cards.push(
                div()
                    .text_color(p.muted)
                    .text_size(theme::font(12.))
                    .child(notes.join("  "))
                    .into_any_element(),
            );
        }
        cards.extend(hint);
        cards
    }
}

#[cfg(test)]
mod tests {
    use super::{MemoryTiming, entries, groups};
    #[test]
    fn identical_channels_share_a_single_set_of_values() {
        let a = MemoryTiming {
            cl: 40,
            rcd: 38,
            rp: 38,
            ras: 76,
            ..Default::default()
        };
        let b = MemoryTiming {
            controller: 1,
            ..a.clone()
        };
        let c = MemoryTiming {
            channel: 1,
            rcd_wr: Some(32),
            ..a.clone()
        };
        assert_eq!(entries(&a, Some("DDR5")).len(), 4);
        assert_eq!(entries(&c, Some("DDR5")).len(), 5);
        assert_eq!(groups(&[a, b, c], false).len(), 2);
    }
}
