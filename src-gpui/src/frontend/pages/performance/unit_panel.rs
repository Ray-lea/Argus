//! Per-unit process attribution panel for the Performance page.
//!
//! Displays the top applications using the selected hardware unit (either live
//! or pinned at a clicked/scrubbed historical timestamp) with process
//! filtering, compact/detailed row modes, per-GPU-engine selection, and direct
//! Inspect, Suspend/Resume, and Stop actions reusing Argus's existing process
//! dialogs and safety rules.

use super::super::super::*;
use super::rail_view::{Device, selected_device};
use crate::frontend::state::GpuUnitFocus;
use argus_view_logic::reading_card::{App as AttributedApp, Device as CardDevice};
use argus_view_logic::unit_history::{
    LiveAppStatus, PerformanceUnit, UnitSample, filter_apps, live_app_state,
};
use charts::Look;

/// Formats a Unix millisecond timestamp as local `HH:MM:SS` (falling back to UTC).
fn format_sample_clock(timestamp_ms: i64) -> String {
    let nanos = (timestamp_ms as i128).saturating_mul(1_000_000);
    let Ok(utc) = time::OffsetDateTime::from_unix_timestamp_nanos(nanos) else {
        return String::new();
    };
    let dt = crate::regional::local_time(utc).unwrap_or(utc);
    format!("{:02}:{:02}:{:02}", dt.hour(), dt.minute(), dt.second())
}

/// Formats one attribution figure or pair for `device`.
fn format_unit_figures(
    device: CardDevice,
    by_memory: bool,
    figures: [f64; 2],
    bits: bool,
) -> [String; 2] {
    let fmt = |value: f64| match device {
        CardDevice::Gpu if by_memory => theme::memory(value),
        CardDevice::Cpu | CardDevice::Gpu | CardDevice::Npu => format!("{}%", theme::cpu(value)),
        CardDevice::Memory => theme::memory(value),
        CardDevice::Disk => theme::bytes(value, true),
        CardDevice::Network => theme::network(value, bits),
    };
    [
        fmt(figures[0]),
        if device.pair() {
            fmt(figures[1])
        } else {
            String::new()
        },
    ]
}

impl Desktop {
    /// Current filter text typed inside the Performance unit process panel.
    pub(super) fn unit_panel_filter_query(&self, cx: &App) -> String {
        self.overlay
            .inputs
            .get("unitPanelFilter")
            .map(|input| input.read(cx).value().to_string())
            .unwrap_or_default()
    }

    /// Number of rows currently visible after filtering for the active unit.
    pub(super) fn active_unit_panel_row_count(&self, cx: &App) -> usize {
        let Some(unit) = self.active_performance_unit() else {
            return 0;
        };
        let pinned = self.perf.pinned_samples.get(&unit);
        let latest = if pinned.is_none() {
            self.perf.unit_history.latest(&unit)
        } else {
            None
        };
        let Some(sample) = pinned.or(latest.as_ref()) else {
            return 0;
        };
        let query = self.unit_panel_filter_query(cx);
        filter_apps(&sample.busiest.apps, &query).len()
    }

    /// Returns the active [`PerformanceUnit`] for the given rail `device`, if supported.
    pub(super) fn performance_unit_for(&self, device: &Device) -> Option<PerformanceUnit> {
        match device.kind {
            "cpu" => Some(PerformanceUnit::Cpu),
            "memory" => Some(PerformanceUnit::Memory),
            "disk" => Some(PerformanceUnit::Disk(device.stable.clone())),
            "network" => Some(PerformanceUnit::Network(device.stable.clone())),
            "gpu" => match self.perf.gpu_unit_focus.get(&device.stable) {
                Some(GpuUnitFocus::Memory) => {
                    Some(PerformanceUnit::GpuMemory(device.stable.clone()))
                }
                Some(GpuUnitFocus::Engine(engine)) => Some(PerformanceUnit::GpuEngine(
                    device.stable.clone(),
                    engine.clone(),
                )),
                Some(GpuUnitFocus::Compute) | None => {
                    Some(PerformanceUnit::GpuCompute(device.stable.clone()))
                }
            },
            "npu" => Some(PerformanceUnit::Npu(device.stable.clone())),
            _ => None,
        }
    }

