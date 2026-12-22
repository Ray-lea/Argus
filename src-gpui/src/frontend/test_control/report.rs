//! The `inspectLayout` report: what the interface shows and where, as the
//! step files check it.
use super::*;

impl Desktop {
    /// Prints the layout report for `inspectLayout`.
    pub(super) fn inspect_layout(
        &mut self,
        control: &Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(label) = control["inspectLayout"].as_str() {
            if std::env::var_os("ARGUS_GPUI_VIEW_TRACE").is_some() {
                use gpui_kit::gpui::profiler::{self, FrameEvent, FrameTimingCollector};
                let collector = self.frame_trace.get_or_insert_with(|| {
                    profiler::set_trace_enabled(true);
                    FrameTimingCollector::new()
                });
                let mut draws = collector
                    .collect_unseen()
                    .into_iter()
                    .filter_map(|event| match event {
                        FrameEvent::Draw(frame) => Some(frame),
                        _ => None,
                    })
                    .collect::<Vec<_>>();
                draws.sort_by_key(|frame| std::cmp::Reverse(frame.draw_duration()));
                println!(
                    "{}",
                    json!({"event":"ui-draw-phases","label":label,"draws":draws.len(),"slowest":draws.iter().take(12).map(|frame|json!({"totalUs":frame.draw_duration().as_micros(),"requestUs":frame.phases.request_layout.as_micros(),"prepaintUs":frame.phases.prepaint.as_micros(),"paintUs":frame.phases.paint.as_micros(),"invalidations":frame.invalidations})).collect::<Vec<_>>()})
                );
                use profiler::journal::{ForegroundEvent, ForegroundJournalEntry};
                let journal = self
                    .view_trace
                    .get_or_insert_with(|| cx.foreground_journal().collector());
                let mut views = journal
                    .collect_unseen()
                    .entries
                    .into_iter()
                    .filter_map(|entry| match entry {
                        ForegroundJournalEntry::Event(ForegroundEvent::View(view)) => Some(view),
                        _ => None,
                    })
                    .collect::<Vec<_>>();
                views.sort_by_key(|view| std::cmp::Reverse(view.self_duration));
                println!(
                    "{}",
                    json!({"event":"ui-view-phases","label":label,"slowest":views.iter().take(16).map(|view|json!({"name":view.name,"phase":view.phase.as_str(),"selfUs":view.self_duration.as_micros(),"elapsedUs":view.end.duration_since(view.start).as_micros()})).collect::<Vec<_>>()})
                );
            }
            println!(
                "{}",
                json!({
                    "event": "ui-conditions",
                    "label": label,
                    "processes": self.snapshot.as_deref().map_or(0, |s| s.system.process_count),
                    "intervalMs": self.interval,
                    "dpiScale": window.scale_factor(),
                    "gpus": self.snapshot.as_deref().map(|s| {
                        s.hardware.gpus.iter().map(|gpu| json!({
                            "id": gpu.info.id,
                            "clockMhz": gpu.clock_mhz,
                            "clockMaxMhz": gpu.clock_max_mhz,
                            "boardPowerWatts": gpu.board_power,
                        })).collect::<Vec<_>>()
                    }).unwrap_or_default(),
                })
            );
            let fast_frames = self
                .charts
                .layer
                .as_ref()
                .map_or(0, |layer| layer.read(cx).fast_frames);
            println!(
                "{}",
                json!({"event":"ui-retained-frames","label":label,"fastFrames":fast_frames})
            );
            if let Some(layer) = &self.charts.layer {
                println!(
                    "{}",
                    json!({"event":"ui-chart-states","label":label,"charts":layer.read(cx).diagnostics(window)})
                );
            }
            println!(
                "{}",
                json!({"event":"ui-work","label":label,"serializeUs":self.work.serialize_us,"backgroundGroupUs":self.work.background_group_us,"timelineUs":self.work.timeline_us,"rowsUs":self.work.rows_us,"rowsMaxUs":self.work.rows_max_us,"rowBuilds":self.work.row_builds})
            );
            let (builds, micros, peak_bytes) = charts::raster_metrics();
            println!(
                "{}",
                json!({"event":"ui-chart-work","label":label,"rasterBuilds":builds,"rasterMicros":micros,"peakRasterBuildBytes":peak_bytes,"memory":charts::memory_snapshot(cx)})
            );
            self.inspect_memory(label, cx);
            let frames = window.frame_duration_snapshot();
            let controls = window.window_control_regions();
            let control_matches = |area| {
                controls
                    .iter()
                    .find(|(kind, _)| *kind == area)
                    .is_some_and(|(_, bounds)| {
                        window.window_control_area_at(bounds.center()) == Some(area)
                    })
            };
            let drag_points = controls
                .iter()
                .filter(|(area, _)| *area == WindowControlArea::Drag)
                .map(|(_, bounds)| {
                    (0..(f32::from(bounds.size.width) / 8.) as usize)
                        .filter(|index| {
                            window.window_control_area_at(point(
                                bounds.left() + px(*index as f32 * 8.),
                                bounds.center().y,
                            )) == Some(WindowControlArea::Drag)
                        })
                        .count()
                })
                .sum::<usize>();
            // The search box (on pages that have one, when the title row has
            // room for it) and the page bar's end controls take the pointer;
            // the bar's stretch drags the window.
            let bar = *self.nav.bar_regions.borrow();
            let search = self.nav.toolbar_regions.borrow()[1];
            let actions_are_client = (!self.has_search()
                || search.size.width <= px(0.)
                || window.window_control_area_at(search.center()).is_none())
                && window.window_control_area_at(bar[0].center()).is_none();
            let stretch_drags =
                window.window_control_area_at(bar[2].center()) == Some(WindowControlArea::Drag);
            // Keeping on top is the client's own button; the title row's
            // height under the caption buttons drags the window.
            let keep_on_top_is_client = self
                .nav
                .anchors
                .borrow()
                .get(caption::KEEP_ON_TOP_BUTTON)
                .is_some_and(|bounds| window.window_control_area_at(bounds.center()).is_none());
            let under_captions_drags = window.window_control_area_at(point(
                window.viewport_size().width - px(8.),
                theme::dimension("toolbarHeight") - px(4.),
            )) == Some(WindowControlArea::Drag);
            println!(
                "{}",
                json!({"event":"ui-caption","label":label,"registered":controls.len(),"dragPoints":drag_points,"actionsAreClient":actions_are_client,"stretchDrags":stretch_drags,
                "keepOnTopIsClient":keep_on_top_is_client,"underCaptionsDrags":under_captions_drags,
                "minimize":control_matches(WindowControlArea::Min),"maximize":control_matches(WindowControlArea::Max),"close":control_matches(WindowControlArea::Close)})
            );
            println!(
                "{}",
                json!({"event":"ui-frame-duration","label":label,
                "drawP50Ms":frames.draw_duration_histogram.value_at_quantile(0.5) as f64/1e6,
                "drawP95Ms":frames.draw_duration_histogram.value_at_quantile(0.95) as f64/1e6,
                "drawP99Ms":frames.draw_duration_histogram.value_at_quantile(0.99) as f64/1e6,
                "drawMaxMs":frames.draw_duration_histogram.max() as f64/1e6})
            );
            let temperature = self
                .charts
                .timeline
                .points(&model::SeriesKey::CpuTemperature)
                .unwrap_or_default();
            let about_max = f32::from(self.nav.about_scroll.max_offset().y);
            let about_offset = f32::from(self.nav.about_scroll.offset().y).abs();
            let native_window = self.host.get_window("main").and_then(|native| {
                use windows::Win32::{Foundation::RECT, UI::WindowsAndMessaging::*};
                let hwnd = native.hwnd().ok()?;
                let mut client = RECT::default();
                unsafe { GetClientRect(hwnd, &mut client) }.ok()?;
                let viewport = window
                    .viewport_size()
                    .map(|length| length * window.scale_factor());
                Some(json!({
                    "visible": unsafe { IsWindowVisible(hwnd).as_bool() },
                    "maximized": unsafe { IsZoomed(hwnd).as_bool() },
                    "topmost": unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) } as u32 & WS_EX_TOPMOST.0 != 0,
                    "width": client.right, "height": client.bottom,
                    "viewportMatchesClient": (f32::from(viewport.width) - client.right as f32).abs() < 1.
                        && (f32::from(viewport.height) - client.bottom as f32).abs() < 1.
                }))
            });
            let mut layout = json!({"event":"ui-layout","label":label,"page":self.nav.page,"device":self.perf.device,
                "vitals":self.vitals_band_state(window.scale_factor()),
                "visibility":{"enabled":self.prefs.get::<bool>(visibility::preference(self.nav.page),false),
                    // A connection stands for the process that owns it; the
                    // other rows for the processes they hold.
                    "pids":self.process.rows.iter().filter(|row|row.section.is_none()).flat_map(|row| {
                        let owner = matches!(row.kind, model::RowKind::Connection(_) | model::RowKind::ConnectionGroup { .. })
                            .then(|| row.pid())
                            .flatten();
                        row.members().map(|p| p.pid).chain(owner)
                    }).collect::<std::collections::BTreeSet<_>>()},
                "processTree":{"view":self.process.view,"visibleRows":self.process.rows.len(),"visibleChildren":self.process.rows.iter().filter(|row|row.depth > 0).count(),"expandedParents":self.process.rows.iter().filter(|row|row.section.is_none() && row.expandable && row.expanded).count(),"searching":self.process.searching(),"titles":self.process.rows.iter().map(|row|row.title.as_str()).collect::<Vec<_>>(),"heldOrder":self.table_chrome.held_order,"selectedInView":self.selected_row_in_view(cx)},
                "selectedRow":self.process.rows.iter().find(|row|self.process.selected.get(&self.nav.page)==Some(&row.key)).map(|row|row.title.as_str()),
                "animations":{"ui":!cx.reduce_motion(),"window":crate::window_motion::enabled(),"taskManager":self.prefs.get::<bool>(crate::frontend::backend::TASK_MANAGER_FADE, false),"charts":format!("{:?}",self.charts.clock.borrow().mode)},
                "cpuTemperatureHistory":{"recentSamples":temperature.len().min(60),"recentMissing":temperature.iter().rev().take(60).filter(|(_,value)|value.is_none()).count(),"last":temperature.last().and_then(|(_,value)|*value)},
                "systemBackdrop":crate::platform::supports_backdrop(),"backgroundAlpha":theme::Palette::current(cx).background.a,
                "graphics":{"softwareRequested":gpui_kit::gpui::windows_software_rendering_requested(),
                    "software":window.gpu_specs().map(|specs| specs.is_software_emulated),
                    "requestedAdapter":match gpui_kit::gpui::windows_graphics_request() {
                        gpui_kit::gpui::WindowsGraphicsRequest::Auto => json!("auto"),
                        gpui_kit::gpui::WindowsGraphicsRequest::Software => json!("software"),
                        gpui_kit::gpui::WindowsGraphicsRequest::Adapter(target) => json!({
                            "vendorId": target.vendor_id,
                            "deviceId": target.device_id,
                            "subSysId": target.sub_sys_id,
                            "pci": target.pci,
                        }),
                    },
                    "adapter":window.windows_graphics_adapter().map(|target| json!({
                        "vendorId": target.vendor_id,
                        "deviceId": target.device_id,
                        "subSysId": target.sub_sys_id,
                        "pci": target.pci,
                    }))},
                "userGroups":{"mode":self.user_grouping().key(),"grouped":self.user_groups().is_some(),
                    "users":model::UserGroups::new(self.snapshot.as_deref().map(|s| s.sessions.as_slice()).unwrap_or_default()).users(),
                    "headings":self.process.rows.iter().filter(|row|row.user.is_some()).map(|row|json!({"key":row.key,"title":row.title,"count":row.entry_count(),"expanded":row.expanded})).collect::<Vec<_>>()},
                "dialog":self.dialog_test_state(),
                "tray":self.tray_test_state(cx),
                "monitors":self.monitors_test_state(cx),
                "toasts":self.overlay.toasts.iter().filter(|toast| toast.leaving.is_none()).map(|toast| toast.text.as_str()).collect::<Vec<_>>(),
                "diagnosticCopy":if self.options.fixture.is_some() { self.trace.diagnostic_copy.as_deref() } else { None },
                "diagnosticCopyReady":self.options.fixture.is_some() && self.trace.diagnostic_copy.is_some(),
                "skippedRequest":self.trace.skipped_request,
                "performance":self.performance_test_state(),
                "star":self.star_test_state(),
                "history":self.history_inspect(window, cx),
                "sequence":self.sequence,"timestamp":self.snapshot.as_deref().map(|s| s.timestamp),"processIcons":self.process.icons.borrow().len(),
                "allocationHeadroomBytes":crate::memory_pressure::available_memory(),
                "nativeWindow":native_window,
                "width":f32::from(window.viewport_size().width),"height":f32::from(window.viewport_size().height),"scaleFactor":window.scale_factor(),"remSize":f32::from(window.rem_size()),
                "cpuPlot":self.chart_bounds("cpu-overall-plot").map(|b|[f32::from(b.left()),f32::from(b.top()),f32::from(b.size.width),f32::from(b.size.height)]),
                "performanceScrollY":f32::from(self.perf.device_scroll.max_offset().y),
                "performanceCardHeight":self.perf.card_chrome.get().map(|chrome| f32::from(window.viewport_size().height - chrome)),
                "aboutScroll":{"max":about_max,"offset":about_offset,"canScroll":about_max > 0.5,
                    "atEnd":about_max > 0.5 && (about_offset-about_max).abs() < 0.5},
                "settingsScrollY":f32::from(self.nav.settings_rail.scroll.max_offset().y),"settingsTop":self.nav.settings_rail.scroll.top_item(),"sections":self.section_rail_state()});
            layout["tasksTimeline"] = self.tasks_timeline_inspect();
            layout["hardware"] = self.hardware_test_state();
            layout["keyboardFocus"] = json!(self.keyboard_focus_state(window, cx));
            // The details pane's saved mode, and whether it shows now: a
            // hidden one shows for a row whose details were asked for.
            layout["details"] = json!({
                "mode": self.process.details_mode.key(),
                "shown": self.details_shown(),
            });
            // The rows picked together with the selected one (`picks`).
            layout["pickedRows"] = json!(
                self.picked_rows()
                    .iter()
                    .map(|row| row.title.as_str())
                    .collect::<Vec<_>>()
            );
            // Null until the observation is told. Told that nothing is
            // observed, the lanes are listed still, with no process or state.
            let watch = self.held.process_watch.get();
            layout["watch"] = if self.held.process_watch.came() {
                json!({
                    "pid": watch.map(|watch| watch.pid),
                    "state": watch.map(|watch| watch.state.as_str()),
                    "runs": watch.map_or(0, |watch| watch.runs.len()),
                    "liveRuns": watch.map(|watch| watch.live_runs),
                    "points": watch.map_or(0, |watch| watch.points.len()),
                    "missing": watch.map_or(0, |watch| {
                        watch.points.iter().filter(|point| point.memory.is_none()).count()
                    }),
                    "lanes": self.watch_lanes_inspect(),
                })
            } else {
                Value::Null
            };
            layout["watchAction"] = json!(self.trace.watch_action);
            layout["inspector"] = self.inspector_test_state(cx);
            // What a copy put in place of the clipboard (`Desktop::copy_text`).
            layout["lastCopy"] = json!(
                self.options
                    .fixture
                    .as_ref()
                    .and(self.trace.last_copy.as_deref())
            );
            layout["tableCsv"] = json!(
                self.options
                    .fixture
                    .as_ref()
                    .and(self.trace.table_csv.as_ref())
            );
            layout["configTransfer"] = json!(
                self.options
                    .fixture
                    .as_ref()
                    .and(self.trace.config_transfer.as_ref())
            );
            layout["caption"] = json!({"keepOnTop":self.keeps_on_top(),"keepOnTopIsClient":keep_on_top_is_client,"underCaptionsDrags":under_captions_drags});
            let (level, tab_icons) = self.bar_state(window);
            let anchors = self.nav.anchors.borrow();
            let pick_left_of_more = anchors
                .get(layout::PICK_WINDOW)
                .zip(anchors.get(layout::MORE))
                .is_some_and(|(pick, more)| {
                    f32::from(pick.right()) <= f32::from(more.left()) + 0.5
                        && (f32::from(pick.top()) - f32::from(more.top())).abs() < 0.5
                });
            layout["pageBar"] = json!({
                "level": level,
                "tabIcons": tab_icons,
                "pickingWindow": self.process.picking_window,
                "pickWindowLeftOfMore": pick_left_of_more,
                "viewsLeft": anchors
                    .get("seg:process-view")
                    .filter(|_| self.nav.page == Page::Processes)
                    .map(|views| f32::from(views.left())),
            });
            layout["treemap"] = self.treemap_state(window, cx);
            let rect = |b: Bounds<Pixels>| {
                [
                    f32::from(b.left()),
                    f32::from(b.top()),
                    f32::from(b.right()),
                    f32::from(b.bottom()),
                ]
            };
            layout["pageBar"]["tabViewport"] = json!(rect(self.nav.navigation_regions.borrow()[0]));
            layout["pageBar"]["tabTargets"] = json!(
                anchors
                    .iter()
                    .filter_map(|(id, bounds)| id
                        .strip_prefix("page-nav-")
                        .filter(|page| *page != "marker")
                        .map(|page| (page.to_owned(), rect(*bounds))))
                    .collect::<std::collections::BTreeMap<_, _>>()
            );
            let viewport = self.nav.navigation_regions.borrow()[0];
            let selected = format!("page-nav-{}", self.nav.page);
            if self.navigation_at_top(window) {
                let tolerance = px(1.) / window.scale_factor();
                layout["pageBar"]["selectedTabVisible"] =
                    json!(anchors.get(selected.as_str()).is_some_and(|tab| {
                        if tab.size.width <= viewport.size.width {
                            tab.left() >= viewport.left() - tolerance
                                && tab.right() <= viewport.right() + tolerance
                        } else {
                            (tab.left() - viewport.left()).abs() <= tolerance
                        }
                    }));
            } else {
                layout["pageBar"]["sideMarker"] = json!(
                    anchors
                        .get("page-nav-marker")
                        .zip(anchors.get(selected.as_str()))
                        .map(|(marker, tab)| json!({
                            "markerY": f32::from(marker.center().y),
                            "tabY": f32::from(tab.center().y),
                            // Up to the pane's far edge: its left one right to left.
                            "fullWidth": if gpui_kit::gpui::is_right_to_left_interface() {
                                tab.left() - viewport.left()
                            } else {
                                viewport.right() - tab.right()
                            }
                            .abs()
                                * window.scale_factor()
                                < px(1.),
                            "top": f32::from(viewport.top()),
                            "bottom": f32::from(viewport.bottom()),
                        }))
                );
            }
            drop(anchors);
            println!("{layout}");
        }
    }

    fn tasks_timeline_inspect(&self) -> Value {
        let anchors = self.nav.anchors.borrow();
        let rect = |id: &str| {
            anchors.get(id).map(|bounds| {
                [
                    f32::from(bounds.left()),
                    f32::from(bounds.top()),
                    f32::from(bounds.size.width),
                    f32::from(bounds.size.height),
                ]
            })
        };
        let close = |a: f32, b: f32| (a - b).abs() <= 1.5;
        let ruler = anchors.get("task-time-ruler").copied();
        let range = anchors.get("task-range-track").copied();
        let auto_mode = anchors.get("task-range-mode-auto").copied();
        let manual_mode = anchors.get("task-range-mode-manual").copied();
        let arrange = anchors.get("task-chart-arrange").copied();
        let add_chart = anchors.get("task-chart-add").copied();
        let mode_row_aligned = auto_mode
            .zip(manual_mode)
            .zip(arrange)
            .zip(add_chart)
            .is_some_and(|(((auto, manual), arrange), add)| {
                let same_row = |a: Bounds<Pixels>, b: Bounds<Pixels>| {
                    close(f32::from(a.center().y), f32::from(b.center().y))
                };
                // Button probes cover the content box, while the select probe
                // already includes its 1 px border. Compare outer heights.
                let same_height = |a: Bounds<Pixels>, b: Bounds<Pixels>| {
                    close(
                        f32::from(a.dilate(px(1.)).size.height),
                        f32::from(b.size.height),
                    )
                };
                same_row(auto, manual)
                    && same_row(auto, arrange)
                    && same_row(auto, add)
                    && same_height(auto, add)
                    && same_height(manual, add)
                    && same_height(arrange, add)
                    && f32::from(auto.right()) < f32::from(manual.left())
                    && f32::from(manual.right()) < f32::from(arrange.left())
                    && f32::from(arrange.right()) < f32::from(add.left())
            });
        let mut tick_labels = serde_json::Map::new();
        let mut tick_labels_centered = true;
        let visible_ticks = self
            .held
            .task_overview
            .get()
            .and_then(|overview| self.timeline_window(overview))
            .map(|window| {
                window
                    .ticks()
                    .into_iter()
                    .map(|(at, _)| at)
                    .collect::<std::collections::HashSet<_>>()
            })
            .unwrap_or_default();
        for (id, label) in anchors.iter() {
            let Some(at) = id
                .strip_prefix("task-tick-label-")
                .and_then(|at| at.parse::<i64>().ok())
                .filter(|at| visible_ticks.contains(at))
            else {
                continue;
            };
            let Some(line) = anchors.get(format!("task-tick-line-{at}").as_str()) else {
                continue;
            };
            let offset = f32::from(label.center().x - line.center().x).abs();
            let half_label = f32::from(label.size.width) / 2.;
            let edge_clamped = ruler.is_some_and(|ruler| {
                f32::from(line.center().x - ruler.left()) < half_label
                    || f32::from(ruler.right() - line.center().x) < half_label
            });
            let inside_ruler = ruler.is_some_and(|ruler| {
                label.left() >= ruler.left() - px(1.) && label.right() <= ruler.right() + px(1.)
            });
            let centered = (edge_clamped || offset <= 1.5) && inside_ruler;
            tick_labels_centered &= centered;
            tick_labels.insert(
                id.to_string(),
                json!({
                    "labelCenter": label.center().x,
                    "lineCenter": line.center().x,
                    "offset": offset,
                    "edgeClamped": edge_clamped,
                    "insideRuler": inside_ruler,
                }),
            );
        }
        let visible_metrics = self
            .tasks
            .chart_prefs
            .as_ref()
            .map(|prefs| {
                prefs
                    .visible()
                    .into_iter()
                    .map(|metric| metric.key())
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let plots = visible_metrics
            .iter()
            .filter_map(|key| {
                let id = format!("task-chart-plot-{key}");
                Some(((*key).to_owned(), json!(rect(&id)?)))
            })
            .collect::<serde_json::Map<_, _>>();
        let plot_aligned = ruler.is_some()
            && plots.values().all(|value| {
                value.as_array().is_some_and(|values| {
                    let left = values[0].as_f64().unwrap_or_default() as f32;
                    let width = values[2].as_f64().unwrap_or_default() as f32;
                    ruler.is_some_and(|ruler| {
                        close(left, f32::from(ruler.left()))
                            && close(width, f32::from(ruler.size.width))
                    })
                })
            });
        let expected_x = ruler.zip(self.tasks.hover_at).and_then(|(ruler, at)| {
            let start = self.tasks.timeline_start?;
            let end = self.tasks.timeline_end?;
            let span = end.saturating_sub(start).max(1) as f32;
            let fraction = ((at.saturating_sub(start)) as f32 / span).clamp(0., 1.);
            Some(f32::from(ruler.left()) + fraction * f32::from(ruler.size.width))
        });
        let mut dots_aligned = true;
        let mut dots = serde_json::Map::new();
        for metric in &visible_metrics {
            // The machine line is always present; the second dot belongs to
            // the previously hovered task and disappears with that scope.
            let id = format!("task-chart-dot-{metric}-0");
            let Some(bounds) = anchors.get(id.as_str()) else {
                continue;
            };
            let x = f32::from(bounds.center().x);
            let aligned = expected_x.is_none_or(|expected| close(x, expected));
            dots_aligned &= aligned;
            dots.insert(id, json!({"x": x, "aligned": aligned}));
        }
        let overview = self.held.task_overview.get();
        let has_full_range = overview
            .is_some_and(|overview| overview.monitor_range.is_some() || !overview.tasks.is_empty());
        let full_range = overview
            .and_then(Desktop::full_task_window)
            .filter(|_| has_full_range);
        let endpoint = |handle_id: &str, selected_time: Option<i64>| {
            let (Some(handle), Some(range), Some(full)) =
                (anchors.get(handle_id), range, full_range)
            else {
                return false;
            };
            if selected_time.is_none() {
                return false;
            }
            let (Some(selected_start), Some(selected_end)) =
                (self.tasks.timeline_start, self.tasks.timeline_end)
            else {
                return false;
            };
            let raw_start = full.fraction_at(selected_start).clamp(0., 1.);
            let raw_end = full.fraction_at(selected_end).clamp(0., 1.);
            let start_fraction = raw_start.min(0.996);
            let end_fraction = raw_end.max(start_fraction + 0.004).min(1.);
            let fraction = if handle_id == "task-range-start-handle" {
                start_fraction
            } else {
                end_fraction
            };
            let target = f32::from(range.left()) + fraction * f32::from(range.size.width);
            close(f32::from(handle.center().x), target)
        };
        json!({
            "ruler": rect("task-time-ruler"),
            "range": rect("task-range-track"),
            "plots": plots,
            "plotAligned": plot_aligned,
            "dots": dots,
            "dotsAligned": dots_aligned,
            "startHandle": rect("task-range-start-handle"),
            "endHandle": rect("task-range-end-handle"),
            "modeControls": {
                "auto": rect("task-range-mode-auto"),
                "manual": rect("task-range-mode-manual"),
                "arrange": rect("task-chart-arrange"),
                "add": rect("task-chart-add"),
            },
            "modeRowAligned": mode_row_aligned,
            "tickLabels": tick_labels,
            "tickLabelsCentered": tick_labels_centered,
            "startAtOrigin": endpoint("task-range-start-handle", self.tasks.timeline_start),
            "endAtOrigin": endpoint("task-range-end-handle", self.tasks.timeline_end),
            "cursorAt": self.tasks.hover_at,
            "cursorFraction": self.tasks.hover_fraction,
            "cursorInRange": self.tasks.hover_in_range,
            "dragging": self.tasks.range_drag.is_some(),
            "directoryWidth": self.tasks.directory_width,
            "directoryDragging": self.tasks.directory_drag.is_some(),
            "followingLatest": self.tasks.follow_now,
            "followLatestEnabled": self.tasks.range_follow_latest.unwrap_or(true),
        })
    }

    /// What currently holds keyboard focus in the window (`inspectLayout.keyboardFocus`).
    fn keyboard_focus_state(&self, window: &Window, cx: &App) -> Option<&'static str> {
        let focused = window.focused(cx)?;
        if focused == self.process.search.read(cx).focus_handle(cx) {
            return Some("titleSearch");
        }
        for (key, name) in [
            ("settingsSearch", "settingsSearch"),
            ("componentsSearch", "componentsSearch"),
            ("historySearch", "historySearch"),
        ] {
            if self
                .overlay
                .inputs
                .get(key)
                .is_some_and(|input| input.read(cx).focus_handle(cx) == focused)
            {
                return Some(name);
            }
        }
        if focused == self.nav.focus {
            Some("page")
        } else {
            Some("other")
        }
    }
}
