//! Memory performance view and physical/compressed composition breakdown.
use super::super::super::units::{ByteUnit, ByteUnitExt, GIGA, MEGA, TERA};
use super::super::super::*;
use super::{HALF_MIN, MAIN_MIN, MEMORY_BANDWIDTH, gb, gb_symbol, missing};
use argus_core::hardware::{Hardware, SensorState};
use argus_view_logic::sensor_gap::SensorGap;
use charts::{ChartHeight, Line, Look, MetricFormat, RateScale, Scale};

/// Memory parts that do not overlap; standby and the rest are unknown without the page lists.
fn memory_composition(
    sys: &argus_core::SystemStats,
) -> (f64, Option<f64>, Option<f64>, Option<f64>) {
    let total = (sys.mem_total as f64).max(0.);
    let Some(lists) = sys.memory_lists.as_ref() else {
        return ((sys.mem_used as f64).clamp(0., total), None, None, None);
    };
    let free = (lists.free as f64).clamp(0., total);
    let standby = (lists.standby as f64).clamp(0., total - free);
    let modified = (lists.modified as f64).clamp(0., total - free - standby);
    (
        total - free - standby - modified,
        Some(modified),
        Some(standby),
        Some(free),
    )
}

/// What the memory is, as its page's header and the device list name it:
/// the installed capacity (what Windows can use, when the firmware does not
/// say) and its type, e.g. "96 GB DDR5". Empty before the first sample.
pub(super) fn memory_model(snapshot: &argus_core::Snapshot) -> String {
    let memory = &snapshot.hardware.memory;
    let installed = memory.installed as f64;
    let display_bytes = if installed > 0. {
        installed
    } else {
        snapshot.system.mem_total as f64
    };
    if display_bytes <= 0. {
        return String::new();
    }
    let units = ByteUnit::current();
    let capacity = if display_bytes >= units.multiple(TERA) {
        units.figure(display_bytes, TERA, 1)
    } else {
        units.figure(display_bytes, GIGA, 0)
    };
    match memory.kind.as_deref() {
        Some(kind) => format!("{capacity} {kind}"),
        None => capacity,
    }
}

impl Desktop {
    pub(in crate::frontend) fn sync_memory_bandwidth(&self) {
        self.host
            .app()
            .sampler
            .send(crate::sampler::Control::SetMemoryBandwidth(
                self.prefs.get(MEMORY_BANDWIDTH, false),
            ));
    }