    /// Returns the currently selected Performance page's [`PerformanceUnit`].
    pub(super) fn active_performance_unit(&self) -> Option<PerformanceUnit> {
        let devices = self.listed_devices();
        let shown = self.shown_devices(&devices);
        let idx = selected_device(&devices, &shown, &self.perf.device);
        let device = devices.get(idx)?;
        self.performance_unit_for(device)
    }

    /// Whether the `UnitProcessPanel` (and its filter input) is currently
    /// drawn in the active Performance view (false on Details subpages and Battery).
    pub(in crate::frontend) fn unit_panel_visible(&self) -> bool {
        if self.nav.page != Page::Performance {
            return false;
        }
        let devices = self.listed_devices();
        let shown = self.shown_devices(&devices);
        let idx = selected_device(&devices, &shown, &self.perf.device);
        let Some(device) = devices.get(idx) else {
            return false;
        };
        let details = match device.kind {
            "cpu" => self.perf.cpu_page == DevicePage::Details,
            "disk" => self.perf.disk_page == DevicePage::Details,
            "memory" => self.hardware_page("memoryPage") == DevicePage::Details,
            "gpu" => self.hardware_page("gpuPage") == DevicePage::Details,
            _ => false,
        };
        !details && self.performance_unit_for(device).is_some()
    }

    /// Pins `unit` to the nearest buffered attribution sample for `target_ms`.
    pub(super) fn pin_chart_time(
        &mut self,
        unit: PerformanceUnit,
        target_ms: f64,
        cx: &mut Context<Self>,
    ) {
        match &unit {
            PerformanceUnit::GpuCompute(key) => {
                self.perf
                    .gpu_unit_focus
                    .insert(key.clone(), GpuUnitFocus::Compute);
            }
            PerformanceUnit::GpuMemory(key) => {
                self.perf
                    .gpu_unit_focus
                    .insert(key.clone(), GpuUnitFocus::Memory);
            }
            PerformanceUnit::GpuEngine(key, engine) => {
                self.perf
                    .gpu_unit_focus
                    .insert(key.clone(), GpuUnitFocus::Engine(engine.clone()));
            }
            _ => {}
        }
        if let Some(sample) = self.perf.unit_history.nearest(&unit, target_ms) {
            self.perf.pinned_samples.insert(unit, sample);
        }
        cx.notify();
    }

    /// Scrolls the active device card down to reveal the `UnitProcessPanel`.
    pub(super) fn scroll_to_unit_panel(&mut self, cx: &mut Context<Self>) {
        let max_y = self.perf.device_scroll.max_offset().y;
        if max_y > px(0.) {
            self.perf.device_scroll.set_offset(point(px(0.), -max_y));
            cx.notify();
        }
    }

    /// Clears the pinned sample for `unit`, returning its panel to live mode.
    pub(super) fn unpin_unit(&mut self, unit: &PerformanceUnit, cx: &mut Context<Self>) {
        if self.perf.pinned_samples.remove(unit).is_some() {
            cx.notify();
        }
    }

    /// Clears the pinned sample for the active Performance unit (used by `Escape`).
    /// Returns `true` if a pin was cleared.
    pub(in crate::frontend) fn clear_active_performance_pin(
        &mut self,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(unit) = self.active_performance_unit() else {
            return false;
        };
        if self.perf.pinned_samples.remove(&unit).is_some() {
            cx.notify();
            return true;
        }
        false
    }

    /// Steps the pinned sample for the active Performance unit backward or forward.
    pub(in crate::frontend) fn step_performance_pin(
        &mut self,
        delta: isize,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(unit) = self.active_performance_unit() else {
            return false;
        };
        let current_ts = self.perf.pinned_samples.get(&unit).map(|s| s.timestamp);
        let Some(next) = self.perf.unit_history.step(&unit, current_ts, delta) else {
            return false;
        };
        self.perf.pinned_samples.insert(unit, next);
        cx.notify();
        true
    }

