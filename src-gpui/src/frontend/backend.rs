use super::*;

/// The reads the pages repeat to keep external state current (`poll_page`
/// and the like), as opposed to what an action or a control asks for.
fn polled(command: &str) -> bool {
    matches!(
        command,
        "desktop_shell"
            | "registered_debugger"
            | "list_services"
            | "list_startup"
            | "list_connections"
            | "history_usage"
            | "task_manager_status"
            | "privileged_service_status"
            | "update_status"
            | "rule_stats"
    )
}

impl Desktop {
    /// Argus acts with administrator rights: elevated itself, or through a
    /// running privileged service authorized for this account.
    pub(in crate::frontend) fn privileged(&self) -> bool {
        boolean(&self.data["info"], "elevated")
            || self.data.get("privilege").is_some_and(|s| {
                text(s, "state") == "running" && boolean(s, "authorized") && s["error"].is_null()
            })
    }

    pub(in crate::frontend) fn request(
        &mut self,
        command: &str,
        args: Value,
        cache: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if cache.is_some_and(|key| {
            self.pending
                .values()
                .any(|p| p.cache.as_deref() == Some(key))
        }) {
            return;
        }
        if self.options.fixture.is_some() {
            if let Some(key) = cache
                && self.data.contains_key(key)
                && !command.starts_with("set_")
            {
                return;
            }
            if !matches!(
                command,
                "get_settings"
                    | "app_info"
                    | "set_interval"
                    | "set_paused"
                    | "update_status"
                    | "set_theme"
                    | "set_language"
                    | "set_hardware_acceleration"
                    | "set_graphics_adapter"
                    | "set_desktop_monitor"
                    | "set_taskbar_monitor"
            ) {
                // Kept for the tests to read (`inspectLayout.skippedRequest`):
                // what a control asked for, in place of doing it. Polls come
                // on their own every few seconds and would hide it.
                if !polled(command) {
                    let mut recorded = args.clone();
                    if command == "run_task"
                        && let Some(opts) =
                            recorded.get_mut("options").and_then(Value::as_object_mut)
                        && let Some(pwd) = opts.get("password").and_then(Value::as_str)
                    {
                        opts.insert("hasPassword".into(), json!(!pwd.is_empty()));
                        opts.remove("password");
                    }
                    self.data.insert(
                        "skippedRequest".into(),
                        json!({"command": command, "args": recorded}),
                    );
                }
                return;
            }
        }
        self.next_request += 1;
        let id = self.next_request;
        let mut pending_args = args.clone();
        if command == "run_task"
            && let Some(opts) = pending_args
                .get_mut("options")
                .and_then(Value::as_object_mut)
        {
            opts.remove("password");
        }
        self.pending.insert(
            id,
            Pending {
                command: command.into(),
                cache: cache.map(str::to_owned),
                args: pending_args,
            },
        );
        let main = matches!(
            command,
            "get_settings"
                | "app_info"
                | "set_theme"
                | "set_language"
                | "set_interval"
                | "set_paused"
                | "set_hotkey"
                | "set_hotkey_enabled"
                | "suspend_hotkey"
                | "resume_hotkey"
                | "quit"
                | "task_manager_ready"
        );
        if main {
            let result = crate::dispatch::invoke(&self.host, command, args);
            self.complete(id, result, window, cx);
        } else {
            let host = self.host.clone();
            let command = command.to_owned();
            std::thread::spawn(move || {
                let result = crate::dispatch::invoke(&host, &command, args);
                let _ = host.emit(
                    "command-response",
                    json!({"id":id,"ok":result.is_ok(),"value":result.unwrap_or_else(|e|e)}),
                );
            });
        }
    }
    pub(in crate::frontend) fn complete(
        &mut self,
        id: u64,
        result: Result<Value, Value>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(pending) = self.pending.remove(&id) else {
            return;
        };
        if pending.command == "watch_process"
            && pending.args["generation"].as_u64().unwrap_or(0)
                != self
                    .data
                    .get("watchGeneration")
                    .and_then(Value::as_u64)
                    .unwrap_or(0)
        {
            return;
        }
        // The history page keeps its answers itself.
        if self.history_complete(
            &pending.command,
            pending.cache.as_deref(),
            &pending.args,
            &result,
            window,
            cx,
        ) {
            return;
        }
        match result {
            Ok(value) if pending.command == "list_connections" => {
                // The rows are built off the UI thread from the shared list
                // and installed when ready; an identical read changes nothing.
                if self.set_connections(value) {
                    self.refresh_connections(cx);
                }
                return;
            }
            Ok(value) => {
                // Polling keeps external state current; identical read results do
                // not invalidate the process table or the rest of the desktop.
                if polled(&pending.command)
                    && pending
                        .cache
                        .as_ref()
                        .is_some_and(|key| self.data.get(key) == Some(&value))
                {
                    return;
                }
                let settings = pending.cache.as_deref() == Some("settings")
                    || (pending.command.starts_with("set_") && value.get("closeToTray").is_some());
                if let Some(key) = pending.cache {
                    self.data.insert(key, value.clone());
                }
                if pending.command == "watch_process" {
                    self.data.remove("watchError");
                    self.data.insert("processWatch".into(), value.clone());
                    // The lanes draw the run the answer names.
                    self.watch_sync_run();
                    if self.page == "history" && self.history_page == "watch" {
                        self.load_history(window, cx);
                    }
                }
                if pending.command == "watch_process" && pending.args["action"]["op"] == "start" {
                    self.set_history_page("watch");
                    self.act(Action::Page("history".into()), window, cx);
                }
                if pending.command.starts_with("set_") && value.get("closeToTray").is_some() {
                    self.data.insert("settings".into(), value.clone());
                }
                // The monitors follow their settings wherever those changed,
                // with changes made meanwhile still shown and sent next.
                if settings {
                    self.send_queued_monitor_changes(window, cx);
                    self.sync_monitors(cx);
                }
                self.command_completed(&pending.command, &pending.args, &value, window, cx);
                if self.page == "network" {
                    // Its rows follow the list, its owners and how the page
                    // shows them: rebuilt only when one of those changed.
                    self.refresh_connections(cx);
                } else {
                    self.rebuild_rows(self.holds_order(), cx);
                }
            }
            Err(error) => {
                if pending.cache.as_deref() == Some("settings") {
                    self.send_queued_monitor_changes(window, cx);
                }
                let message = error
                    .as_str()
                    .map(str::to_owned)
                    .unwrap_or_else(|| self.action_error(&pending.command, &pending.args, &error));
                if pending.command == "watch_process" && pending.args["action"]["op"] == "status" {
                    self.data.insert("watchError".into(), json!(message));
                    cx.notify();
                    return;
                }
                self.command_failed(&pending.command, &pending.args, &error, message, window, cx);
            }
        }
        if self.modal.is_some() {
            window.refresh();
        }
        if self.page == "history" && (self.page_enter_pending || self.page_entering(cx)) {
            // As the page's own answers (`history_redraw`): drawn once its
            // slide is over, which drawing the whole page would hold still.
            self.after_entrance(cx);
            return;
        }
        cx.notify();
    }
    pub(in crate::frontend) fn notifications(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut changed = false;
        for mut event in self.host.drain() {
            let started = Instant::now();
            // What ran, for the frame trace only.
            let what = gpui_kit::gpui::profiler::phase_trace_enabled()
                .then(|| match event.name.as_str() {
                    "command-response" => event.value["id"]
                        .as_u64()
                        .and_then(|id| self.pending.get(&id))
                        .map(|pending| pending.command.clone()),
                    "test-control" => event.value.as_object().map(|control| {
                        control
                            .keys()
                            .filter(|key| *key != "pointerOutside")
                            .cloned()
                            .collect::<Vec<_>>()
                            .join(",")
                    }),
                    _ => None,
                })
                .flatten();
            match event.name.as_str() {
                "command-response" => self.complete(
                    event.value["id"].as_u64().unwrap_or(0),
                    // Taken, not copied: a list read can hold thousands of entries.
                    if event.value["ok"].as_bool().unwrap_or(false) {
                        Ok(event.value["value"].take())
                    } else {
                        Err(event.value["value"].take())
                    },
                    window,
                    cx,
                ),
                "update-status" => {
                    changed |= self.data.get("updates") != Some(&event.value);
                    self.data.insert("updates".into(), event.value);
                    self.refresh_tray(cx);
                }
                "argus-theme" => {
                    self.set_theme(event.value.as_bool().unwrap_or(false), window, cx);
                }
                "argus-language" => {
                    changed = true;
                    self.restyle_monitors(cx);
                }
                "argus-blur" => {
                    self.set_control_paused(false, window, cx);
                    self.hotkey_blur(window, cx);
                }
                "argus-restored" => self.restored(&event.value, window, cx),
                "argus-hotkey-changed" => self.hotkey_changed(window, cx),
                "argus-show-update" => self.open_dialog("update", json!({}), window, cx),
                "argus-tray-panel" => {
                    self.tray_flyout(super::tray::Kind::Panel, &event.value, window, cx)
                }
                "argus-tray-card" => self.tray_card(&event.value, window, cx),
                // Another window took the foreground from a panel that did not
                // take it (one opened from the hidden icons flyout).
                "argus-tray-dismiss" => self.close_tray_panel(cx),
                "argus-desktop-monitor" => self.desktop_monitor_event(&event.value, window, cx),
                "argus-taskbar-monitor" => self.taskbar_monitor_event(&event.value, window, cx),
                "argus-tray-warm" => {
                    self.schedule_tray_warm(event.value["soon"].as_bool() == Some(true), window, cx)
                }
                "argus-files-dropped" => {
                    if let Ok(paths) = serde_json::from_value::<Vec<String>>(event.value) {
                        changed = true;
                        self.accept_file_paths(paths, window, cx);
                    }
                }
                "argus-taskmgr-ready" => {
                    self.request("task_manager_ready", json!({}), None, window, cx)
                }
                "argus-window-picked" => {
                    changed = true;
                    self.window_picked(&event.value, window, cx);
                }
                "test-control" => self.test_control(&event.value, window, cx),
                _ => {}
            }
            super::trace_work(&event.name, what.as_deref(), started);
        }
        if self.host.exit_code().is_some() {
            cx.quit();
            return;
        }
        if self.options.fixture.is_none() {
            let latest = self.host.state::<crate::Latest>().0.read().unwrap().clone();
            if let Some(snapshot) = latest
                && snapshot.seq != self.sequence
                && !self.snapshot_pending
            {
                self.snapshot_pending = true;
                let epoch = self.rows_epoch;
                let locale = argus_core::i18n::locale();
                let processes = self.page == "processes";
                // The list the column widths measure, now and then.
                let measure = self.width_source(Some(tables::WIDTH_ROWS_EVERY));
                let options = (
                    self.view.clone(),
                    self.query.clone(),
                    self.sort.clone(),
                    self.descending,
                    self.expanded.clone(),
                    self.tree_expanded.clone(),
                    self.sections.clone(),
                    self.hosted_services(),
                    self.visibility_rules("processes"),
                    self.user_grouping(),
                    self.user_folds.clone(),
                );
                let leaks = self.leak_filter();
                let task = cx.background_executor().spawn(async move {
                    let start = Instant::now();
                    let mut model =
                        serde_json::to_value(snapshot.as_ref()).expect("snapshot model");
                    // Rows carry their leak marks, so the cached cells see them.
                    super::leaks::annotate(&mut model, &leaks);
                    let serialize_us = start.elapsed().as_micros() as u64;
                    let start = Instant::now();
                    let users = processes
                        .then(|| model::UserGroups::grouping(values(&model["sessions"]), options.9))
                        .flatten();
                    let rows = processes.then(|| {
                        model::process_rows(
                            values(&model["processes"]),
                            model::ProcessOptions {
                                mode: &options.0,
                                query: &options.1,
                                sort: &options.2,
                                descending: options.3,
                                expanded: &options.4,
                                tree_expanded: &options.5,
                                sections: &options.6,
                                hosted: &options.7,
                                visibility: options.8.as_ref(),
                                users: users.as_ref(),
                                user_folds: &options.10,
                                open: false,
                            },
                        )
                    });
                    let open = measure.map(|source| source.build(&model));
                    (
                        model,
                        rows,
                        open,
                        serialize_us,
                        start.elapsed().as_micros() as u64,
                    )
                });
                cx.spawn_in(window, async move |this, cx| {
                    let (model, rows, open, serialize_us, group_us) = task.await;
                    let _ = this.update_in(cx, |this, window, cx| {
                        let started = Instant::now();
                        this.snapshot_pending = false;
                        this.work.serialize_us += serialize_us;
                        this.work.background_group_us += group_us;
                        let (rows, open) =
                            if epoch == this.rows_epoch && locale == argus_core::i18n::locale() {
                                (rows, open)
                            } else {
                                (None, None)
                            };
                        let full = this.snapshot.is_null()
                            || this.snapshot["hardware"]["cpuSensors"]["state"]
                                != model["hardware"]["cpuSensors"]["state"];
                        this.accept_snapshot_prepared(model, rows, open, window, cx);
                        this.history_sampled(window, cx);
                        this.refresh_tray(cx);
                        this.refresh_monitors(cx);
                        super::trace_work("snapshot", None, started);
                        // Pick up the newest source sequence without accumulating a UI queue.
                        this.notifications(window, cx);
                        if this.list_page_entering(cx) {
                            // Only the status bar shows the sample there.
                            this.after_entrance(cx);
                        } else {
                            this.notify_snapshot(full, window, cx);
                        }
                    });
                })
                .detach();
            }
        }
        if !self.snapshot.is_null() && !self.first_frame {
            self.first_frame = true;
            self.first_frame_at = Some(Instant::now());
            // An administrator start counts as succeeded once data is on screen.
            crate::admin::painted();
            if self.host.state::<AppState>().task_manager_start {
                crate::commands::task_manager_ready(self.host.clone());
            }
        }
        self.check_welcome(window, cx);
        if changed {
            cx.notify();
        }
    }
    pub(in crate::frontend) fn accept_snapshot(
        &mut self,
        mut snapshot: Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        super::leaks::annotate(&mut snapshot, &self.leak_filter());
        self.accept_snapshot_prepared(snapshot, None, None, window, cx);
        // Fixture samples feed the monitors as live ones do.
        self.refresh_monitors(cx);
    }

