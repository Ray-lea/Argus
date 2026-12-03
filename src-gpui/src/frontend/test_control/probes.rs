//! Test controls that report or pin down what a measurement needs: what the
//! sampler did, where the vitals are, the open menu, the process columns,
//! and the chart layer's clock and groups.
use super::*;

impl Desktop {
    /// The reports and the settings of a measurement that leave the control
    /// to go on to its other keys.
    pub(super) fn control_probes(
        &mut self,
        control: &Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        #[cfg(debug_assertions)]
        if let Some(delay) = control["delayProcessQuery"].as_u64() {
            argus_core::process::testing::delay_next_counter_reply(delay);
        }
        if let Some(label) = control["inspectProcessSampling"].as_str() {
            #[cfg(debug_assertions)]
            let delayed = argus_core::process::testing::counter_reply_delayed();
            #[cfg(not(debug_assertions))]
            let delayed = false;
            let requested: Vec<u32> = values(&control["pids"])
                .iter()
                .filter_map(|v| v.as_u64().and_then(|n| u32::try_from(n).ok()))
                .collect();
            let processes = self
                .snapshot
                .as_deref()
                .map(|s| s.processes.as_slice())
                .unwrap_or_default();
            let selected: Vec<_> = self
                .snapshot
                .as_ref()
                .map(|snap| {
                    snap.processes
                        .iter()
                        .enumerate()
                        .filter(|(_, p)| requested.contains(&p.pid))
                        .map(|(idx, p)| {
                            let row = model::Row::process_row(Arc::clone(snap), idx as u32, 0);
                            json!({
                                "pid": p.pid,
                                "created": p.create_time,
                                "key": model::identity(p),
                                "sequence": p.sequence_number,
                                "pending": p.counters_pending,
                                "reused": p.sample_reused,
                                "cpu": row.metric(columns::ProcessColumn::Cpu),
                                "memory": row.metric(columns::ProcessColumn::Mem),
                            })
                        })
                        .collect()
                })
                .unwrap_or_default();
            println!(
                "{}",
                json!({
                    "event": "process-sampling",
                    "label": label,
                    "seq": self.sequence,
                    "timestamp": self.snapshot.as_deref().map(|s| s.timestamp),
                    "delayed": delayed,
                    "delaySupported": cfg!(debug_assertions),
                    "cpuPoints": self.charts.timeline.points(&model::SeriesKey::SystemCpu).map_or(0, |p| p.len()),
                    "selected": self.process.selected.get(&Page::Processes),
                    "count": processes.len(),
                    "roster": processes.iter().filter(|p| p.listed_by_roster).count(),
                    "reused": processes.iter().filter(|p| p.sample_reused).count(),
                    "pending": processes.iter().filter(|p| p.counters_pending).count(),
                    "targets": selected,
                })
            );
        }
        if let Some(label) = control["inspectVitals"].as_str() {
            let bounds = self
                .nav
                .anchors
                .borrow()
                .iter()
                .filter(|(key, _)| key.starts_with("vital-"))
                .map(|(key, b)| {
                    (
                        key.to_string(),
                        json!([
                            f32::from(b.left()),
                            f32::from(b.top()),
                            f32::from(b.size.width),
                            f32::from(b.size.height)
                        ]),
                    )
                })
                .collect::<serde_json::Map<_, _>>();
            println!(
                "{}",
                json!({"event":"ui-vitals","label":label,"bounds":bounds})
            );
        }
        if control["testTrayUpdate"].as_bool() == Some(true)
            && crate::shell::test_tray_delay().is_some()
        {
            crate::shell::set_tray_update(&self.host, Some("test"));
        }
        if let Some(label) = control["inspectMenu"].as_str() {
            println!(
                "{}",
                json!({"event":"ui-menu","label":label,"state":self.menu_state(window),
                    "window":{"active":window.is_window_active()}})
            );
        }
        if let Some(label) = control["inspectColumns"].as_str() {
            println!(
                "{}",
                json!({"event":"ui-process-columns","label":label,"state":self.process_columns_diagnostics(cx)})
            );
        }
        if self.options.fixture.is_some()
            && let Some(value) = control["columnSearch"].as_str()
            && let Some(input) = self.overlay.forms.get("columnsSearch").cloned()
        {
            input.update(cx, |state, cx| {
                state.replace_all(value.to_owned(), window, cx)
            });
        }
        if let Some(groups) = control["freezeChartGroups"].as_array()
            && let Some(layer) = self.charts.layer.clone()
        {
            layer.update(cx, |layer, _| {
                layer.frozen_groups = groups
                    .iter()
                    .filter_map(|group| group.as_str().map(str::to_owned))
                    .collect();
            });
            window.refresh();
        }
    }

    /// `chartTime`, `fullPaint` and `exit`, each of which ends the control:
    /// true when one of them did.
    pub(super) fn control_endings(&mut self, control: &Value, window: &mut Window) -> bool {
        if self.options.fixture.is_some()
            && let Some(time) = control["chartTime"]
                .as_f64()
                .filter(|time| time.is_finite())
        {
            self.charts.clock.borrow_mut().pause_at(time);
            if let Some(layer) = self.charts.layer.clone() {
                window.on_next_frame(move |window, cx| {
                    layer.update(cx, |layer, cx| {
                        let before = layer.fast_frames;
                        layer.advance(window, cx);
                        println!(
                            "{}",
                            json!({"event":"ui-chart-step","retained":layer.fast_frames>before})
                        );
                    });
                });
            }
            return true;
        }
        if self.options.fixture.is_some() && control["fullPaint"].as_bool() == Some(true) {
            window.invalidate_render_cache();
            return true;
        }
        if control["exit"].as_bool() == Some(true) {
            self.host.exit(0);
            return true;
        }
        false
    }
}