    /// Attaches pinned cursor, pin badge, back-to-live button, selection highlight,
    /// drag scrubbing, click-to-scroll, and test anchor to `look`.
    pub(super) fn unit_chart_look(
        &self,
        chart_id: &str,
        unit: PerformanceUnit,
        look: Look,
        selected: bool,
        cx: &Context<Self>,
    ) -> Look {
        let pinned_sample = self.perf.pinned_samples.get(&unit);
        let pinned_at = pinned_sample.map(|s| s.timestamp as f64);
        let pinned_label = pinned_sample.map(|s| {
            tr!(
                "performance.unitPanel.pinnedBadge",
                time = format_sample_clock(s.timestamp)
            )
        });
        let owner_pin = cx.entity().downgrade();
        let owner_clear = cx.entity().downgrade();
        let owner_end = cx.entity().downgrade();
        let click_unit = unit.clone();
        let clear_unit = unit;
        let look = look
            .pinned_at(pinned_at)
            .pinned_label(pinned_label)
            .selected(selected)
            .test_anchor(format!("chart-{chart_id}"))
            .on_click_time(move |at_ms, _is_scrub, _, cx| {
                let unit = click_unit.clone();
                let _ = owner_pin.update(cx, |this, cx| {
                    this.pin_chart_time(unit, at_ms, cx);
                });
            })
            .on_click_end(move |was_click, _, cx| {
                if was_click {
                    let _ = owner_end.update(cx, |this, cx| {
                        this.scroll_to_unit_panel(cx);
                    });
                }
            });
        if pinned_at.is_some() {
            let back_focus = self.focus_for(&format!("{chart_id}-back-to-live"), cx);
            look.clear_pin_focus(back_focus).on_clear_pin(move |_, cx| {
                let unit = clear_unit.clone();
                let _ = owner_clear.update(cx, |this, cx| {
                    this.unpin_unit(&unit, cx);
                });
            })
        } else {
            look
        }
    }