    fn bandwidth_status(&self, hw: &Hardware, cx: &Context<Self>) -> AnyElement {
        let cpu = hw.cpu_sensors.as_ref();
        let state = cpu.map(|s| s.state).unwrap_or_default();
        let (message, gap) = if !self.held.settings.kernel_sensors {
            (
                label("performance.memory.bandwidthEnable"),
                Some(SensorGap::Off),
            )
        } else if state == SensorState::Ready && cpu.is_some_and(|s| !s.memory_bandwidth_available)
        {
            (
                label("performance.memory.updateService"),
                Some(SensorGap::Failing(SensorState::ServiceUnavailable)),
            )
        } else {
            let state = hw.memory_bandwidth.map(|b| b.state).unwrap_or_else(|| {
                if state == SensorState::Ready {
                    SensorState::Pending
                } else {
                    state
                }
            });
            let gap = match state {
                SensorState::ServiceUnavailable
                | SensorState::DriverUnavailable
                | SensorState::ModuleRejected => Some(SensorGap::Failing(state)),
                _ => None,
            };
            (
                label(&format!("performance.cpu.sensorState.{}", state.as_str())),
                gap,
            )
        };
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .text_color(self.nav.palette.muted)
            .child(message)
            .when_some(gap, |d, gap| {
                d.child(
                    self.btn_small(
                        "memory-bandwidth-settings",
                        label("shell.page.settings"),
                        None,
                        widgets::Tone::Ghost,
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.go_to_sensors(Some(gap), window, cx)
                    })),
                )
            })
            .into_any_element()
    }

    fn bandwidth_panel(
        &self,
        hw: &Hardware,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        if !self.kernel_sensors_supported()
            || !argus_service::SensorClient::memory_bandwidth_supported(hw)
        {
            return Vec::new();
        }
        let enabled = self.prefs.get(MEMORY_BANDWIDTH, false);
        let title = label("performance.memory.bandwidth");
        let switch = self.toggle(
            "memory-bandwidth",
            title.clone(),
            enabled,
            false,
            |this, on, window, cx| this.preference(MEMORY_BANDWIDTH, json!(on), window, cx),
            window,
            cx,
        );
        let mut row = div()
            .mt(px(14.))
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .flex_shrink_0()
            .gap_2()
            .text_size(theme::font(13.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(title)
                    .child(switch),
            );
        if !enabled {
            return vec![row.into_any_element()];
        }
        let Some(bw) = hw
            .memory_bandwidth
            .filter(|b| b.state == SensorState::Ready)
        else {
            return vec![row.child(self.bandwidth_status(hw, cx)).into_any_element()];
        };
        let read = label("performance.disk.read");
        let write = label("performance.disk.write");
        let color = self.nav.palette.memory;
        let rate = |v: u64| charts::byte_rate(v as f64);
        row = row.child(
            div()
                .flex()
                .flex_wrap()
                .gap_x(px(16.))
                .gap_y(px(4.))
                .children(
                    [
                        (read.clone(), bw.read),
                        (write.clone(), bw.write),
                        (label("performance.memory.bandwidthTotal"), bw.total),
                    ]
                    .into_iter()
                    .map(|(name, value)| {
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(div().text_color(self.nav.palette.muted).child(name))
                            .child(left_to_right(
                                div().font_weight(theme::LABEL_WEIGHT).child(rate(value)),
                            ))
                    }),
                ),
        );
        let chart = self.chart_view(
            "memory-bandwidth-rate",
            &[
                Line::new("hardware.memoryBandwidth.read", color).label(read.clone()),
                Line::new("hardware.memoryBandwidth.write", color)
                    .dashed()
                    .label(write.clone()),
            ],
            Some(Scale::Rate(RateScale::Disk)),
            ChartHeight::Fill,
            Look::boxed(label("performance.memory.bandwidthChart"))
                .format(MetricFormat::ByteRate)
                .min_height(px(HALF_MIN))
                .legend(vec![(read, false), (write, true)]),
            cx,
        );
        vec![
            row.into_any_element(),
            div()
                .mt(px(8.))
                .flex_1()
                .flex()
                .flex_col()
                .child(chart)
                .into_any_element(),
        ]
    }

    pub(super) fn memory_view(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let p = self.nav.palette;
        let Some(snapshot) = self.snapshot.as_deref() else {
            return Vec::new();
        };
        let sys = &snapshot.system;
        let memory = &snapshot.hardware.memory;
        let total = sys.mem_total as f64;
        let model = memory_model(snapshot);
        let page = self.hardware_page("memoryPage");
        let compact =
            self.detail_width(window) < f32::from(theme::font_dimension("pageTitleSize")) * 10.;
        let head = self.perf_head(
            label(if compact {
                "components.metric.memory.short"
            } else {
                "common.resource.memory"
            }),
            Some(model),
            Some(self.hardware_tabs("memoryPage", page, cx)),
        );
        if page == DevicePage::Details {
            return vec![head, self.memory_details(memory, window, cx)];
        }
        let (used, modified, standby, free) = memory_composition(sys);
        let compression = sys
            .memory_compression
            .as_ref()
            .map(|c| (c.resident as f64, c.stored as f64));
        // Compressed memory is part of the memory in use: the in-use fill in
        // stripes, at its end next to the modified part. The pattern is laid
        // out in device pixels.
        let stripe = 2. * window.scale_factor();
        let hatch = gpui_kit::gpui::pattern_slash(p.memory.opacity(0.55), stripe, stripe * 1.5);
        let squeezed = compression.map_or(0., |(resident, _)| resident.clamp(0., used));
        let fraction = |bytes: f64| (bytes / total.max(1.)).clamp(0., 1.) as f32;
        let segment = |start: f64, length: f64, fill: gpui_kit::gpui::Background| {
            div()
                .absolute()
                .top_0()
                .bottom_0()
                .left(relative(fraction(start)))
                .w(relative(fraction(length)))
                .bg(fill)
        };
        let reading = |bytes: Option<f64>| bytes.map(theme::memory).unwrap_or_else(missing);
        let bar = div()
            .relative()
            .flex_shrink_0()
            .h(px(28.))
            .mt(px(14.))
            .overflow_hidden()
            .border_1()
            .border_color(p.memory.opacity(0.45))
            .rounded(px(4.))
            .child(segment(0., used - squeezed, p.memory.opacity(0.55).into()))
            .when(squeezed > 0., |d| {
                d.child(segment(used - squeezed, squeezed, hatch))
            })
            .child(segment(
                used,
                modified.unwrap_or(0.),
                p.memory.opacity(0.9).into(),
            ))
            .child(segment(
                used + modified.unwrap_or(0.),
                standby.unwrap_or(0.),
                p.memory.opacity(0.2).into(),
            ));
        let legend_item =
            |id: &'static str, swatch: Div, description: &'static str, text: String| {
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(
                        swatch
                            .id(id)
                            .size(px(10.))
                            .rounded(px(2.))
                            .flex_shrink_0()
                            .tooltip(move |window, cx| {
                                widgets::tooltip(label(description), window, cx)
                            }),
                    )
                    .child(text)
            };
        let legend = div()
            .flex()
            .flex_wrap()
            .flex_shrink_0()
            .gap_x(px(18.))
            .mt(px(6.))
            .text_size(theme::font(12.))
            .text_color(p.muted)
            .child(legend_item(
                "memory-legend-used",
                div().bg(p.memory.opacity(0.55)),
                "performance.memory.inUseDescription",
                tr!(
                    "performance.memory.legendInUse",
                    value = theme::memory(used)
                ),
            ))
            .when_some(compression, |d, (resident, _)| {
                d.child(legend_item(
                    "memory-legend-compressed",
                    div().bg(hatch),
                    "performance.memory.compressedDescription",
                    tr!(
                        "performance.memory.legendCompressed",
                        value = theme::memory(resident)
                    ),
                ))
            })
            .child(legend_item(
                "memory-legend-modified",
                div().bg(p.memory.opacity(0.9)),
                "performance.memory.modifiedDescription",
                tr!(
                    "performance.memory.legendModified",
                    value = reading(modified)
                ),
            ))
            .child(legend_item(
                "memory-legend-standby",
                div().bg(p.memory.opacity(0.2)),
                "performance.memory.standbyDescription",
                tr!("performance.memory.legendStandby", value = reading(standby)),
            ))
            .child(legend_item(
                "memory-legend-free",
                div().border_1().border_color(p.stroke_strong),
                "performance.memory.freeDescription",
                tr!("performance.memory.legendFree", value = reading(free)),
            ));
        let units = ByteUnit::current();
        let gb_stat =
            |key: &str, bytes: f64| self.stat(label(key), gb(bytes), Some(gb_symbol()), None);
        let in_use = if let Some((resident, stored)) = compression {
            // "39.5 GB (3.4 GB)", as Task Manager's "In use (Compressed)".
            let unit = |unit: String| {
                div()
                    .ml(px(2.))
                    .text_size(theme::font(13.))
                    .text_color(p.muted)
                    .child(unit)
            };
            let (part, part_unit) = if resident >= units.multiple(GIGA) {
                (gb(resident), units.symbol(GIGA))
            } else {
                (
                    format!("{}", (resident / units.multiple(MEGA)).round()),
                    units.symbol(MEGA),
                )
            };
            let value = div()
                .flex()
                .items_baseline()
                .child(gb(used))
                .child(unit(gb_symbol()))
                .child(div().ml(px(6.)).child(format!("({part}")))
                .child(unit(part_unit.into()))
                .child(")");
            let value = left_to_right(value).into_any_element();
            let hint = [
                tr!(
                    "performance.memory.legendInUse",
                    value = theme::memory(used)
                ),
                label("performance.memory.inUseDescription"),
                String::new(),
                tr!(
                    "performance.memory.legendCompressed",
                    value = theme::memory(resident)
                ),
                tr!(
                    "performance.memory.compressedSaving",
                    stored = theme::memory(stored),
                    saved = theme::memory((stored - resident).max(0.))
                ),
            ]
            .join("\n");
            self.hinted(
                "memory-stat-in-use",
                Some(hint),
                self.stat_element(label("performance.memory.inUseCompressed"), value, None),
            )
        } else {
            gb_stat("performance.memory.inUse", used)
        };
        // How the commit limit is made up, how much of it is left, and the
        // peaks since Windows started.
        // Number and unit stay on one line when the card wraps.
        let amount = |bytes: u64| theme::memory(bytes as f64).replace(' ', "\u{a0}");
        // A peak of 0 while something is in use is one a snapshot lacks; with
        // nothing in use since Windows started (no page file), 0 is the peak.
        let peak_of = |peak: u64, now: u64| {
            if peak == 0 && now > 0 {
                missing()
            } else {
                amount(peak)
            }
        };
        let mut committed_hint = vec![
            tr!(
                "performance.memory.committedValue",
                value = amount(sys.commit_used)
            ),
            label("performance.memory.committedDescription"),
            String::new(),
            tr!(
                "performance.memory.commitLimitValue",
                value = amount(sys.commit_limit)
            ),
        ];
        if let Some(page_file) = sys.page_file {
            // RAM as read, unknown if that read failed; limit minus page file mixes two calls
            // a resize can fall between.
            let physical = if sys.mem_total > 0 {
                amount(sys.mem_total)
            } else {
                missing()
            };
            committed_hint.push(tr!(
                "performance.memory.commitLimitSplit",
                memory = physical,
                file = amount(page_file.size)
            ));
        }
        committed_hint.push(tr!(
            "performance.memory.commitLimitDescription",
            left = amount(sys.commit_limit.saturating_sub(sys.commit_used)),
            peak = peak_of(sys.commit_peak, sys.commit_used)
        ));
        if let Some(page_file) = sys.page_file {
            committed_hint.extend([
                String::new(),
                tr!(
                    "performance.memory.pageFileUsage",
                    used = amount(page_file.in_use),
                    size = amount(page_file.size),
                    peak = peak_of(page_file.peak, page_file.in_use)
                ),
                label("performance.memory.pageFileDescription"),
            ]);
        }
        let stats = vec![
            in_use,
            gb_stat("performance.memory.available", sys.mem_available as f64),
            self.hinted(
                "memory-stat-committed",
                Some(committed_hint.join("\n")),
                self.stat(
                    label("performance.memory.committed"),
                    format!(
                        "{} / {}",
                        gb(sys.commit_used as f64),
                        gb(sys.commit_limit as f64)
                    ),
                    Some(gb_symbol()),
                    // Page files in use / allocated, part of the commit limit (a seventh
                    // figure would narrow the figures to four columns). The value keeps
                    // to one line, so a narrow column wraps the note after its label.
                    Some(tr!(
                        "performance.memory.committedPageFile",
                        value = sys.page_file.map_or_else(missing, |page_file| {
                            format!(
                                "{} / {} {}",
                                gb(page_file.in_use as f64),
                                gb(page_file.size as f64),
                                gb_symbol()
                            )
                            .replace(' ', "\u{a0}")
                        })
                    )),
                ),
            ),
            gb_stat("performance.memory.cached", sys.cached as f64),
            self.stat_parts(
                label("performance.memory.pagedPool"),
                theme::memory(sys.kernel_paged as f64),
            ),
            self.stat_parts(
                label("performance.memory.nonPagedPool"),
                theme::memory(sys.kernel_nonpaged as f64),
            ),
        ];
        let plain = |value: String| div().child(value).into_any_element();
        let reserved = (memory.installed as f64 - total).max(0.);
        let form_factor = memory.form_factor.as_deref();
        let mut rows = vec![
            (
                super::memory_details::speed_label(memory),
                plain(super::memory_details::speed_summary(memory)),
            ),
            (
                label("performance.memory.slotsUsed"),
                plain(if memory.slots_total > 0 {
                    format!("{} / {}", memory.slots_used, memory.slots_total)
                } else {
                    missing()
                }),
            ),
            (
                label("performance.memory.formFactor"),
                plain(match form_factor {
                    Some("onboard") => label("performance.memory.onboard"),
                    Some(value) => value.into(),
                    None => missing(),
                }),
            ),
            (
                label("performance.memory.type"),
                plain(memory.kind.clone().unwrap_or_else(missing)),
            ),
        ];
        if reserved > 0. {
            rows.push((
                label("performance.memory.reserved"),
                plain(units.figure(reserved, MEGA, 0)),
            ));
        }
        let mut content = vec![
            head,
            self.chart_view(
                "memory-usage",
                &[Line::new("system.memUsed", p.memory)],
                Some(Scale::Fixed(total.max(1.))),
                ChartHeight::Fill,
                Look::boxed(label("performance.memory.usage"))
                    .top(format!("{} {}", gb(total), gb_symbol()))
                    .format(MetricFormat::Gigabytes)
                    .min_height(px(MAIN_MIN)),
                cx,
            ),
            bar.into_any_element(),
            legend.into_any_element(),
        ];
        content.extend(self.bandwidth_panel(&snapshot.hardware, window, cx));
        content.push(self.perf_stats(stats, rows, false, window));
        content
    }
}
