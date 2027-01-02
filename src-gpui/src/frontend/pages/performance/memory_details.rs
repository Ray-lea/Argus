//! The firmware's Memory Device records, compared in slot order.
use super::*;
use argus_core::hardware::{MemoryInfo, MemorySlot};
use charts::{Line, Look, MetricFormat, Scale};
mod sensors;

pub(super) fn speed_label(info: &MemoryInfo) -> String {
    label(if info.slots.iter().any(|s| s.configured_speed.is_some()) {
        "performance.memory.configured"
    } else if info.slots.iter().any(|s| s.speed.is_some()) {
        "performance.memory.maximum"
    } else {
        "performance.memory.speed"
    })
}
pub(super) fn speed_summary(info: &MemoryInfo) -> String {
    let mut rates = info.slots.iter().filter_map(|s| s.configured_speed);
    let Some(first) = rates.next() else {
        return rate(info.speed);
    };
    let (min, max) = rates.fold((first, first), |(low, high), n| (low.min(n), high.max(n)));
    if min == max {
        rate(Some(min))
    } else {
        format!("{min}–{max} MT/s")
    }
}

fn rate(value: Option<u32>) -> String {
    value
        .filter(|v| *v > 0)
        .map(|v| format!("{v} MT/s"))
        .unwrap_or_else(missing)
}
fn values(slot: &MemorySlot) -> [String; 6] {
    let width = |v: Option<u16>| v.map(|n| n.to_string()).unwrap_or_else(missing);
    [
        slot.capacity
            .map(|n| ByteUnit::current().memory(n as f64))
            .unwrap_or_else(missing),
        rate(slot.configured_speed),
        rate(slot.speed),
        slot.ranks.map(|v| v.to_string()).unwrap_or_else(missing),
        if slot.data_width.is_some() || slot.total_width.is_some() {
            format!(
                "{} / {} bit",
                width(slot.data_width),
                width(slot.total_width)
            )
        } else {
            missing()
        },
        slot.configured_mv
            .map(|v| format!("{} V", crate::regional::decimal(f64::from(v) / 1000., 3)))
            .unwrap_or_else(missing),
    ]
}

impl Desktop {
    pub(super) fn memory_details(
        &self,
        info: &MemoryInfo,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut blocks = self.memory_sensor_cards(window, cx);
        if let Some(watts) = self
            .snapshot
            .as_deref()
            .and_then(|s| s.hardware.power.memory)
            .map(f64::from)
            .filter(|v| v.is_finite())
        {
            let height = self
                .perf_card_height(window)
                .unwrap_or_else(|| window.viewport_size().height);
            let plot = self.chart_view(
                "memory-detail-power",
                &[Line::new("hardware.power.memory", self.nav.palette.memory)
                    .label(label("performance.gpu.power"))],
                Some(Scale::Round {
                    floor: 5.,
                    unit: "W",
                }),
                px((f32::from(height) * 0.22).clamp(110., 220.)),
                Look::boxed(String::new()).format(MetricFormat::Watts),
                cx,
            );
            blocks.push(self.card(
                label("performance.cpu.charts.power"),
                None,
                Some(format!("{} W", units::watts(watts))),
                false,
                plot,
            ));
        }
        blocks.push(self.slot_table(info, window, cx));
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .children(blocks)
            .into_any_element()
    }