    /// Renders the per-unit process attribution card below a Performance device's stats.
    pub(super) fn unit_process_panel(
        &self,
        unit: PerformanceUnit,
        unit_label: String,
        color: Hsla,
        gpu_focus: Option<(String, GpuUnitFocus)>,
        window: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        let p = self.nav.palette;
        let pinned: Option<&UnitSample> = self.perf.pinned_samples.get(&unit);
        let latest = if pinned.is_none() {
            self.perf.unit_history.latest(&unit)
        } else {
            None
        };
        let active_sample = pinned.or(latest.as_ref());
        let is_pinned = pinned.is_some();
        let device_kind = unit.device();
        let bits = self.net_bits();
        let scale = window.scale_factor();
        let compact = self.perf.unit_panel_compact;
        let query = self.unit_panel_filter_query(cx);
        let query_trimmed = query.trim();

        let (apps, rest, unknown, by_memory, timestamp) = match active_sample {
            Some(sample) => (
                sample.busiest.apps.as_slice(),
                sample.busiest.rest,
                sample.busiest.unknown,
                sample.busiest.memory,
                Some(sample.timestamp),
            ),
            None => (&[][..], None, false, unit.is_gpu_memory(), None),
        };
        let filtered_apps = filter_apps(apps, &query);

        let title = if is_pinned && let Some(ts) = timestamp {
            tr!(
                "performance.unitPanel.pinnedTitle",
                unit = unit_label.as_str(),
                time = format_sample_clock(ts)
            )
        } else {
            tr!(
                "performance.unitPanel.liveTitle",
                unit = unit_label.as_str()
            )
        };

        let count_text = if query_trimmed.is_empty() {
            format!("· {}", apps.len())
        } else {
            format!("· {} / {}", filtered_apps.len(), apps.len())
        };

        let header_controls = {
            let mut controls = div().flex().flex_wrap().items_center().gap(px(8.));

            // GPU mode switcher: Compute, Dedicated memory, and active Engine chip
            if let Some((gpu_key, focus)) = gpu_focus {
                let compute_key = gpu_key.clone();
                let mem_key = gpu_key;
                let owner_c = cx.entity().downgrade();
                let owner_m = cx.entity().downgrade();
                let is_compute = matches!(focus, GpuUnitFocus::Compute);
                let is_mem = matches!(focus, GpuUnitFocus::Memory);
                let compute_label = label("performance.unitPanel.gpuCompute");
                let mem_label = label("performance.unitPanel.gpuMemory");
                let compute_focus = self.focus_for("unit-panel-gpu-compute", cx);
                let mem_focus = self.focus_for("unit-panel-gpu-memory", cx);
                controls = controls.child(
                    div()
                        .flex()
                        .items_center()
                        .rounded(px(6.))
                        .border_1()
                        .border_color(p.stroke)
                        .p(px(2.))
                        .gap(px(2.))
                        .text_size(theme::font(11.5))
                        .child(
                            Button::new("unit-panel-gpu-compute")
                                .relative()
                                .track_focus(&compute_focus)
                                .accessibility_label(compute_label.clone())
                                .cursor_pointer()
                                .px(px(8.))
                                .py(px(3.))
                                .rounded(px(4.))
                                .when(is_compute, |d| d.bg(p.hover).text_color(p.ink))
                                .when(!is_compute, |d| d.text_color(p.muted))
                                .hover(move |s| s.bg(p.hover).text_color(p.ink))
                                .when(self.options.test, |d| {
                                    d.child(layout::anchor_probe(
                                        "unit-panel-gpu-compute",
                                        self.nav.anchors.clone(),
                                    ))
                                })
                                .child(compute_label)
                                .on_click(move |_, _, cx| {
                                    let key = compute_key.clone();
                                    let _ = owner_c.update(cx, |this, cx| {
                                        this.perf.gpu_unit_focus.insert(key, GpuUnitFocus::Compute);
                                        cx.notify();
                                    });
                                }),
                        )
                        .child(
                            Button::new("unit-panel-gpu-memory")
                                .relative()
                                .track_focus(&mem_focus)
                                .accessibility_label(mem_label.clone())
                                .cursor_pointer()
                                .px(px(8.))
                                .py(px(3.))
                                .rounded(px(4.))
                                .when(is_mem, |d| d.bg(p.hover).text_color(p.ink))
                                .when(!is_mem, |d| d.text_color(p.muted))
                                .hover(move |s| s.bg(p.hover).text_color(p.ink))
                                .when(self.options.test, |d| {
                                    d.child(layout::anchor_probe(
                                        "unit-panel-gpu-memory",
                                        self.nav.anchors.clone(),
                                    ))
                                })
                                .child(mem_label)
                                .on_click(move |_, _, cx| {
                                    let key = mem_key.clone();
                                    let _ = owner_m.update(cx, |this, cx| {
                                        this.perf.gpu_unit_focus.insert(key, GpuUnitFocus::Memory);
                                        cx.notify();
                                    });
                                }),
                        )
                        .when_some(
                            match focus {
                                GpuUnitFocus::Engine(engine) => Some(engine),
                                _ => None,
                            },
                            |group, engine| {
                                group.child(
                                    div()
                                        .id("unit-panel-gpu-engine-chip")
                                        .px(px(8.))
                                        .py(px(3.))
                                        .rounded(px(4.))
                                        .bg(color.opacity(0.16))
                                        .text_color(p.ink)
                                        .child(engine),
                                )
                            },
                        ),
                );
            }

            // Compact / Detailed row density toggle
            let compact_label = label(if compact {
                "performance.unitPanel.detailed"
            } else {
                "performance.unitPanel.compact"
            });
            let owner_compact = cx.entity().downgrade();
            let compact_focus = self.focus_for("unit-panel-compact", cx);
            controls = controls.child(
                Button::new("unit-panel-compact")
                    .relative()
                    .track_focus(&compact_focus)
                    .accessibility_label(compact_label.clone())
                    .cursor_pointer()
                    .px(px(8.))
                    .py(px(3.))
                    .rounded(px(5.))
                    .border_1()
                    .border_color(p.stroke)
                    .text_size(theme::font(11.5))
                    .text_color(p.muted)
                    .hover(move |s| s.bg(p.hover).text_color(p.ink))
                    .when(self.options.test, |d| {
                        d.child(layout::anchor_probe(
                            "unit-panel-compact",
                            self.nav.anchors.clone(),
                        ))
                    })
                    .child(compact_label)
                    .on_click(move |_, _, cx| {
                        let _ = owner_compact.update(cx, |this, cx| {
                            let next = !this.perf.unit_panel_compact;
                            this.perf.unit_panel_compact = next;
                            this.prefs.set("perfUnitPanelCompact", next);
                            cx.notify();
                        });
                    }),
            );

            if is_pinned {
                let clear_unit = unit.clone();
                let owner = cx.entity().downgrade();
                let back_label = label("performance.unitPanel.backToLive");
                let back_focus = self.focus_for("unit-panel-back-to-live", cx);
                controls = controls.child(
                    Button::new("unit-panel-back-to-live")
                        .relative()
                        .track_focus(&back_focus)
                        .accessibility_label(back_label.clone())
                        .cursor_pointer()
                        .px(px(9.))
                        .py(px(4.))
                        .rounded(px(5.))
                        .border_1()
                        .border_color(color.opacity(0.45))
                        .bg(color.opacity(0.12))
                        .text_size(theme::font(11.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(p.ink)
                        .hover(move |s| s.bg(color.opacity(0.22)))
                        .when(self.options.test, |d| {
                            d.child(layout::anchor_probe(
                                "unit-panel-back-to-live",
                                self.nav.anchors.clone(),
                            ))
                        })
                        .child(back_label)
                        .on_click(move |_, _, cx| {
                            let unit = clear_unit.clone();
                            let _ = owner.update(cx, |this, cx| {
                                this.unpin_unit(&unit, cx);
                            });
                        }),
                );
            } else {
                controls = controls.child(
                    div()
                        .text_size(theme::font(11.5))
                        .text_color(p.faint)
                        .child(label("performance.unitPanel.clickHint")),
                );
            }
            controls
        };

        // Process filter input (reuses pre-created overlay input `"unitPanelFilter"`)
        let filter_box = self.overlay.inputs.get("unitPanelFilter").map(|input| {
            let placeholder = label("performance.unitPanel.filterPlaceholder");
            let focused = input.read(cx).focus_handle(cx).is_focused(window);
            let empty = input.read(cx).value().is_empty();
            div()
                .relative()
                .w(px(220.))
                .h(px(28.))
                .flex()
                .items_center()
                .rounded(px(5.))
                .border_1()
                .border_color(if focused { p.accent } else { p.stroke })
                .bg(if focused {
                    p.layer_strong
                } else {
                    p.control_face
                })
                .when(empty, |d| {
                    d.child(widgets::placeholder(
                        placeholder.clone().into(),
                        px(28.),
                        px(8.),
                        &p,
                    ))
                })
                .child(
                    widgets::input(input)
                        .appearance(false)
                        .cleanable(true)
                        .h_full()
                        .pl(px(7.))
                        .gap(px(6.))
                        .text_size(theme::font(12.))
                        .aria_label(placeholder)
                        .prefix(
                            icon("SearchIcon", if empty { p.muted } else { p.accent })
                                .size(px(13.)),
                        ),
                )
        });

        let header = div()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(px(8.))
            .pb(px(10.))
            .border_b_1()
            .border_color(p.stroke)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .min_w_0()
                    .child(div().size(px(8.)).rounded_full().flex_shrink_0().bg(color))
                    .child(
                        div()
                            .text_size(theme::font(13.))
                            .font_weight(theme::LABEL_WEIGHT)
                            .truncate()
                            .child(title),
                    )
                    .child(
                        div()
                            .text_size(theme::font(12.))
                            .text_color(p.faint)
                            .font_features(theme::tabular())
                            .child(count_text),
                    ),
            )
            .child(header_controls);

        let scope_note = match unit {
            PerformanceUnit::Disk(_) => Some("components.taskbar.detail.allDiskRates"),
            PerformanceUnit::Network(_) => Some("components.taskbar.detail.allNetworkRates"),
            PerformanceUnit::GpuMemory(_) => Some("performance.unitPanel.allGpuMemory"),
            _ => None,
        };

        let toolbar = (scope_note.is_some() || filter_box.is_some()).then(|| {
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(px(8.))
                .pt(px(8.))
                .pb(px(4.))
                .child(
                    div()
                        .text_size(theme::font(11.5))
                        .text_color(p.muted)
                        .when_some(scope_note, |d, key| d.child(label(key))),
                )
                .children(filter_box)
        });

        let body = if apps.is_empty() {
            let empty_text = if unknown {
                match device_kind {
                    CardDevice::Network => label("components.taskbar.detail.networkUnavailable"),
                    CardDevice::Npu => label("components.taskbar.detail.npuUnavailable"),
                    _ => self.missing_disk_hint(false),
                }
            } else {
                tr!("performance.unitPanel.empty", unit = unit_label.as_str())
            };
            div()
                .py(px(16.))
                .text_center()
                .text_size(theme::font(12.5))
                .text_color(p.faint)
                .child(empty_text)
        } else if filtered_apps.is_empty() {
            div()
                .py(px(16.))
                .text_center()
                .text_size(theme::font(12.5))
                .text_color(p.faint)
                .child(tr!(
                    "performance.unitPanel.noMatches",
                    query = query_trimmed
                ))
        } else {
            let snapshot = self.snapshot.as_deref();
            let mut list = div().flex().flex_col();
            for (row_idx, app) in filtered_apps.iter().enumerate() {
                let sample_members = active_sample
                    .and_then(|s| s.member_identities.get(&app.key))
                    .map(Vec::as_slice);
                let row = self.unit_panel_row(
                    row_idx,
                    app,
                    sample_members,
                    device_kind,
                    by_memory,
                    color,
                    bits,
                    scale,
                    compact,
                    snapshot,
                    cx,
                );
                list = list.child(row);
            }
            if query_trimmed.is_empty()
                && let Some(rest) = rest
            {
                let [first, second] =
                    format_unit_figures(device_kind, by_memory, rest.figures, bits);
                let figures = if device_kind.pair() {
                    format!("{first} / {second}")
                } else {
                    first
                };
                list = list.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(12.))
                        .pt(px(if compact { 5. } else { 8. }))
                        .px(px(6.))
                        .border_t_1()
                        .border_color(p.stroke)
                        .text_size(theme::font(12.))
                        .text_color(p.faint)
                        .child(theme::counted(
                            "components.taskbar.detail.rest",
                            rest.count as u64,
                            &[],
                        ))
                        .child(div().font_features(theme::tabular()).child(figures)),
                );
            }
            list
        };