    /// List data arrives through its own command/row notifications. A sample
    /// only changes the uncached status bar on these pages. Settings also read
    /// sensor state and live process icons for rules, so the page is drawn
    /// again there, as on the pages that show the sample. Only a change of
    /// sensor state, an open dialog, menu or drag, and a hidden window draw
    /// everything.
    pub(in crate::frontend) fn notify_snapshot(
        &self,
        full: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let status_only = matches!(
            self.page.as_str(),
            "services" | "startup" | "network" | "components" | "about" | "history"
        ) || (self.page == "settings"
            && values(&self.data["settings"]["rules"]).is_empty());
        let visible = self.host.get_window("main").is_some_and(|window| {
            window.is_visible().unwrap_or(false) && !window.is_minimized().unwrap_or(false)
        });
        let quiet =
            !full && visible && self.modal.is_none() && self.popup.is_none() && self.drag.is_none();
        if quiet && status_only {
            window.request_view_redraw(cx.entity_id());
        } else if quiet && self.has_region(regions::RegionKind::Page) {
            // The sample shows in the page, with the regions inside it, and in
            // the status bar. The toolbar and the navigation read none of it:
            // they replay.
            if self.page == "processes" {
                // The page places its regions and draws the list's scrollbar.
                // The list was told when its rows were installed; the cards
                // show every sample, the details pane what it follows.
                self.redraw_region(regions::RegionKind::Page, window);
                self.refresh_region(regions::RegionKind::Vitals, cx);
                if self.details_follow_sample() {
                    self.refresh_region(regions::RegionKind::Details, cx);
                }
            } else {
                self.refresh_region(regions::RegionKind::Page, cx);
            }
            window.request_view_redraw(cx.entity_id());
        } else {
            cx.notify();
        }
    }
    fn accept_snapshot_prepared(
        &mut self,
        snapshot: Value,
        rows: Option<Vec<Row>>,
        open: Option<tables::WidthRows>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.chart_clock.borrow_mut().accept(
            number(&snapshot, "timestamp"),
            self.interval as f64,
            Instant::now(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs_f64()
                * 1000.,
        );
        self.sequence = snapshot["seq"].as_u64().unwrap_or(self.sequence + 1);
        let icon_ids = values(&snapshot["processes"])
            .iter()
            .flat_map(|process| {
                [
                    process["icon"].as_u64(),
                    process["webView"]["hostIcon"].as_u64(),
                ]
                .into_iter()
                .flatten()
                .filter_map(|id| u32::try_from(id).ok())
            })
            .collect();
        self.ui
            .icons
            .borrow_mut()
            .synchronize(icon_ids, |id| self.icon_png(id), window, cx);
        let start = Instant::now();
        self.timeline.push(&snapshot, self.interval as f64);
        self.sensor_layout.observe(&snapshot["hardware"]);
        self.work.timeline_us += start.elapsed().as_micros() as u64;
        let previous = std::mem::replace(&mut self.snapshot, snapshot);
        self.notice_service_stop(previous["hardware"]["cpuSensors"]["state"].as_str());
        // New processes are tinted for a few samples.
        let start_up = previous.is_null();
        let seen = std::mem::take(&mut self.first_seen);
        self.first_seen = values(&self.snapshot["processes"])
            .iter()
            .map(|p| {
                let id = model::identity(p);
                let first = if start_up {
                    0
                } else {
                    seen.get(&id).copied().unwrap_or(self.sequence)
                };
                (id, first)
            })
            .collect();
        self.tree_expanded
            .retain(|key| self.first_seen.contains_key(key));
        self.history_learn_kinds();
        if !previous.is_null() {
            cx.background_executor()
                .spawn(async move { drop(previous) })
                .detach();
        }
        // A group gains and loses members, a selected process exits.
        self.sync_extra_counters(false);
        if self.page == "processes" {
            // The list the column widths measure: built with the rows off
            // the UI thread when it was due, else here with each sample that
            // brought no rows (test samples, or rows dropped as stale).
            match open {
                Some(open) => self.keep_width_rows(open),
                None if rows.is_none() => self.refresh_width_rows(Some(Duration::ZERO), cx),
                None => {}
            }
            self.rebuild_rows_prepared(self.holds_order(), rows, cx);
        } else if self.page == "network" {
            // Connections take their owners' names and icons from the sample:
            // rebuilt off the UI thread, and only when those changed.
            self.refresh_connections(cx);
        }
        if let Some((pid, create_time)) = self.pending_window_pick.take() {
            if let Some(process) = self.find_picked_process(pid, create_time) {
                if self.page != "processes" {
                    self.act(Action::Page("processes".into()), window, cx);
                }
                self.reveal(&process, window, cx);
                self.focus.focus(window, cx);
            } else {
                self.notify_toast(
                    widgets::ToastKind::Info,
                    tr!("processes.pidExited", pid = pid),
                );
            }
        }
    }
    /// Whether a row's processes all started within the last three samples.
    pub(in crate::frontend) fn is_fresh(&self, row: &Row) -> bool {
        row.section.is_none()
            && !row.members.is_empty()
            && row.members.iter().all(|member| {
                self.first_seen
                    .get(&model::identity(member))
                    .is_some_and(|first| *first != 0 && self.sequence.saturating_sub(*first) < 3)
            })
    }
    /// How often the visible page re-reads its list.
    pub(in crate::frontend) fn poll_interval(&self) -> Duration {
        Duration::from_millis(match self.page.as_str() {
            "services" | "processes" => 3000,
            "startup" => 10000,
            _ => 2000,
        })
    }
    /// Once the window has been hidden or minimized for the chosen minutes
    /// (`memory.releaseHidden`, 0 for never), drops the chart textures and
    /// gives the process memory back. Showing the window rasters the charts
    /// again before its first frame.
    pub(in crate::frontend) fn release_hidden_memory(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (since, released) = *self.hidden_since.get_or_insert((Instant::now(), false));
        let minutes = self.release_hidden_minutes();
        if released || minutes == 0 || since.elapsed() < Duration::from_secs(minutes * 60) {
            return;
        }
        self.hidden_since = Some((since, true));
        charts::release_textures(window, cx);
        // The pointer reaching the tray icon makes it again before a click.
        self.release_tray(cx);
        crate::memory_pressure::release_process_memory();
    }
    /// The chosen `memory.releaseHidden`; a hand edit to a value on offer
    /// nowhere reads as the default.
    pub(in crate::frontend) fn release_hidden_minutes(&self) -> u64 {
        let minutes = self
            .prefs
            .get::<u64>("memory.releaseHidden", DEFAULT_RELEASE_HIDDEN_MINUTES);
        if RELEASE_HIDDEN_MINUTES.contains(&minutes) {
            minutes
        } else {
            DEFAULT_RELEASE_HIDDEN_MINUTES
        }
    }
    /// Reads the lists of the other table pages once, a second after the first
    /// snapshot, so that the first visit shows them at once instead of waiting
    /// for the read (cold, the service list alone took over a second). Each page
    /// still re-reads its list when shown; the process page already reads the
    /// services. The connection rows are built from the read off the UI thread
    /// (`refresh_connections`), so that the first visit does not build them.
    pub(in crate::frontend) fn prefetch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.prefetched
            || self
                .first_frame_at
                .is_none_or(|at| at.elapsed() < Duration::from_secs(1))
        {
            return;
        }
        self.prefetched = true;
        for (command, cache) in [
            ("list_services", "services"),
            ("list_startup", "startup"),
            ("list_connections", "connections"),
        ] {
            let read = if cache == "connections" {
                self.connections.is_some()
            } else {
                self.data.contains_key(cache)
            };
            if !read {
                self.request(command, json!({}), Some(cache), window, cx);
            }
        }
    }
    pub(in crate::frontend) fn poll_page(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.page.as_str() {
            "processes" => {
                self.request("desktop_shell", json!({}), Some("desktopShell"), window, cx);
                self.request("list_services", json!({}), Some("services"), window, cx);
                // The process menu's "Debug" follows a debugger installed or removed meanwhile.
                self.request(
                    "registered_debugger",
                    json!({}),
                    Some("debugger"),
                    window,
                    cx,
                );
            }
            "services" => self.request("list_services", json!({}), Some("services"), window, cx),
            "startup" => self.request("list_startup", json!({}), Some("startup"), window, cx),
            "network" => self.request(
                "list_connections",
                json!({}),
                Some("connections"),
                window,
                cx,
            ),
            "settings" => self.poll_settings(window, cx),
            "about" => self.poll_about(window, cx),
            "history" => self.load_history(window, cx),
            _ => {}
        }
    }
    /// The locale key of the search box placeholder on the current page.
    pub(in crate::frontend) fn search_placeholder(&self) -> &'static str {
        match self.page.as_str() {
            "services" => "services.search",
            "startup" => "startup.search",
            "network" => "connections.search",
            _ => "shell.search.processes",
        }
    }
    pub(in crate::frontend) fn action_error(
        &self,
        command: &str,
        args: &Value,
        error: &Value,
    ) -> String {
        // A deletion says what it could not delete and why, in Windows's own
        // words where no text of Argus's tells the cause.
        let deleting = match command {
            "delete_service" => Some("services.delete"),
            "delete_startup_item" => Some("startup.delete"),
            _ => None,
        };
        if let Some(texts) = deleting {
            let name = super::dialogs::deleted_name(command, args);
            let kind = error.get("kind").and_then(Value::as_str).unwrap_or("os");
            let key = format!("{texts}.error.{kind}");
            let message = argus_core::i18n::format(&key, &[("name", &name)]);
            if message != key {
                return message;
            }
            let reason = error["message"].as_str().unwrap_or(kind).trim().to_owned();
            return argus_core::i18n::format(
                &format!("{texts}.error.generic"),
                &[("name", &name), ("error", &reason)],
            );
        }
        if let Some(message) = error["message"].as_str() {
            return message.into();
        }
        let kind = error
            .as_str()
            .or_else(|| error.get("kind").and_then(Value::as_str))
            .unwrap_or("failed");
        if command.contains("hotkey") {
            let shortcut = text(error, "shortcut");
            let issue = text(error, "issue");
            let reason = argus_core::i18n::format(
                &format!("settings.hotkey.issue.{issue}"),
                &[("shortcut", &shortcut), ("key", &shortcut)],
            );
            let key = format!("settings.hotkey.error.{kind}");
            let message = argus_core::i18n::format(
                &key,
                &[
                    ("shortcut", &shortcut),
                    ("reason", &reason),
                    ("code", &error["code"]),
                ],
            );
            if message != key {
                return message;
            }
        }
        let name = args["pid"]
            .as_u64()
            .and_then(|pid| {
                values(&self.snapshot["processes"])
                    .iter()
                    .find(|p| p["pid"].as_u64() == Some(pid))
                    .map(model::title)
            })
            .unwrap_or_else(|| text(args, "name").into());
        // The general `actions.error` texts are about ending a process;
        // suspending, the priority setters, dumps and debugging have their
        // own wherever the cause differs.
        let own = match command {
            "set_suspended" => Some("suspend"),
            "set_io_priority" => Some("ioPriority"),
            "set_memory_priority" => Some("memoryPriority"),
            "create_dump" => Some("dump"),
            "debug_process" => Some("debug"),
            "control_process_window" => Some("window"),
            _ => None,
        };
        if let Some(action) = own {
            let key = format!("actions.{action}.error.{kind}");
            let result = argus_core::i18n::format(&key, &[("name", &name)]);
            if result != key {
                return result;
            }
        }
        // Services are changed, not ended: they name the display name the
        // menu passed along, else the key name.
        let service = matches!(
            command,
            "control_service" | "set_service_start_type" | "set_service_start_type_registry"
        );
        let name = match text(args, "display") {
            display if service && !display.is_empty() => display.to_owned(),
            _ => name,
        };
        let key = format!(
            "{}.{kind}",
            if command == "run_task" {
                "tasks.error"
            } else if command == "set_startup_enabled" {
                "startup.toggle.error"
            } else if service {
                "services.error"
            } else {
                "actions.error"
            }
        );
        let result = argus_core::i18n::format(&key, &[("name", &name)]);
        if result == key {
            error
                .as_str()
                .map(str::to_owned)
                .unwrap_or_else(|| tr!("app.invalidRequest"))
        } else {
            result
        }
    }
    pub(in crate::frontend) fn act(
        &mut self,
        action: Action,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // What the details pane shows may change.
        let shows_details = matches!(
            action,
            Action::Page(_) | Action::Select(_) | Action::Pick(_) | Action::Details(_)
        );
        match action {
            Action::Sort(key) => {
                if !tables::sortable(&self.page, &key) {
                    return;
                }
                self.descending = if self.sort == key {
                    !self.descending
                } else {
                    tables::descending_first(&self.page, &key)
                };
                self.sort = key;
                self.sorts
                    .insert(self.page.clone(), (self.sort.clone(), self.descending));
                if let Some((key, value)) =
                    tables::sort_preference(&self.page, &self.sort, self.descending)
                {
                    self.prefs.set(&key, value);
                }
                self.rebuild_rows(false, cx);
            }
            Action::Page(page) => {
                if !PAGES.iter().any(|p| p.0 == page) {
                    return;
                }
                if self.page != page {
                    self.page_epoch = self.page_epoch.wrapping_add(1);
                    let index = |name: &str| PAGES.iter().position(|p| p.0 == name).unwrap_or(0);
                    self.page_direction = (index(&page) as f32 - index(&self.page) as f32).signum();
                    self.page_switched = Instant::now();
                    self.page_enter_pending = true;
                }
                self.sorts
                    .insert(self.page.clone(), (self.sort.clone(), self.descending));
                self.queries.insert(self.page.clone(), self.query.clone());
                self.page = page;
                let saved = self.sorts.get(&self.page).cloned().unwrap_or_else(|| {
                    if self.page == "processes" {
                        let sort: Value = self.prefs.get("sort", json!({"key":"cpu","desc":true}));
                        (text(&sort, "key").into(), boolean(&sort, "desc"))
                    } else {
                        tables::saved_sort(&self.page, &self.prefs)
                    }
                });
                self.sort = saved.0;
                self.descending = saved.1;
                self.table = self.tables.get(&self.page).map(|table| table.0.clone());
                self.table_frame = self.tables.get(&self.page).map(|table| table.1.clone());
                self.prefs.set("page", &self.page);
                self.query = self.queries.get(&self.page).cloned().unwrap_or_default();
                self.search
                    .update(cx, |s, cx| s.set_value(self.query.clone(), window, cx));
                self.horizontal = 0.;
                self.drop_menu(cx);
                // The network page shows its last rows when they were built for
                // how it shows them now, without building thousands of rows
                // while it enters; newer ones replace them after the entrance.
                if !(self.page == "network" && self.show_kept_connections(cx)) {
                    self.rebuild_rows(false, cx);
                }
                self.list.scroll_to(ListOffset {
                    item_ix: 0,
                    offset_in_item: px(0.),
                });
                if self.page == "history" {
                    self.history_enter();
                }
                self.last_poll = Instant::now();
                self.poll_page(window, cx);
            }
            Action::View(view) => {
                self.view = view;
                self.prefs.set("view", &self.view);
                self.rebuild_rows(false, cx);
            }
            Action::ConnectionView(view) => {
                self.connection_view = view;
                self.prefs.set("connectionView", &self.connection_view);
                if self.page == "network" {
                    self.refresh_connections(cx);
                }
            }
            Action::Select(key) => {
                // A plain click or move ends a multiple selection: the row
                // is then selected alone, also when it was selected before.
                let picking = self.page == "processes" && self.picking();
                if self.page == "processes" {
                    self.end_picks(Some(&key).filter(|key| !key.is_empty()).map(String::as_str));
                }
                // A click on the selected process row deselects it; the
                // keyboard clears `last_select` first and never does.
                let clicked_again = self.page == "processes"
                    && !picking
                    && !key.is_empty()
                    && self.selected.get(&self.page) == Some(&key)
                    && self
                        .last_select
                        .as_ref()
                        .is_some_and(|(prev, _)| prev == &key);
                if key.is_empty() {
                    self.selected.remove(&self.page);
                    self.last_select = None;
                    self.deselect_due = None;
                } else if clicked_again {
                    let double = crate::platform::double_click_time();
                    let recent = self
                        .last_select
                        .as_ref()
                        .is_some_and(|(_, at)| at.elapsed() <= double);
                    if self.deselect_due.take().is_some() {
                        // The second click of a double-click: the row stays
                        // selected, and the pane does not close and reopen.
                        self.last_select = Some((key, Instant::now()));
                    } else if recent {
                        // The second click of the double-click that selected it.
                    } else if self.rows.iter().any(|row| row.key == key && row.expandable) {
                        // A double-click unfolds this row: deselect once it
                        // turns out to be a single click.
                        self.last_select = Some((key, Instant::now()));
                        self.deselect_later(double, cx);
                    } else {
                        self.selected.remove(&self.page);
                        self.last_select = None;
                    }
                } else {
                    self.deselect_due = None;
                    self.selected.insert(self.page.clone(), key.clone());
                    self.last_select = Some((key.clone(), Instant::now()));
                    if self.page == "processes" {
                        self.details_track(&key, window, cx);
                    }
                }
            }
            Action::Pick(pick) => self.pick(pick, window, cx),
            Action::Fold(key) => {
                if self.page == "network" {
                    // A program's connections; every match shows while searching.
                    let Some(app) = key.strip_prefix(lists::APP_PREFIX) else {
                        return;
                    };
                    if !self.query.trim().is_empty() {
                        return;
                    }
                    if !self.connection_folds.remove(app) {
                        self.connection_folds.insert(app.to_owned());
                    }
                    let mut opened: Vec<_> = self.connection_folds.iter().collect();
                    opened.sort();
                    self.prefs.set("openedConnectionApps", opened);
                    self.refresh_connections(cx);
                    return;
                }
                if let Some(group) = key.strip_prefix("u:") {
                    // While searching every match shows: headings cannot fold.
                    if !self.query.trim().is_empty() {
                        return;
                    }
                    self.fold_user(group, !self.user_folds.contains(group));
                } else if let Some(section) = key.strip_prefix("s:") {
                    if !self.query.trim().is_empty() {
                        return;
                    }
                    // A category folds in every user's group at once.
                    let section = model::split_scope(section).0;
                    if !self.sections.remove(section) {
                        self.sections.insert(section.into());
                    }
                    self.prefs.set(
                        "collapsedSections",
                        self.sections.iter().collect::<Vec<_>>(),
                    );
                } else if self.view == "tree" {
                    if let Some(row) = self
                        .rows
                        .iter()
                        .find(|row| row.key == key && row.expandable)
                    {
                        self.act(Action::TreeExpand(key, !row.expanded), window, cx);
                    }
                    return;
                } else {
                    let set = &mut self.expanded;
                    if !set.remove(&key) {
                        set.insert(key);
                    }
                }
                // Rows unfolded under the pointer join the order it holds.
                self.rebuild_rows(self.holds_order(), cx);
            }
            Action::TreeExpand(key, expand) => {
                if self.page != "processes"
                    || self.view != "tree"
                    || !self.query.trim().is_empty()
                    || !self.rows.iter().any(|row| row.key == key && row.expandable)
                {
                    return;
                }
                if expand {
                    self.tree_expanded.insert(key);
                } else {
                    self.tree_expanded.remove(&key);
                }
                self.rebuild_rows(self.holds_order(), cx);
            }
            Action::TreeExpandAll(expand) => {
                if self.page != "processes" || self.view != "tree" || !self.query.trim().is_empty()
                {
                    return;
                }
                self.tree_expanded = if expand {
                    model::tree_parents(values(&self.snapshot["processes"]))
                } else {
                    HashSet::new()
                };
                self.rebuild_rows(self.holds_order(), cx);
            }
            Action::Details(mode) => {
                self.set_details_mode(mode.unwrap_or(self.details_mode.next()));
            }
            Action::Pause => {
                self.paused = !self.paused;
                self.chart_clock
                    .borrow_mut()
                    .set_paused(self.paused || self.control_paused);
                self.request(
                    "set_paused",
                    json!({"paused":self.paused||self.control_paused}),
                    None,
                    window,
                    cx,
                );
            }
            Action::Interval(ms) => {
                self.interval = ms;
                self.prefs.set("interval", ms);
                self.request("set_interval", json!({"ms":ms}), None, window, cx);
            }
            Action::Device(device) => {
                // A device opened while hidden from the list returns to it.
                self.reveal_device(&device);
                self.device = device;
                self.prefs.set("perfDevice", &self.device);
                if self.page != "performance" {
                    self.act(Action::Page("performance".into()), window, cx);
                }
            }
            Action::CpuMode(mode) => {
                if mode == "details" {
                    self.cpu_page = "details".into();
                } else {
                    self.cpu_page = "overview".into();
                    self.cpu_mode = mode;
                    self.prefs.set("cpuMode", &self.cpu_mode);
                }
                self.prefs.set("cpuPage", &self.cpu_page);
            }
            Action::Invoke(command, args) => match command.as_str() {
                "set_desktop_monitor" => {
                    self.change_monitor("desktopMonitor", "set_desktop_monitor", args, window, cx)
                }
                "set_taskbar_monitor" => {
                    self.change_monitor("taskbarMonitor", "set_taskbar_monitor", args, window, cx)
                }
                _ => self.request(&command, args, None, window, cx),
            },
            Action::Dialog(kind, args) => self.open_dialog(&kind, args, window, cx),
            Action::Popup(items) => {
                self.open_popup(items, window, cx);
            }
            Action::Preference(key, value) => self.preference(&key, value, window, cx),
            Action::Copy(value, what) => self.copy_text(value, label(what), cx),
            Action::CopyAs(value, what) => self.copy_text(value, what, cx),
            Action::CopyDetails(key) => {
                if let Some(details) = self.details_text(&key) {
                    self.copy_text(details, label("actions.copyWhat.details"), cx);
                }
            }
            Action::CopyPicked(details) => self.copy_picked(details, window, cx),
            Action::SelectedDialog(kind) => self.open_selected_action(kind, window, cx),
            Action::ExportTableCsv => self.export_table_csv(window, cx),
            Action::History(command) => self.history_command(command, window, cx),
            Action::CloseOverlay => self.close_overlay(window, cx),
            Action::Confirm => self.confirm_dialog(window, cx),
        }
        if shows_details {
            self.sync_extra_counters(true);
        }
        cx.notify();
    }
    /// Deselects the selected process row `after` the double-click time,
    /// unless another click or selection cancels it (`deselect_due`).
    fn deselect_later(&mut self, after: Duration, cx: &mut Context<Self>) {
        let task = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(after).await;
            let _ = this.update(cx, |this, cx| {
                // This task is the one running: let it finish rather than cancel it.
                let Some(task) = this.deselect_due.take() else {
                    return;
                };
                task.detach();
                this.selected.remove("processes");
                this.last_select = None;
                cx.notify();
            });
        });
        self.deselect_due = Some(task);
    }
    pub(in crate::frontend) fn key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = event.keystroke.key.as_str();
        let m = event.keystroke.modifiers;
        if self.popup.is_some() {
            self.menu_key(key, window, cx);
            cx.stop_propagation();
            return;
        }
        if self.page == "history"
            && self.modal.is_none()
            && self.popup.is_none()
            && self.history_key(key, m.shift, window, cx)
        {
            cx.stop_propagation();
            return;
        }
        let searching = self.search.read(cx).focus_handle(cx).is_focused(window);
        if key == "escape" {
            if self.picking_window {
                self.cancel_window_pick(cx);
                cx.stop_propagation();
                return;
            }
            if self.popup.is_some() || self.modal.is_some() {
                self.act(Action::CloseOverlay, window, cx);
            } else if searching || !self.query.is_empty() {
                // Esc in the search box clears it and gives the keyboard back to the list.
                self.search.update(cx, |s, cx| s.set_value("", window, cx));
                self.query.clear();
                self.rebuild_rows(false, cx);
                self.focus.focus(window, cx);
                cx.notify();
            } else {
                self.selected.remove(&self.page);
                if self.page == "processes" {
                    self.end_picks(None);
                }
                cx.notify();
            }
            return;
        }
        // Enter in a dialog belongs to the dialog (dialogs.rs, dialog_enter).
        if self.modal.is_some() {
            return;
        }
        // Ctrl+Tab and Ctrl+Shift+Tab: the next and the previous page, as
        // Ctrl+1–9 also while typing in the search box.
        if key == "tab" && m.control && !m.alt && !m.platform {
            self.act(
                Action::Page(cycle_page(&self.page, m.shift).into()),
                window,
                cx,
            );
            cx.stop_propagation();
            return;
        }
        if m.control && !m.alt && !m.shift && !m.platform {
            if let Ok(index) = key.parse::<usize>()
                && index > 0
                && index <= PAGES.len()
            {
                self.act(Action::Page(PAGES[index - 1].0.into()), window, cx);
                cx.stop_propagation();
                return;
            }
            if key == "f" {
                self.focus_process_search(window, cx);
                cx.stop_propagation();
                return;
            }
            // "Run new task" from the page bar's "More", but not while typing.
            if key == "n" && !searching {
                self.act(Action::Dialog("task".into(), json!({})), window, cx);
                cx.stop_propagation();
                return;
            }
        }
        if searching {
            // ↓ leaves the search box for the list, selecting the first row if none is.
            if key == "down" && !self.rows.is_empty() {
                if !self
                    .selected
                    .get(&self.page)
                    .is_some_and(|key| self.rows.iter().any(|row| &row.key == key))
                {
                    let first = self.rows[0].key.clone();
                    self.act(Action::Select(first), window, cx);
                }
                self.focus.focus(window, cx);
                cx.stop_propagation();
            }
            return;
        }
        let list_page = matches!(
            self.page.as_str(),
            "processes" | "services" | "startup" | "network"
        );
        let selected = self
            .selected
            .get(&self.page)
            .and_then(|key| self.rows.iter().position(|r| &r.key == key));
        if list_page && matches!(key, "up" | "down" | "home" | "end" | "pageup" | "pagedown") {
            let last = self.rows.len().saturating_sub(1);
            // A page is the rows that fit, less one.
            let page = self
                .table
                .as_ref()
                .map(|table| {
                    let height = table
                        .read(cx)
                        .vertical_scroll_handle
                        .0
                        .borrow()
                        .base_handle
                        .bounds()
                        .size
                        .height;
                    ((f32::from(height) / 30.).floor() as usize).saturating_sub(1)
                })
                .unwrap_or(10)
                .max(1);
            let index = match (key, selected) {
                ("up", Some(i)) => i.saturating_sub(1),
                ("down", Some(i)) => (i + 1).min(last),
                ("pageup", Some(i)) => i.saturating_sub(page),
                ("pagedown", Some(i)) => (i + page).min(last),
                ("end", _) => last,
                _ => 0,
            };
            // Category headings are not selectable: step past them in the move's direction.
            let forward = matches!(key, "down" | "pagedown" | "home");
            let index = if forward {
                (index..self.rows.len()).find(|i| self.rows[*i].section.is_none())
            } else {
                (0..=index.min(last))
                    .rev()
                    .find(|i| self.rows[*i].section.is_none())
            }
            .or_else(|| self.rows.iter().position(|row| row.section.is_none()))
            .unwrap_or(index);
            if let Some(key) = self.rows.get(index).map(|row| row.key.clone()) {
                // Keyboard moves select; they never toggle the selection off.
                // With Shift they take the rows from the anchor on the process
                // list, with Ctrl too besides those picked.
                self.last_select = None;
                let action = if m.shift && self.page == "processes" {
                    Action::Pick(picks::Pick::Range(key, m.control))
                } else {
                    Action::Select(key)
                };
                self.act(action, window, cx);
                if let Some(table) = &self.table {
                    table.update(cx, |state, cx| state.scroll_to_row(index, cx));
                }
            }
            cx.stop_propagation();
            return;
        }
        if matches!(key, "left" | "right")
            && (self.page == "processes"
                || (self.page == "network" && self.connection_view == "apps"))
        {
            if let Some(index) = selected {
                let row = self.rows[index].clone();
                if row.expandable && row.expanded == (key == "left") && self.query.trim().is_empty()
                {
                    self.act(Action::Fold(row.key), window, cx);
                } else {
                    let next = if key == "right" && row.expanded {
                        self.rows.get(index + 1)
                    } else if key == "left" && row.section.is_none() {
                        // From a top-level row, ← goes to its category heading.
                        self.rows[..index].iter().rev().find(|parent| {
                            parent.depth < row.depth || (row.depth == 0 && parent.section.is_some())
                        })
                    } else if key == "left" && row.nested {
                        // From a category heading, to its user's.
                        self.rows[..index]
                            .iter()
                            .rev()
                            .find(|parent| parent.user.is_some())
                    } else {
                        None
                    };
                    if let Some(next) = next {
                        let key = next.key.clone();
                        self.last_select = None;
                        self.act(Action::Select(key), window, cx);
                    }
                }
                cx.stop_propagation();
            }
            return;
        }
        if matches!(key, "enter" | "space")
            && let Some(index) = selected
        {
            let row = self.rows[index].clone();
            if row.section.is_some() {
                self.act(Action::Fold(row.key), window, cx);
            } else if key == "enter" {
                self.activate_row(&row, window, cx);
            }
            cx.stop_propagation();
            return;
        }
        // Ctrl+A picks every row the process list shows, unless text is
        // selected, as Ctrl+C below leaves that to the window.
        if self.page == "processes"
            && key == "a"
            && m.control
            && !m.shift
            && !m.alt
            && !m.platform
            && !gpui_kit::base::TextSelection::has_selection(window, cx)
        {
            self.act(Action::Pick(picks::Pick::All), window, cx);
            cx.stop_propagation();
            return;
        }
        // Ctrl+C copies the selected row's name and Ctrl+Shift+C its
        // details, unless text is selected: the window copies that instead.
        // A process's details are the details pane's, another list's the
        // columns it shows (`list_copy`).
        if list_copy::LISTS.contains(&self.page.as_str())
            && key == "c"
            && m.control
            && !m.alt
            && !m.platform
            && !gpui_kit::base::TextSelection::has_selection(window, cx)
        {
            // Rows picked together copy a line each.
            if self.page == "processes" && self.picking() {
                self.copy_picked(m.shift, window, cx);
                cx.stop_propagation();
                return;
            }
            if let Some(row) = selected
                .and_then(|index| self.rows.get(index))
                .filter(|row| row.section.is_none())
            {
                let action = if m.shift && self.page == "processes" {
                    Action::CopyDetails(row.key.clone())
                } else if m.shift {
                    let Some(details) = self.cells_text(row, cx) else {
                        return;
                    };
                    Action::CopyAs(details, label("actions.copyWhat.details"))
                } else {
                    Action::Copy(row.title.clone(), "actions.copyWhat.name")
                };
                self.act(action, window, cx);
                cx.stop_propagation();
            }
            return;
        }
        if self.page == "processes" && (key == "delete" || (m.alt && !m.shift && key == "e")) {
            self.open_selected_action("end", window, cx);
            if key == "delete" && m.shift {
                self.confirm_dialog(window, cx);
            }
            return;
        }
        if key == "/" && !m.control && !m.alt {
            self.focus_process_search(window, cx);
            cx.stop_propagation();
            return;
        }
        // Typing a letter or digit on the process list starts or extends a search.
        if self.page == "processes"
            && !m.control
            && !m.alt
            && !m.platform
            && !event.is_held
            && let Some(typed) = event.keystroke.key_char.as_deref()
            && typed.chars().count() == 1
            && typed.chars().all(char::is_alphanumeric)
        {
            let query = format!("{}{typed}", self.query);
            self.search.update(cx, |state, cx| {
                state.set_value(query.clone(), window, cx);
                state.focus(window, cx);
            });
            self.query = query;
            self.rebuild_rows(false, cx);
            cx.stop_propagation();
            cx.notify();
        }
    }
    /// Puts `value` on the clipboard and confirms it by `what` it is. Fixture
    /// input must not overwrite the user's clipboard: the text goes to
    /// `inspectLayout.lastCopy` instead.
    fn copy_text(&mut self, value: String, what: String, cx: &mut Context<Self>) {
        if self.options.fixture.is_some() {
            self.data.insert("lastCopy".into(), json!(value));
        } else {
            cx.write_to_clipboard(ClipboardItem::new_string(value));
        }
        self.notify_toast_for(
            widgets::ToastKind::Success,
            tr!("actions.copied", what = what),
            1800,
        );
    }
    /// Ctrl+F and "/": the process search, with its text selected.
    fn focus_process_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.page != "processes" {
            self.act(Action::Page("processes".into()), window, cx);
        }
        self.search.update(cx, |state, cx| state.focus(window, cx));
        window.defer(cx, |window, cx| {
            window.dispatch_action(Box::new(gpui_kit::component::input::SelectAll), cx);
        });
    }
    /// Enter or a double click: what the row's page does with it.
    pub(in crate::frontend) fn activate_row(
        &mut self,
        row: &Row,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match self.page.as_str() {
            "processes" => {
                self.reveal_details();
                cx.notify();
            }
            "startup" => {
                if row.raw["blocked"].is_null() {
                    self.act(
                        Action::Invoke(
                            "set_startup_enabled".into(),
                            json!({
                                "id": row.raw["id"],
                                "name": text(&row.raw, "name"),
                                "enabled": !boolean(&row.raw, "enabled"),
                            }),
                        ),
                        window,
                        cx,
                    );
                }
            }
            // A program's heading folds its connections.
            "network" if row.expandable => {
                self.act(Action::Fold(row.key.clone()), window, cx);
            }
            _ => {
                if row.raw["pid"].as_u64().is_some_and(|pid| pid != 0) {
                    self.act(
                        Action::Preference("revealProcess".into(), json!({"pid": row.raw["pid"]})),
                        window,
                        cx,
                    );
                }
            }
        }
    }
    pub(in crate::frontend) fn modifiers_changed(
        &mut self,
        event: &ModifiersChangedEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let paused = event.modifiers.control
            && matches!(self.page.as_str(), "processes" | "performance")
            && self.modal.is_none()
            && !self.search.read(cx).focus_handle(cx).is_focused(window);
        self.set_control_paused(paused, window, cx);
    }
    fn set_control_paused(&mut self, paused: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.control_paused != paused {
            self.control_paused = paused;
            self.chart_clock
                .borrow_mut()
                .set_paused(self.paused || paused);
            self.request(
                "set_paused",
                json!({"paused":self.paused||paused}),
                None,
                window,
                cx,
            );
        }
    }
    pub(in crate::frontend) fn begin_window_pick(&mut self, cx: &mut Context<Self>) {
        self.drop_menu(cx);
        self.picking_window = true;
        self.pending_window_pick = None;
        if self.options.fixture.is_none() {
            crate::platform::start_window_picker(&self.host);
        }
        cx.notify();
    }
    pub(in crate::frontend) fn cancel_window_pick(&mut self, cx: &mut Context<Self>) {
        if !self.picking_window && self.pending_window_pick.is_none() {
            return;
        }
        self.picking_window = false;
        self.pending_window_pick = None;
        if self.options.fixture.is_none() {
            crate::platform::cancel_window_picker(&self.host);
        }
        cx.notify();
    }
    fn find_picked_process(&self, pid: u64, create_time: Option<i64>) -> Option<Value> {
        values(&self.snapshot["processes"])
            .iter()
            .find(|p| {
                p["pid"].as_u64() == Some(pid)
                    && match (create_time, p["createTime"].as_i64()) {
                        (Some(expected), Some(actual)) if actual > 0 => actual == expected,
                        _ => true,
                    }
            })
            .cloned()
    }
    pub(in crate::frontend) fn window_picked(
        &mut self,
        event: &Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.picking_window = false;
        match text(event, "state") {
            "picked" => {
                let notice = label("shell.pickWindow.dragNotice");
                self.ui.toasts.retain(|toast| toast.text != notice);
                let Some(pid) = event["pid"].as_u64().filter(|pid| *pid != 0) else {
                    cx.notify();
                    return;
                };
                let create_time = event["createTime"].as_i64();
                self.act(Action::CloseOverlay, window, cx);
                if let Some(process) = self.find_picked_process(pid, create_time) {
                    self.pending_window_pick = None;
                    self.act(Action::Page("processes".into()), window, cx);
                    self.reveal(&process, window, cx);
                    self.focus.focus(window, cx);
                } else if self.options.fixture.is_none() {
                    self.pending_window_pick = Some((pid, create_time));
                    self.act(Action::Page("processes".into()), window, cx);
                    self.host
                        .state::<AppState>()
                        .sampler
                        .send(crate::sampler::Control::Refresh);
                } else {
                    self.notify_toast(
                        widgets::ToastKind::Info,
                        tr!("processes.pidExited", pid = pid),
                    );
                }
            }
            "clicked" => {
                self.notify_toast(
                    widgets::ToastKind::Info,
                    label("shell.pickWindow.dragNotice"),
                );
            }
            _ => {}
        }
        cx.notify();
    }
}