    fn slot_table(&self, info: &MemoryInfo, window: &Window, cx: &Context<Self>) -> AnyElement {
        let p = self.nav.palette;
        let show_all = self.prefs.get("memoryEmptySlots", false) || info.slots_used == 0;
        let mut counts = std::collections::HashMap::new();
        for name in info.slots.iter().filter_map(|s| s.locator.as_deref()) {
            *counts.entry(name).or_insert(0usize) += 1;
        }
        let slots = info
            .slots
            .iter()
            .enumerate()
            .filter(|(_, s)| show_all || s.populated)
            .map(|(i, s)| {
                let name = s.locator.as_deref().filter(|v| counts.get(v) == Some(&1));
                (i, name, s.populated, values(s))
            })
            .collect::<Vec<_>>();
        let width = self.detail_width(window) - 34.;
        let scale = f32::from(theme::font(13.)) / 13.;
        let columns = (((width / scale - 158.) / 137.).floor() as usize).clamp(1, 8);
        let names = [
            "performance.disk.capacity",
            "performance.memory.configured",
            "performance.memory.maximum",
            "performance.memory.ranks",
            "performance.memory.widths",
            "performance.memory.voltage",
        ];
        let mut body = div().flex().flex_col().gap(px(16.));
        if slots.is_empty() {
            body = body.child(
                div()
                    .text_color(p.muted)
                    .child(label("performance.memory.noModules")),
            );
        }
        let absent = missing();
        for block in slots.chunks(columns) {
            let label_width = (width * 0.42).min(150. * scale).max(50.);
            let column_width = (width - label_width - 20.) / block.len() as f32 - 10.;
            let mut table = div().flex().flex_col();
            for row in 0..=names.len() {
                // Omit unsupported rows, except for capacity: the firmware may
                // report a populated device with unknown size.
                if row > 1
                    && !block
                        .iter()
                        .any(|(_, _, used, v)| *used && v[row - 1] != absent)
                {
                    continue;
                }
                let title = if row == 0 {
                    label("common.name")
                } else {
                    label(names[row - 1])
                };
                let heading = row == 0;
                let part = div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .px(px(10.))
                    .py(px(9.))
                    .when(heading, |d| {
                        d.rounded(px(5.))
                            .bg(p.ink.opacity(0.045))
                            .font_weight(theme::LABEL_WEIGHT)
                    })
                    .when(row > 1, |d| d.border_t_1().border_color(p.stroke))
                    .child(
                        div()
                            .w(px(label_width))
                            .flex_shrink_0()
                            .text_color(p.muted)
                            .child(title),
                    )
                    .children(block.iter().map(|(index, name, used, values)| {
                        let cell = div()
                            .min_w_0()
                            .flex_1()
                            .when(!used, |d| d.text_color(p.faint));
                        if heading {
                            let full = info.slots[*index].locator.clone();
                            let text = name
                                .filter(|&v| {
                                    let run = theme::text_run(v, theme::LABEL_WEIGHT, cx);
                                    let line = window.text_system().layout_line(
                                        v,
                                        theme::font(13.),
                                        &[run],
                                        None,
                                    );
                                    f32::from(line.width) + 1. <= column_width
                                })
                                .map(str::to_owned)
                                .unwrap_or_else(|| {
                                    tr!("performance.memory.slot", index = index + 1)
                                });
                            return cell
                                .id(SharedString::from(format!("dimm-{index}")))
                                .when_some(full.filter(|v| *v != text), |d, locator| {
                                    d.tooltip(move |window, cx| {
                                        widgets::tooltip(locator.clone(), window, cx)
                                    })
                                })
                                .child(text)
                                .into_any_element();
                        }
                        let value = if !used && row == 1 {
                            label("performance.memory.empty")
                        } else if !used {
                            String::new()
                        } else {
                            values[row - 1].clone()
                        };
                        cell.child(value).into_any_element()
                    }));
                table = table.child(part);
            }
            body = body.child(table);
        }
        let note = (width >= 260. * scale).then(|| "SMBIOS".into());
        let title = label("performance.memory.slots");
        if info.slots.iter().any(|s| !s.populated) && info.slots_used > 0 {
            let toggle = self.segments(
                "memory-slots",
                [("installed", false), ("all", true)]
                    .into_iter()
                    .map(|(id, value)| {
                        (
                            label(&format!("performance.memory.{id}")),
                            None,
                            FrontendAction::Preference("memoryEmptySlots".into(), json!(value)),
                            value == show_all,
                        )
                    })
                    .collect(),
                cx,
            );
            self.card_with_control(title, note, toggle, body)
        } else {
            self.card(title, None, note, false, body)
        }
    }
}
#[cfg(test)]
mod tests {
    use super::{MemoryInfo, MemorySlot, speed_summary};
    #[test]
    fn configured_rates_do_not_mix_with_rated_speeds() {
        let mut memory = MemoryInfo {
            speed: Some(4400),
            ..Default::default()
        };
        for rate in [Some(4800), None, Some(4400)] {
            memory.slots.push(MemorySlot {
                speed: Some(5600),
                configured_speed: rate,
                ..Default::default()
            });
        }
        let text = speed_summary(&memory);
        assert!(text.contains("4400") && text.contains("4800") && !text.contains("5600"));
    }
}