        div()
            .relative()
            .mt(px(18.))
            .flex_shrink_0()
            .when(self.options.test, |d| {
                d.child(layout::anchor_probe(
                    "unit-panel-card",
                    self.nav.anchors.clone(),
                ))
            })
            .child(
                self.card_frame(false)
                    .flex()
                    .flex_col()
                    .child(header)
                    .children(toolbar)
                    .child(body),
            )
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn unit_panel_row(
        &self,
        row_idx: usize,
        app: &AttributedApp,
        sample_members: Option<&[(u32, argus_core::ProcessBirthMs)]>,
        device_kind: CardDevice,
        by_memory: bool,
        color: Hsla,
        bits: bool,
        scale: f32,
        compact: bool,
        snapshot: Option<&argus_core::Snapshot>,
        cx: &Context<Self>,
    ) -> AnyElement {
        let p = self.nav.palette;
        let live = snapshot.map(|s| live_app_state(s, app, sample_members));
        let status = live
            .as_ref()
            .map_or(LiveAppStatus::Exited, |state| state.status);
        let is_exited = status == LiveAppStatus::Exited;
        let is_suspended = status == LiveAppStatus::Suspended;
        let inspect_target = live.as_ref().and_then(|s| s.inspect_target);
        let can_end = live.as_ref().is_some_and(|s| s.can_end);
        let can_suspend = live.as_ref().is_some_and(|s| s.can_suspend);
        let can_resume = live.as_ref().is_some_and(|s| s.can_resume);

        let picture = self.source_picture(&app.icon_source, 16. * scale, app.count > 1);
        let proc_icon: AnyElement = match picture.id.and_then(|id| self.process_image(id)) {
            Some(img) => gpui_kit::gpui::img(img)
                .size(px(16.))
                .flex_shrink_0()
                .into_any_element(),
            None => icon(picture.glyph.unwrap_or("AppsIcon"), p.muted)
                .size(px(16.))
                .flex_shrink_0()
                .into_any_element(),
        };

        let [first, second] = format_unit_figures(device_kind, by_memory, app.figures, bits);
        let value_text = if device_kind.pair() {
            format!("{first} / {second}")
        } else {
            first
        };

        let bar_pct = (app.share.clamp(0., 1.) as f32).max(0.04);
        let bar_color = if is_exited { p.faint } else { color };

        let pid = app.pid;
        let app_name = app.name.clone();
        let app_name_suspend = app.name.clone();
        let app_name_resume = app.name.clone();

        let running_payload = live
            .as_ref()
            .filter(|_| can_suspend)
            .map(|s| json!(s.running_members));
        let suspended_payload = live
            .as_ref()
            .filter(|_| can_resume)
            .map(|s| json!(s.suspended_members));
        let end_payload = live.as_ref().filter(|_| can_end).map(|s| json!(s.members));

        let row_border = row_idx > 0;
        let test = self.options.test;
        let anchors = self.nav.anchors.clone();

        let action_btn = |id: String,
                          focus_key: String,
                          glyph: &'static str,
                          text: String,
                          aria: String,
                          enabled: bool,
                          danger: bool,
                          anchor: Option<String>| {
            let text_color = if !enabled {
                p.faint
            } else if danger {
                p.danger
            } else {
                p.ink
            };
            let border_color = if danger && enabled {
                p.danger.opacity(0.35)
            } else {
                p.stroke
            };
            let bg_color = if danger && enabled {
                p.danger.opacity(0.10)
            } else {
                gpui_kit::gpui::transparent_black()
            };
            let hover_bg = if danger && enabled {
                p.danger.opacity(0.20)
            } else {
                p.hover
            };
            let tip = text.clone();
            let focus = enabled.then(|| self.focus_for(&focus_key, cx));
            Button::new(SharedString::from(id))
                .relative()
                .accessibility_label(aria)
                .when_some(focus, |b, handle| b.track_focus(&handle))
                .when(enabled, |d| d.cursor_pointer())
                .when(!enabled, |d| d.opacity(0.45))
                .flex()
                .items_center()
                .gap(px(4.))
                .px(px(if compact { 5. } else { 7. }))
                .py(px(3.))
                .rounded(px(5.))
                .border_1()
                .border_color(border_color)
                .bg(bg_color)
                .text_size(theme::font(11.5))
                .text_color(text_color)
                .whitespace_nowrap()
                .when(enabled, |d| d.hover(move |s| s.bg(hover_bg)))
                .when(compact, |d| {
                    d.tooltip(move |window, cx| widgets::tooltip(tip.clone(), window, cx))
                })
                .when(test, |d| {
                    d.when_some(anchor, |d, name| {
                        d.child(layout::anchor_probe(name, anchors.clone()))
                    })
                })
                .child(icon(glyph, text_color).size(px(12.)).flex_shrink_0())
                .when(!compact, |d| d.child(text))
        };

        let owner_inspect = cx.entity().downgrade();
        let inspect_btn = action_btn(
            format!("unit-app-inspect-{row_idx}-{pid}"),
            format!("unit-panel-row-{row_idx}-inspect"),
            "ExternalLinkIcon",
            label("performance.unitPanel.inspect"),
            tr!(
                "performance.unitPanel.inspectAria",
                name = app.name.as_str()
            ),
            inspect_target.is_some(),
            false,
            Some(format!("unit-app-inspect-{row_idx}")),
        )
        .when_some(inspect_target, |btn, (target_pid, target_create_time)| {
            btn.on_click(move |_, window, cx| {
                let _ = owner_inspect.update(cx, |this, cx| {
                    this.reveal_process_payload(
                        json!({"pid": target_pid, "createTime": target_create_time}),
                        window,
                        cx,
                    );
                });
            })
        });

        let suspend_or_resume_btn = if can_resume && !can_suspend {
            let owner = cx.entity().downgrade();
            let payload = suspended_payload;
            let name = app_name_resume;
            action_btn(
                format!("unit-app-resume-{row_idx}-{pid}"),
                format!("unit-panel-row-{row_idx}-suspend"),
                "PlayIcon",
                label("performance.unitPanel.resume"),
                tr!("performance.unitPanel.resumeAria", name = app.name.as_str()),
                true,
                false,
                None,
            )
            .on_click(move |_, window, cx| {
                let Some(members) = payload.clone() else {
                    return;
                };
                let name = name.clone();
                let _ = owner.update(cx, |this, cx| {
                    this.act(
                        FrontendAction::Dialog(
                            "suspend".into(),
                            json!({"members": members, "name": name, "on": false}),
                        ),
                        window,
                        cx,
                    );
                });
            })
        } else {
            let owner = cx.entity().downgrade();
            let payload = running_payload;
            let name = app_name_suspend;
            action_btn(
                format!("unit-app-suspend-{row_idx}-{pid}"),
                format!("unit-panel-row-{row_idx}-suspend"),
                "PauseIcon",
                label("performance.unitPanel.suspend"),
                tr!(
                    "performance.unitPanel.suspendAria",
                    name = app.name.as_str()
                ),
                can_suspend,
                false,
                None,
            )
            .when(can_suspend, |btn| {
                btn.on_click(move |_, window, cx| {
                    let Some(members) = payload.clone() else {
                        return;
                    };
                    let name = name.clone();
                    let _ = owner.update(cx, |this, cx| {
                        this.act(
                            FrontendAction::Dialog(
                                "suspend".into(),
                                json!({"members": members, "name": name, "on": true}),
                            ),
                            window,
                            cx,
                        );
                    });
                })
            })
        };

        let owner_stop = cx.entity().downgrade();
        let stop_btn = action_btn(
            format!("unit-app-stop-{row_idx}-{pid}"),
            format!("unit-panel-row-{row_idx}-stop"),
            "StopIcon",
            label("performance.unitPanel.stop"),
            tr!("performance.unitPanel.stopAria", name = app.name.as_str()),
            can_end,
            true,
            None,
        )
        .when(can_end, |btn| {
            btn.on_click(move |_, window, cx| {
                let Some(members) = end_payload.clone() else {
                    return;
                };
                let name = app_name.clone();
                let _ = owner_stop.update(cx, |this, cx| {
                    this.act(
                        FrontendAction::Dialog(
                            "end".into(),
                            json!({"members": members, "name": name}),
                        ),
                        window,
                        cx,
                    );
                });
            })
        });

        div()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(px(if compact { 8. } else { 10. }))
            .py(px(if compact { 4. } else { 8. }))
            .px(px(6.))
            .when(row_border, |d| d.border_t_1().border_color(p.stroke))
            .hover(move |s| s.bg(p.hover))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(if compact { 8. } else { 10. }))
                    .flex_1()
                    .min_w(px(180.))
                    .child(proc_icon)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .gap(px(4.))
                            .child(
                                div()
                                    .flex()
                                    .items_baseline()
                                    .gap(px(6.))
                                    .min_w_0()
                                    .child(
                                        div()
                                            .truncate()
                                            .text_size(theme::font(if compact {
                                                12.
                                            } else {
                                                12.5
                                            }))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(if is_exited { p.faint } else { p.ink })
                                            .child(app.name.clone()),
                                    )
                                    .when(app.count > 1, |d| {
                                        d.child(
                                            div()
                                                .flex_shrink_0()
                                                .text_size(theme::font(11.5))
                                                .text_color(p.faint)
                                                .font_features(theme::tabular())
                                                .child(format!("×{}", app.count)),
                                        )
                                    })
                                    .when_some(app.engine.clone(), |d, engine| {
                                        d.child(
                                            div()
                                                .truncate()
                                                .text_size(theme::font(11.5))
                                                .text_color(p.faint)
                                                .child(engine),
                                        )
                                    })
                                    .child(
                                        left_to_right(
                                            div()
                                                .text_size(theme::font(11.5))
                                                .text_color(p.faint)
                                                .font_features(theme::tabular())
                                                .child(tr!(
                                                    "performance.unitPanel.pid",
                                                    pid = app.pid
                                                )),
                                        )
                                        .flex_shrink_0(),
                                    )
                                    .when(is_exited, |d| {
                                        d.child(
                                            div()
                                                .flex_shrink_0()
                                                .text_size(theme::font(11.5))
                                                .text_color(p.heat)
                                                .child(label("performance.unitPanel.exited")),
                                        )
                                    })
                                    .when(!is_exited && is_suspended, |d| {
                                        d.child(
                                            div()
                                                .flex_shrink_0()
                                                .text_size(theme::font(11.5))
                                                .text_color(p.accent)
                                                .child(label("performance.unitPanel.suspended")),
                                        )
                                    }),
                            )
                            .when(!compact, |d| {
                                d.child(
                                    div()
                                        .w_full()
                                        .max_w(px(260.))
                                        .h(px(4.))
                                        .rounded_full()
                                        .bg(p.stroke)
                                        .overflow_hidden()
                                        .child(
                                            div()
                                                .h_full()
                                                .rounded_full()
                                                .w(relative(bar_pct))
                                                .bg(bar_color),
                                        ),
                                )
                            }),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(if compact { 6. } else { 10. }))
                    .flex_shrink_0()
                    .child(
                        left_to_right(
                            div()
                                .text_size(theme::font(if compact { 12. } else { 12.5 }))
                                .font_weight(FontWeight::SEMIBOLD)
                                .font_features(theme::tabular())
                                .whitespace_nowrap()
                                .text_color(if is_exited { p.faint } else { p.ink })
                                .child(value_text),
                        )
                        .min_w(px(if compact { 64. } else { 80. }))
                        .justify_end(),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(4.))
                            .child(inspect_btn)
                            .child(suspend_or_resume_btn)
                            .child(stop_btn),
                    ),
            )
            .into_any_element()
    }
}
