//! Per-unit process attribution panel for the Performance page.
//!
//! Displays the top applications using the selected hardware unit (either live
//! or pinned at a clicked historical timestamp) with direct Inspect,
//! Suspend/Resume, and Stop actions reusing Argus's existing process dialogs
//! and safety rules.

use super::super::super::*;
use super::rail_view::{Device, selected_device};
use argus_view_logic::reading_card::{App as AttributedApp, Device as CardDevice};
use argus_view_logic::unit_history::{LiveAppStatus, PerformanceUnit, UnitSample, live_app_state};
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
    /// Returns the active [`PerformanceUnit`] for the given rail `device`, if supported.
    pub(super) fn performance_unit_for(&self, device: &Device) -> Option<PerformanceUnit> {
        match device.kind {
            "cpu" => Some(PerformanceUnit::Cpu),
            "memory" => Some(PerformanceUnit::Memory),
            "disk" => Some(PerformanceUnit::Disk(device.stable.clone())),
            "network" => Some(PerformanceUnit::Network(device.stable.clone())),
            "gpu" => {
                if self
                    .perf
                    .gpu_unit_memory
                    .get(&device.stable)
                    .copied()
                    .unwrap_or(false)
                {
                    Some(PerformanceUnit::GpuMemory(device.stable.clone()))
                } else {
                    Some(PerformanceUnit::GpuCompute(device.stable.clone()))
                }
            }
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

    /// Pins `unit` to the nearest buffered attribution sample for `target_ms`.
    pub(super) fn pin_chart_time(
        &mut self,
        unit: PerformanceUnit,
        target_ms: f64,
        cx: &mut Context<Self>,
    ) {
        if let PerformanceUnit::GpuCompute(ref key) = unit {
            self.perf.gpu_unit_memory.insert(key.clone(), false);
        } else if let PerformanceUnit::GpuMemory(ref key) = unit {
            self.perf.gpu_unit_memory.insert(key.clone(), true);
        }
        if let Some(sample) = self.perf.unit_history.nearest(&unit, target_ms) {
            self.perf.pinned_samples.insert(unit, sample);
        }
        cx.notify();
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

    /// Attaches pinned cursor, selection highlight, and click-to-pin handler to `look`.
    pub(super) fn unit_chart_look(
        &self,
        unit: PerformanceUnit,
        look: Look,
        selected: bool,
        cx: &Context<Self>,
    ) -> Look {
        let pinned_at = self
            .perf
            .pinned_samples
            .get(&unit)
            .map(|s| s.timestamp as f64);
        let owner = cx.entity().downgrade();
        let click_unit = unit;
        look.pinned_at(pinned_at)
            .selected(selected)
            .on_click_time(move |at_ms, _, cx| {
                let unit = click_unit.clone();
                let _ = owner.update(cx, |this, cx| {
                    this.pin_chart_time(unit, at_ms, cx);
                });
            })
    }

    /// Renders the per-unit process attribution card below a Performance device's stats.
    pub(super) fn unit_process_panel(
        &self,
        unit: PerformanceUnit,
        unit_label: String,
        color: Hsla,
        gpu_toggle: Option<(String, bool)>,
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

        let count_text = format!("· {}", apps.len());

        let header_controls = {
            let mut controls = div().flex().flex_wrap().items_center().gap(px(8.));
            if let Some((gpu_key, is_mem)) = gpu_toggle {
                let compute_key = gpu_key.clone();
                let mem_key = gpu_key;
                let owner_c = cx.entity().downgrade();
                let owner_m = cx.entity().downgrade();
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
                            div()
                                .id("unit-panel-gpu-compute")
                                .role(Role::Button)
                                .cursor_pointer()
                                .px(px(8.))
                                .py(px(3.))
                                .rounded(px(4.))
                                .when(!is_mem, |d| d.bg(p.hover).text_color(p.ink))
                                .when(is_mem, |d| d.text_color(p.muted))
                                .hover(move |s| s.bg(p.hover).text_color(p.ink))
                                .child(label("performance.unitPanel.gpuCompute"))
                                .on_click(move |_, _, cx| {
                                    let key = compute_key.clone();
                                    let _ = owner_c.update(cx, |this, cx| {
                                        this.perf.gpu_unit_memory.insert(key, false);
                                        cx.notify();
                                    });
                                }),
                        )
                        .child(
                            div()
                                .id("unit-panel-gpu-memory")
                                .role(Role::Button)
                                .cursor_pointer()
                                .px(px(8.))
                                .py(px(3.))
                                .rounded(px(4.))
                                .when(is_mem, |d| d.bg(p.hover).text_color(p.ink))
                                .when(!is_mem, |d| d.text_color(p.muted))
                                .hover(move |s| s.bg(p.hover).text_color(p.ink))
                                .child(label("performance.unitPanel.gpuMemory"))
                                .on_click(move |_, _, cx| {
                                    let key = mem_key.clone();
                                    let _ = owner_m.update(cx, |this, cx| {
                                        this.perf.gpu_unit_memory.insert(key, true);
                                        cx.notify();
                                    });
                                }),
                        ),
                );
            }
            if is_pinned {
                let clear_unit = unit.clone();
                let owner = cx.entity().downgrade();
                controls = controls.child(
                    div()
                        .id("unit-panel-back-to-live")
                        .role(Role::Button)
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
                        .child(label("performance.unitPanel.backToLive"))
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
            _ => None,
        };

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
        } else {
            let snapshot = self.snapshot.as_deref();
            let mut list = div().flex().flex_col();
            for (row_idx, app) in apps.iter().enumerate() {
                let row = self.unit_panel_row(
                    row_idx,
                    app,
                    device_kind,
                    by_memory,
                    color,
                    bits,
                    scale,
                    snapshot,
                    cx,
                );
                list = list.child(row);
            }
            if let Some(rest) = rest {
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
                        .pt(px(8.))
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
            .mt(px(18.))
            .flex_shrink_0()
            .child(
                self.card_frame(false)
                    .flex()
                    .flex_col()
                    .child(header)
                    .when_some(scope_note, |d, key| {
                        d.child(
                            div()
                                .pt(px(8.))
                                .text_size(theme::font(11.5))
                                .text_color(p.muted)
                                .child(label(key)),
                        )
                    })
                    .child(body),
            )
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn unit_panel_row(
        &self,
        row_idx: usize,
        app: &AttributedApp,
        device_kind: CardDevice,
        by_memory: bool,
        color: Hsla,
        bits: bool,
        scale: f32,
        snapshot: Option<&argus_core::Snapshot>,
        cx: &Context<Self>,
    ) -> AnyElement {
        let p = self.nav.palette;
        let live = snapshot.map(|s| live_app_state(s, app));
        let status = live
            .as_ref()
            .map_or(LiveAppStatus::Exited, |state| state.status);
        let is_exited = status == LiveAppStatus::Exited;
        let is_suspended = status == LiveAppStatus::Suspended;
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

        let (pid, create_time) = (app.pid, app.create_time.0);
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

        let action_btn =
            |id: String, glyph: &'static str, text: String, enabled: bool, danger: bool| {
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
                div()
                    .id(SharedString::from(id))
                    .role(Role::Button)
                    .when(enabled, |d| d.cursor_pointer())
                    .when(!enabled, |d| d.opacity(0.45))
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .px(px(7.))
                    .py(px(3.))
                    .rounded(px(5.))
                    .border_1()
                    .border_color(border_color)
                    .bg(bg_color)
                    .text_size(theme::font(11.5))
                    .text_color(text_color)
                    .whitespace_nowrap()
                    .when(enabled, |d| d.hover(move |s| s.bg(hover_bg)))
                    .child(icon(glyph, text_color).size(px(12.)).flex_shrink_0())
                    .child(text)
            };

        let owner_inspect = cx.entity().downgrade();
        let inspect_btn = action_btn(
            format!("unit-app-inspect-{row_idx}-{pid}"),
            "ExternalLinkIcon",
            label("performance.unitPanel.inspect"),
            !is_exited,
            false,
        )
        .when(!is_exited, |btn| {
            btn.on_click(move |_, window, cx| {
                let _ = owner_inspect.update(cx, |this, cx| {
                    this.reveal_process_payload(
                        json!({"pid": pid, "createTime": create_time}),
                        window,
                        cx,
                    );
                });
            })
        });

        let suspend_or_resume_btn = if can_resume && !can_suspend {
            let owner = cx.entity().downgrade();
            let payload = suspended_payload.clone();
            let name = app_name_resume;
            action_btn(
                format!("unit-app-resume-{row_idx}-{pid}"),
                "PlayIcon",
                label("performance.unitPanel.resume"),
                true,
                false,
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
                "PauseIcon",
                label("performance.unitPanel.suspend"),
                can_suspend,
                false,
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
            "StopIcon",
            label("performance.unitPanel.stop"),
            can_end,
            true,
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
            .gap(px(10.))
            .py(px(8.))
            .px(px(6.))
            .when(row_border, |d| d.border_t_1().border_color(p.stroke))
            .hover(move |s| s.bg(p.hover))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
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
                                            .text_size(theme::font(12.5))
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
                                        div()
                                            .flex_shrink_0()
                                            .text_size(theme::font(11.5))
                                            .text_color(p.faint)
                                            .font_features(theme::tabular())
                                            .child(tr!("performance.unitPanel.pid", pid = app.pid)),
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
                            .child(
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
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .flex_shrink_0()
                    .child(
                        div()
                            .min_w(px(80.))
                            .text_right()
                            .text_size(theme::font(12.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .font_features(theme::tabular())
                            .whitespace_nowrap()
                            .text_color(if is_exited { p.faint } else { p.ink })
                            .child(value_text),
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
