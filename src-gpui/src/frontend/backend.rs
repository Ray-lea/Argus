use super::command_backend::DispatchOutcome;
use super::dialogs::ModalKind;
use super::*;
use crate::app_command::{
    AppCommand, AppReply, HostActionError, PendingCommand, RequestMeta, UiCommand,
};
use crate::native_runtime::{HostEvent, WindowPickOutcome};

mod admission;
mod failure_texts;
pub(in crate::frontend) mod settings_edit;
mod settings_reply;
mod task_manager;
pub(super) use task_manager::{TASK_MANAGER_FADE, TaskManagerActivation};

use admission::Admission;
use settings_edit::{Quit, SettingsEdit};

fn navigation_row<'a>(
    rows: &'a [Row],
    key: &str,
    selected: Option<usize>,
    page: impl FnOnce() -> usize,
) -> Option<&'a Row> {
    let last = rows.len().checked_sub(1)?;
    let index = match (key, selected) {
        ("up", Some(i)) => i.saturating_sub(1),
        ("down", Some(i)) => i.saturating_add(1),
        ("pageup", Some(i)) => i.saturating_sub(page()),
        ("pagedown", Some(i)) => i.saturating_add(page()),
        ("end", _) => last,
        _ => 0,
    }
    .min(last);
    // At a folded edge, stay at the last selectable row in that direction.
    // Wrapping to the other end would extend a Shift selection across the list.
    let selectable = |row: &&Row| row.section.is_none();
    if matches!(key, "down" | "pagedown" | "home") {
        rows[index..]
            .iter()
            .find(selectable)
            .or_else(|| rows[..index].iter().rfind(selectable))
    } else {
        rows[..=index]
            .iter()
            .rfind(selectable)
            .or_else(|| rows[index + 1..].iter().find(selectable))
    }
}

/// The name a service's notices give it: the display name the menu passed
/// along, else the key name.
fn service_name(meta: &RequestMeta) -> String {
    match meta.display.as_deref() {
        Some(display) if !display.is_empty() => display.to_owned(),
        _ => meta.target_name.clone().unwrap_or_default(),
    }
}

/// The reads the pages repeat to keep external state current (`poll_page`
/// and the like), as opposed to what an action or a control asks for.
pub(in crate::frontend) fn polled(command: &str) -> bool {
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
            | "ai_access_status"
            | "update_status"
            | "rule_stats"
    )
}

impl Desktop {
    /// Argus acts with administrator rights: elevated itself, or through a
    /// running privileged service authorized for this account.
    pub(in crate::frontend) fn privileged(&self) -> bool {
        let service = self.held.privilege.get();
        self.held.info.elevated || service.is_some_and(widgets::service_connected)
    }

    /// Whether a request for `answer` is in flight.
    pub(in crate::frontend) fn awaits(&self, answer: &Answer) -> bool {
        self.pending
            .values()
            .any(|pending| pending.cache.as_ref() == Some(answer))
    }

    pub(in crate::frontend) fn request(
        &mut self,
        command: AppCommand,
        cache: Option<Answer>,
        meta: RequestMeta,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let awaited = cache.as_ref().is_some_and(|key| self.awaits(key));
        match admission::admit(cache.as_ref(), awaited, command.is_main_thread()) {
            Admission::Send => {}
            Admission::Queue => {
                self.settings_queue.push(command, meta);
                return;
            }
            Admission::Skip => return,
        }
        let pending_cmd = command.pending();
        let standing = command_backend::Standing {
            cached: cache.as_ref().is_some_and(|key| self.held.has(key)),
            skipped: &mut self.trace.skipped_request,
        };
        match self.backend.dispatch(command, &meta, standing, cx) {
            DispatchOutcome::Handled => {
                // A fixture skips "Run new task" without sending it; the
                // control's later `resolve` completes this same request, so
                // keep its metadata (not a default one made up at resolve).
                if self.options.fixture.is_some()
                    && matches!(&pending_cmd, PendingCommand::Unit("run_task"))
                {
                    self.next_request += 1;
                    let id = self.next_request;
                    self.pending.insert(
                        id,
                        Pending {
                            command: pending_cmd,
                            cache: None,
                            meta,
                        },
                    );
                }
            }
            DispatchOutcome::Immediate(result) => {
                self.next_request += 1;
                let id = self.next_request;
                self.pending.insert(
                    id,
                    Pending {
                        command: pending_cmd,
                        cache,
                        meta,
                    },
                );
                if window.window_handle() == self.main_window {
                    self.complete(id, result, window, cx);
                } else {
                    self.in_main(
                        move |this, window, cx| this.complete(id, result, window, cx),
                        cx,
                    );
                }
            }
            DispatchOutcome::Deferred(task) => {
                self.next_request += 1;
                let id = self.next_request;
                self.pending.insert(
                    id,
                    Pending {
                        command: pending_cmd,
                        cache,
                        meta,
                    },
                );
                // The answer comes through the main window: the one the
                // command was asked in may have closed by then.
                let main = self.main_window;
                cx.spawn(async move |this, cx| {
                    let result = task.await;
                    let _ = main.update(cx, |_, window, cx| {
                        let _ = this.update(cx, |this, cx| {
                            this.complete(id, result, window, cx);
                        });
                    });
                })
                .detach();
            }
        }
    }
    pub(in crate::frontend) fn complete(
        &mut self,
        id: u64,
        result: Result<AppReply, HostActionError>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let settings = self
            .pending
            .get(&id)
            .is_some_and(|pending| pending.cache == Some(Answer::Settings));
        self.complete_reply(id, result, window, cx);
        if settings {
            self.send_queued_settings(window, cx);
        }
    }

    /// Sends the settings commands that waited for the one in flight
    /// ([`admission`]), in the order they were made: each in turn, as the
    /// one before has answered. A command that answers at once (or that a
    /// fixture does not carry out) lets the next go straight away.
    fn send_queued_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        while !self.awaits(&Answer::Settings) {
            match self.settings_queue.next(&self.held.settings.settings) {
                None => return,
                Some(Ok((command, meta))) => {
                    self.request(command, Some(Answer::Settings), meta, window, cx);
                }
                Some(Err(held)) => self.already_held(held, window, cx),
            }
        }
    }

    /// A change to a group of settings found them holding it already as it
    /// was sent (`settings_edit::Held`): a rule for the program asked for is
    /// shown in place of a new one. A rule asked for while a command was in
    /// flight is opened now, from the rules held.
    fn already_held(
        &mut self,
        held: settings_edit::Held,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match held {
            settings_edit::Held::Same => {}
            settings_edit::Held::Rule(id) => self.show_rule(id, cx),
            settings_edit::Held::Open(name) => self.add_rule_for(&name, window, cx),
        }
    }

    /// Saves a change to a group of settings that one command saves as a
    /// whole (`settings_edit`): the command is made from the settings held
    /// as it is sent, so that a change to the group still waiting before it
    /// stays made.
    pub(in crate::frontend) fn edit_settings(
        &mut self,
        edit: SettingsEdit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let in_flight = self.awaits(&Answer::Settings);
        match self
            .settings_queue
            .ask(edit, &self.held.settings.settings, in_flight)
        {
            Some(Ok(command)) => self.request(
                command,
                Some(Answer::Settings),
                RequestMeta::default(),
                window,
                cx,
            ),
            Some(Err(held)) => self.already_held(held, window, cx),
            None => {}
        }
    }

    /// Quits, as the host asked, once the settings changes made before are
    /// saved: the command in flight has answered, and so have those that
    /// waited their turn, each sent as the one before answered. Asked again
    /// until then (`notifications` and the tick), for `QUIT_WAIT` at most.
    pub(in crate::frontend) fn quit_when_settled(&mut self, cx: &mut Context<Self>) {
        // The host only sets an exit code after accepting a real quit.
        // Hide synchronously before waiting for writes; a fade would need
        // more presentation frames while the UI thread is shutting down.
        if self.quit_asked.is_none()
            && let Some(main) = self.host.get_window("main")
            && let Ok(hwnd) = main.hwnd()
            && main.is_visible().unwrap_or(false)
        {
            use windows::Win32::UI::WindowsAndMessaging::{SW_HIDE, ShowWindow};
            unsafe {
                let _ = ShowWindow(hwnd, SW_HIDE);
            }
        }
        let asked = *self.quit_asked.get_or_insert_with(Instant::now);
        let in_flight = self.awaits(&Answer::Settings);
        // Cores just chosen for a rule are on their way there.
        let waiting = self.settings_queue.waiting() + usize::from(self.rules.unsaved());
        match settings_edit::quit(in_flight, waiting, asked.elapsed()) {
            Quit::Wait => {}
            Quit::Now => cx.quit(),
            Quit::Leave => {
                // Monitor changes wait on their own, merged.
                let monitors = self.monitor_changes_waiting();
                argus_core::diagnostics::warn(
                    "quit before settings were saved",
                    format!(
                        "in_flight={in_flight}; waiting={waiting}; monitor_changes_waiting={monitors}"
                    ),
                );
                cx.quit();
            }
        }
    }

    fn complete_reply(
        &mut self,
        id: u64,
        result: Result<AppReply, HostActionError>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(pending) = self.pending.remove(&id) else {
            return;
        };
        // A poll already in flight at write completion cannot confirm the change.
        // Admission coalesced the post-write poll, so replace that older read now.
        if pending.cache == Some(Answer::Startup)
            && !self.table_chrome.startup_order.accept_read(id)
        {
            if self.nav.page == Page::Startup {
                self.poll_page(window, cx);
            }
            return;
        }
        if pending.cache == Some(Answer::SmuSample)
            && pending
                .meta
                .generation
                .is_some_and(|generation| generation != u64::from(self.held.smu_samples.asked()))
        {
            cx.notify();
            return;
        }
        if pending.cache == Some(Answer::Inspector) {
            // A stacked confirmation covers the Inspector without closing it.
            // Its opening remains the owner of the in-flight read.
            let Some(modal) = self
                .overlay
                .modal
                .iter()
                .chain(&self.overlay.below)
                .find(|modal| modal.kind == ModalKind::Inspector)
            else {
                return;
            };
            let kind = serde_json::from_value(modal.args["tab"].clone()).unwrap_or_default();
            if pending.meta.inspector_opening != Some(modal.id) {
                self.read_inspector(kind, window, cx);
                return;
            }
            if pending.meta.generation != Some(self.overlay.inspector_generation) {
                return;
            }
            if let Ok(AppReply::Inspection(report)) = &result
                && (report.request.kind != kind
                    || modal.args["pid"].as_u64() != Some(report.request.pid as u64)
                    || modal.args["createTime"].as_i64() != Some(report.request.create_time.0))
            {
                self.read_inspector(kind, window, cx);
                return;
            }
        }
        if pending.cache == Some(Answer::Lockers)
            && !self.accept_locker_reply(pending.meta.generation, window, cx)
        {
            return;
        }
        if matches!(pending.command, PendingCommand::WatchProcess { .. })
            && pending.meta.generation.unwrap_or(0) != self.perf.watch_generation.unwrap_or(0)
        {
            return;
        }
        // The history page keeps its answers itself.
        if self.history_complete(
            &pending.command,
            pending.cache.as_ref(),
            &pending.meta,
            &result,
            window,
            cx,
        ) {
            return;
        }
        match result {
            Ok(AppReply::Services(list)) => {
                let list: Vec<Arc<argus_core::services::ServiceInfo>> =
                    list.into_iter().map(Arc::new).collect();
                if !self.set_services(list) {
                    return;
                }
                self.rebuild_rows(self.holds_order(), cx);
            }
            Ok(AppReply::Startup(list)) => {
                let list: Vec<Arc<argus_core::startup::StartupItem>> =
                    list.into_iter().map(Arc::new).collect();
                if !self.set_startup(list) {
                    return;
                }
                if self.nav.page == Page::Startup {
                    self.rebuild_rows(true, cx);
                }
            }
            Ok(AppReply::Connections(list)) => {
                // The rows are built off the UI thread from the shared list
                // and installed when ready; an identical read changes nothing.
                let list: Vec<Arc<argus_core::connections::Connection>> =
                    list.into_iter().map(Arc::new).collect();
                if self.set_connections(list) {
                    self.refresh_connections(cx);
                }
                return;
            }
            Ok(reply) => {
                // Read off this thread, it may predate a theme or language
                // chosen here since (`settings_reply`).
                let reply = match reply {
                    AppReply::Settings(view) => AppReply::Settings(
                        settings_reply::with_appearance_of(view, &self.host.settings().get()),
                    ),
                    reply => reply,
                };
                let cmd_name = pending.command.command_name();
                // Polling keeps external state current; identical read results do
                // not invalidate the process table or the rest of the desktop.
                if polled(cmd_name)
                    && let Some(key) = pending.cache.as_ref()
                    && self.held.says_the_same(key, &reply)
                {
                    return;
                }
                let is_settings_reply = matches!(reply, AppReply::Settings(_));
                let settings = pending.cache == Some(Answer::Settings)
                    || (pending.command.is_setter() && is_settings_reply);
                if let Some(key) = pending.cache.as_ref() {
                    self.held.keep(key, &reply);
                }
                if let PendingCommand::WatchProcess { op } = &pending.command {
                    self.perf.watch_error = None;
                    self.held.keep(&Answer::ProcessWatch, &reply);
                    // The lanes draw the run the answer names.
                    self.watch_sync_run();
                    if self.nav.page == Page::History
                        && self.perf.history.source() == pages::history::Source::Watch
                    {
                        self.load_history(window, cx);
                    }
                    if *op == "start" {
                        self.set_history_page(pages::history::Source::Watch);
                        self.act(FrontendAction::Page(Page::History), window, cx);
                    }
                }
                if is_settings_reply {
                    self.held.keep(&Answer::Settings, &reply);
                }
                // The monitors follow their settings wherever those changed,
                // with changes made meanwhile still shown and sent next.
                if settings {
                    self.settings_queue
                        .apply_monitor_patches(&mut self.held.settings.settings);
                    self.send_queued_monitor_changes(window, cx);
                    self.sync_monitors(Some(window), cx);
                }
                if cmd_name == "set_startup_enabled"
                    && let Some(key) = &pending.meta.startup_id
                {
                    self.table_chrome
                        .startup_order
                        .written(key, self.next_request);
                }
                self.command_completed(&pending.command, &pending.meta, &reply, window, cx);
                if self.nav.page == Page::Network {
                    // Its rows follow the list, its owners and how the page
                    // shows them: rebuilt only when one of those changed.
                    self.refresh_connections(cx);
                } else {
                    self.rebuild_rows(self.holds_order(), cx);
                }
            }
            Err(error) => {
                if pending.cache == Some(Answer::Settings) {
                    let mut rejected_thresholds = None;
                    let restored_monitor = match pending.command.command_name() {
                        "set_desktop_monitor" => {
                            self.held.settings.settings.desktop_monitor =
                                self.host.settings().get().desktop_monitor;
                            true
                        }
                        "set_taskbar_monitor" => {
                            self.held.settings.settings.taskbar_monitor =
                                self.host.settings().get().taskbar_monitor;
                            true
                        }
                        "set_thresholds" => {
                            rejected_thresholds = Some(std::mem::replace(
                                &mut self.held.settings.settings.thresholds,
                                self.host.settings().get().thresholds,
                            ));
                            true
                        }
                        _ => false,
                    };
                    self.settings_queue
                        .apply_monitor_patches(&mut self.held.settings.settings);
                    self.send_queued_monitor_changes(window, cx);
                    if let Some(previous) = rejected_thresholds {
                        self.restore_limit_boxes(&previous, window, cx);
                    }
                    if restored_monitor {
                        self.sync_monitors(Some(window), cx);
                    }
                }
                let message = match &error {
                    HostActionError::Message(msg) => msg.clone(),
                    _ => self.action_error(
                        pending.command.command_name(),
                        pending.command.pid(),
                        &pending.meta,
                        &error,
                    ),
                };
                if matches!(
                    pending.command,
                    PendingCommand::WatchProcess { op: "status" }
                ) {
                    self.perf.watch_error = Some(message);
                    cx.notify();
                    return;
                }
                self.command_failed(&pending.command, &pending.meta, &error, message, window, cx);
            }
        }
        if self.overlay.modal.is_some() {
            window.refresh();
        }
        if self.nav.page == Page::History && (self.nav.page_enter_pending || self.page_entering(cx))
        {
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
        for event in self.host.drain() {
            let started = Instant::now();
            let trace_name = event.trace_name();
            // What ran, for the frame trace only.
            let what = gpui_kit::gpui::profiler::phase_trace_enabled()
                .then(|| match &event {
                    HostEvent::TestControl(value) => value.as_object().map(|control| {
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
            match event {
                HostEvent::UpdateStatus(status) => {
                    changed |= self.held.updates.get() != Some(&status);
                    self.held.updates = held::Heard::Told(status);
                    self.follow_update_check(window, cx);
                    self.refresh_tray(cx);
                }
                HostEvent::ThemeChanged { dark } => {
                    self.set_theme(dark, window, cx);
                }
                HostEvent::LanguageChanged => {
                    changed = true;
                    self.restyle_monitors(cx);
                    self.restyle_rules(cx);
                    self.restyle_editor(cx);
                }
                HostEvent::Blur => {
                    self.set_control_paused(false, window, cx);
                    self.hotkey_blur(window, cx);
                }
                HostEvent::Restored(info) => self.restored(&info, window, cx),
                HostEvent::HotkeyChanged => self.hotkey_changed(window, cx),
                HostEvent::ShowUpdate => self.open_dialog("update", json!({}), window, cx),
                HostEvent::CloseQuits(monitors) => self.close_quits(monitors, window, cx),
                HostEvent::TrayPanel(anchor) => {
                    self.tray_flyout(super::tray::Kind::Panel, anchor, window, cx)
                }
                HostEvent::TrayCard { open, anchor } => self.tray_card(open, anchor, window, cx),
                // Another window took the foreground from a panel that did not
                // take it (one opened from the hidden icons flyout).
                HostEvent::TrayDismiss => self.close_tray_panel(cx),
                HostEvent::DesktopMonitor(event) => self.desktop_monitor_event(&event, window, cx),
                HostEvent::TaskbarMonitor(anchor) => self.taskbar_monitor_event(anchor, window, cx),
                HostEvent::TaskbarCard(open) => self.taskbar_card(open, window, cx),
                // The card of the readings with no room and the monitor's
                // panel list them anew.
                HostEvent::TaskbarCut => self.refresh_tray(cx),
                // The settings page offers the offset anew.
                HostEvent::TaskbarReach => changed = true,
                // The strip over the monitor being moved follows it.
                HostEvent::TaskbarAdjust => self.taskbar_adjusted(window, cx),
                HostEvent::TrayWarm { soon } => self.schedule_tray_warm(soon, window, cx),
                HostEvent::FilesDropped(paths) => {
                    changed = true;
                    self.accept_file_paths(paths, window, cx);
                }
                HostEvent::TaskManagerReady => self.task_manager_requested(window, cx),
                HostEvent::WindowPicked(outcome) => {
                    changed = true;
                    self.window_picked(&outcome, window, cx);
                }
                HostEvent::TestControl(value) => self.test_control(&value, window, cx),
                HostEvent::SettingsNotSaved { command, error } => {
                    self.settings_not_saved(command, error, window, cx);
                }
                HostEvent::HistoryNotSaved(failure) => {
                    self.history_not_saved(failure, window, cx);
                }
                HostEvent::HistorySavingChanged => self.history_saving_changed(window, cx),
            }
            super::trace_work(trace_name, what.as_deref(), started);
        }
        if self.host.exit_code().is_some() {
            self.quit_when_settled(cx);
            return;
        }
        if self.options.fixture.is_none() {
            let latest = self.host.latest().0.read().unwrap().clone();
            if let Some(snapshot) = latest
                && snapshot.seq != self.sequence
                && !self.snapshot_pending
            {
                self.snapshot_pending = true;
                let epoch = self.process.rows_epoch;
                let language = argus_core::i18n::revision();
                let processes =
                    self.nav.page == Page::Processes && !self.defer_process_rows(window);
                // The list the column widths measure, now and then.
                let measure = if processes {
                    self.width_source(Some(tables::WIDTH_ROWS_EVERY))
                } else {
                    None
                };
                let (sort, descending) = self.process.sorts.processes;
                let options = processes.then(|| {
                    (
                        self.process.view,
                        self.process.query.clone(),
                        sort,
                        descending,
                        self.process.expanded.clone(),
                        self.process.search_folds.clone(),
                        self.process.tree_expanded.clone(),
                        self.process.sections.clone(),
                        self.hosted_services(),
                        self.visibility_rules(Page::Processes),
                        self.user_grouping(),
                        self.process.user_folds.clone(),
                        self.featured_filter(),
                        self.type_grouping(),
                    )
                });
                let leak_filter = self.leak_filter();
                let task = cx.background_executor().spawn(async move {
                    let leak_annotations =
                        super::leaks::LeakAnnotations::compute(&snapshot, &leak_filter);
                    let start = Instant::now();
                    let rows = options.map(|options| {
                        let users = model::UserGroups::grouping(&snapshot.sessions, options.10);
                        model::process_listing(
                            &snapshot,
                            model::ProcessOptions {
                                mode: options.0,
                                query: &options.1,
                                sort: options.2,
                                descending: options.3,
                                expanded: &options.4,
                                search_folds: &options.5,
                                tree_expanded: &options.6,
                                sections: &options.7,
                                hosted: &options.8,
                                visibility: options.9.as_ref(),
                                featured: options.12.as_ref(),
                                users: users.as_ref(),
                                user_folds: &options.11,
                                type_grouping: options.13,
                                open: false,
                            },
                        )
                    });
                    let open = measure.map(|source| source.build(&snapshot));
                    (
                        snapshot,
                        leak_annotations,
                        rows,
                        open,
                        start.elapsed().as_micros() as u64,
                    )
                });
                cx.spawn_in(window, async move |this, cx| {
                    let (snapshot, leak_annotations, rows, open, group_us) = task.await;
                    let _ = this.update_in(cx, |this, window, cx| {
                        let started = Instant::now();
                        this.snapshot_pending = false;
                        this.work.background_group_us += group_us;
                        let (rows, open) = if epoch == this.process.rows_epoch
                            && language == argus_core::i18n::revision()
                        {
                            (rows, open)
                        } else {
                            (None, None)
                        };
                        let prev_state = this
                            .snapshot
                            .as_deref()
                            .and_then(|s| s.hardware.cpu_sensors.as_ref().map(|c| c.state));
                        let next_state = snapshot.hardware.cpu_sensors.as_ref().map(|c| c.state);
                        let full = this.snapshot.is_none() || prev_state != next_state;
                        this.accept_snapshot_prepared(
                            snapshot,
                            leak_annotations,
                            rows,
                            open,
                            window,
                            cx,
                        );
                        this.history_sampled(window, cx);
                        // The monitors first: the card of the readings the
                        // taskbar monitor has no room for shows its values.
                        this.refresh_monitors(cx);
                        this.refresh_tray(cx);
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
        if self.snapshot.is_some() && !self.first_frame {
            self.first_frame = true;
            self.first_frame_at = Some(Instant::now());
            crate::graphics_startup::first_snapshot(window);
            crate::language_plugins::first_snapshot(window);
            // An administrator start counts as succeeded once data is on screen.
            crate::admin::painted();
            if self.host.app().task_manager_start || self.task_manager.pending {
                self.task_manager_requested(window, cx);
            }
        }
        self.check_welcome(window, cx);
        if changed {
            cx.notify();
        }
    }
    pub(in crate::frontend) fn accept_snapshot(
        &mut self,
        snapshot: Arc<argus_core::Snapshot>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let leaks = super::leaks::LeakAnnotations::compute(&snapshot, &self.leak_filter());
        self.accept_snapshot_prepared(snapshot, leaks, None, None, window, cx);
        // Fixture samples feed the monitors and open flyout in the same order as live ones.
        self.refresh_monitors(cx);
        self.refresh_tray(cx);
    }

    /// List data arrives through its own command/row notifications. A sample
    /// only changes the uncached status bar on these pages; the rules window
    /// follows every one. Only a change of sensor state, an open dialog, menu
    /// or drag, and a hidden window draw everything.
    pub(in crate::frontend) fn notify_snapshot(
        &self,
        full: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.notify_rules(cx);
        self.notify_editor(cx);
        let status_only = matches!(
            self.nav.page,
            Page::Services
                | Page::Startup
                | Page::Network
                | Page::Components
                | Page::About
                | Page::History
                | Page::Settings
        );
        let visible = self.host.get_window("main").is_some_and(|window| {
            window.is_visible().unwrap_or(false) && !window.is_minimized().unwrap_or(false)
        });
        let quiet = !full
            && visible
            && self.overlay.modal.is_none()
            && self.overlay.popup.is_none()
            && self.nav.drag.is_none();
        if quiet && status_only {
            window.request_view_redraw(cx.entity_id());
        } else if quiet && self.has_region(regions::RegionKind::Page) {
            // The sample shows in the page, with the regions inside it, and in
            // the status bar. The toolbar and the navigation read none of it:
            // they replay.
            if self.nav.page == Page::Processes {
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
        snapshot: Arc<argus_core::Snapshot>,
        leaks: super::leaks::LeakAnnotations,
        rows: Option<model::ProcessListing>,
        open: Option<tables::WidthRows>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.charts.clock.borrow_mut().accept(
            snapshot.timestamp as f64,
            self.interval as f64,
            Instant::now(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs_f64()
                * 1000.,
        );
        self.sequence = if snapshot.seq != 0 {
            snapshot.seq
        } else {
            self.sequence + 1
        };
        let icon_ids = snapshot
            .processes
            .iter()
            .flat_map(|process| {
                [
                    process.icon,
                    process.web_view.as_ref().and_then(|w| w.host_icon),
                ]
                .into_iter()
                .flatten()
                .chain(process.artwork.iter().flat_map(|a| a.ids()))
            })
            .collect();
        self.process
            .icons
            .borrow_mut()
            .synchronize(icon_ids, |id| self.icon_png(id), window, cx);
        let start = Instant::now();
        self.charts.timeline.push(&snapshot, self.interval as f64);
        self.perf.unit_history.push(&snapshot);
        self.perf
            .pinned_samples
            .retain(|unit, _| self.perf.unit_history.contains_unit(unit));
        self.perf
            .gpu_unit_focus
            .retain(|gpu_key, focus| match focus {
                crate::frontend::state::GpuUnitFocus::Compute
                | crate::frontend::state::GpuUnitFocus::Memory => {
                    self.perf.unit_history.has_gpu(gpu_key)
                }
                crate::frontend::state::GpuUnitFocus::Engine(engine) => self
                    .perf
                    .unit_history
                    .contains_unit(&argus_view_logic::unit_history::PerformanceUnit::GpuEngine(
                        gpu_key.clone(),
                        engine.clone(),
                    )),
            });
        self.charts.sensor_layout.observe(&snapshot.hardware);
        self.work.timeline_us += start.elapsed().as_micros() as u64;
        self.reconcile_disks(&snapshot.hardware.disks);
        let previous = self.snapshot.replace(snapshot);
        if previous.is_none() {
            crate::startup_timeline::mark(crate::startup_timeline::Step::FirstSnapshotAccepted);
        }
        self.refresh_device_picker_after_snapshot(previous.as_deref());
        self.process.leaks = Arc::new(leaks);
        self.notice_service_stop(
            previous
                .as_deref()
                .and_then(|s| s.hardware.cpu_sensors.as_ref().map(|c| c.state.as_str())),
        );
        // New processes are tinted for a few samples.
        let start_up = previous.is_none();
        let seen = std::mem::take(&mut self.process.first_seen);
        self.process.first_seen = self
            .snapshot
            .as_deref()
            .map(|s| s.processes.as_slice())
            .unwrap_or_default()
            .iter()
            .map(|p| {
                let id = p
                    .instance_key
                    .clone()
                    .unwrap_or_else(|| Arc::from(model::identity(p)));
                let first = if start_up {
                    0
                } else {
                    seen.get(&id).copied().unwrap_or(self.sequence)
                };
                (id, first)
            })
            .collect();
        if start_up && self.prefs.get("expandTreeOnStart", false) {
            if let Some(snapshot) = self.snapshot.as_deref() {
                self.process.tree_expanded = model::tree_parents(&snapshot.processes);
            }
        } else {
            self.process
                .tree_expanded
                .retain(|key| self.process.first_seen.contains_key(key.as_str()));
        }
        // An app of one process unfolds by its process's key (to its
        // windows), in its user's group when the list has them: forget it
        // once the process is gone. App keys stay.
        self.process.expanded.retain(|key| {
            let (key, _) = model::split_scope(key);
            key.starts_with("g:") || self.process.first_seen.contains_key(key)
        });
        self.process.search_folds.retain(|key| {
            let (key, _) = model::split_scope(key);
            key.starts_with("g:") || self.process.first_seen.contains_key(key)
        });
        self.history_learn_kinds();
        // A group gains and loses members, a selected process exits.
        self.sync_extra_counters();
        if self.nav.page == Page::Processes {
            // Recheck after the background work. A restore may have occurred
            // since the decision to skip preparation.
            if rows.is_none() && self.defer_process_rows(window) {
                self.process.rows_deferred = true;
                return;
            }
            // The list the column widths measure: built with the rows off
            // the UI thread when it was due, else here with each sample that
            // brought no rows (test samples, or rows dropped as stale).
            match open {
                Some(open) => self.keep_width_rows(open),
                None if rows.is_none() => self.refresh_width_rows(Some(Duration::ZERO), cx),
                None => {}
            }
            self.rebuild_rows_prepared(self.holds_order(), rows, cx);
        } else if self.nav.page == Page::Network {
            // Connections take their owners' names and icons from the sample:
            // rebuilt off the UI thread, and only when those changed.
            self.refresh_connections(cx);
        }
        if let Some((pid, create_time)) = self.process.pending_window_pick.take() {
            if let Some(process) = self.find_picked_process(pid, create_time) {
                if self.nav.page != Page::Processes {
                    self.act(FrontendAction::Page(Page::Processes), window, cx);
                }
                self.reveal(&process, window, cx);
                self.nav.focus.focus(window, cx);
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
            && row.member_count() > 0
            && row.members().all(|member| {
                let fallback;
                let id = match member.instance_key.as_deref() {
                    Some(id) => id,
                    None => {
                        fallback = model::identity(member);
                        &fallback
                    }
                };
                self.process
                    .first_seen
                    .get(id)
                    .is_some_and(|first| *first != 0 && self.sequence.saturating_sub(*first) < 3)
            })
    }
    /// How often the visible page re-reads its list.
    pub(in crate::frontend) fn poll_interval(&self) -> Duration {
        Duration::from_millis(match self.nav.page {
            Page::Services | Page::Processes => 3000,
            Page::Startup => 10000,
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
        // The text of pages left earlier, shaped again when they are shown.
        window.text_system().release_parked_layouts();
        // The pointer reaching the tray icon makes it again before a click.
        self.release_tray(Some(window), cx);
        // The taskbar preview's DirectWrite state, cached on this thread.
        crate::shell::clear_preview_painter();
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
            (AppCommand::ListServices, Answer::Services),
            (AppCommand::ListStartup, Answer::Startup),
            (AppCommand::ListConnections, Answer::Connections),
        ] {
            let read = match cache {
                Answer::Services => self.net_lists.services.is_some(),
                Answer::Startup => self.net_lists.startup.is_some(),
                _ => self.net_lists.connections.is_some(),
            };
            if !read {
                self.request(command, Some(cache), RequestMeta::default(), window, cx);
            }
        }
    }
    pub(in crate::frontend) fn poll_page(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.nav.page {
            Page::Processes => {
                self.request(
                    AppCommand::DesktopShell,
                    Some(Answer::DesktopShell),
                    RequestMeta::default(),
                    window,
                    cx,
                );
                self.request(
                    AppCommand::ListServices,
                    Some(Answer::Services),
                    RequestMeta::default(),
                    window,
                    cx,
                );
                // The process menu's "Debug" follows a debugger installed or removed meanwhile.
                self.request(
                    AppCommand::RegisteredDebugger,
                    Some(Answer::Debugger),
                    RequestMeta::default(),
                    window,
                    cx,
                );
            }
            Page::Services => self.request(
                AppCommand::ListServices,
                Some(Answer::Services),
                RequestMeta::default(),
                window,
                cx,
            ),
            Page::Startup => self.request(
                AppCommand::ListStartup,
                Some(Answer::Startup),
                RequestMeta::default(),
                window,
                cx,
            ),
            Page::Network => self.request(
                AppCommand::ListConnections,
                Some(Answer::Connections),
                RequestMeta::default(),
                window,
                cx,
            ),
            Page::Settings => self.poll_settings(window, cx),
            Page::About => self.poll_about(window, cx),
            Page::History => self.load_history(window, cx),
            _ => {}
        }
    }
    /// The locale key of the search box placeholder on the current page.
    pub(in crate::frontend) fn search_placeholder(&self) -> &'static str {
        match self.nav.page {
            Page::Services => "services.search",
            Page::Startup => "startup.search",
            Page::Network => "connections.search",
            _ => "shell.search.processes",
        }
    }
    /// The notice for a failed request. A process action says first which
    /// process and which action failed (`failure_texts::process_failure`),
    /// then why, unless the cause's sentence says it itself
    /// (`failure_texts::names_what_failed`); a connection, which one.
    pub(in crate::frontend) fn action_error(
        &self,
        command: &str,
        pid: Option<u32>,
        meta: &RequestMeta,
        error: &HostActionError,
    ) -> String {
        let cause = self.action_cause(command, pid, meta, error);
        if let Some(notice) = failure_texts::connection_notice(command, meta, &cause) {
            return notice;
        }
        match failure_texts::process_failure(command) {
            Some(key) if failure_texts::names_what_failed(error) => argus_core::i18n::format(
                key,
                &[
                    ("name", &self.process_name(pid, meta)),
                    ("error", &cause.trim()),
                ],
            ),
            _ => cause,
        }
    }

    /// The process a notice names: as the request named it, the name its
    /// menu, confirmation and success notice show; else as the list shows
    /// it.
    fn process_name(&self, pid: Option<u32>, meta: &RequestMeta) -> String {
        meta.target_name
            .clone()
            .filter(|name| !name.is_empty())
            .or_else(|| self.listed_name(pid?))
            .unwrap_or_default()
    }

    /// A process's name as the list shows it, while it is there.
    pub(in crate::frontend) fn listed_name(&self, pid: u32) -> Option<String> {
        self.snapshot
            .as_deref()?
            .processes
            .iter()
            .find(|p| p.pid == pid)
            .map(model::title)
    }

    /// Why a request failed, for the notices that say what failed themselves
    /// (`actions.<action>.failed` and the like): Windows's or the host's
    /// words, or a text of Argus's own for the cause.
    pub(in crate::frontend) fn action_cause(
        &self,
        command: &str,
        pid: Option<u32>,
        meta: &RequestMeta,
        error: &HostActionError,
    ) -> String {
        // A deletion says what it could not delete and why, in Windows's own
        // words where no text of Argus's tells the cause.
        let deleting = match command {
            "delete_service" => Some("services.delete"),
            "delete_startup_item" => Some("startup.delete"),
            _ => None,
        };
        if let Some(texts) = deleting {
            let name = super::dialogs::deleted_name(command, meta);
            let kind = error.kind();
            let told = if command == "delete_startup_item" {
                startup_failure_kind(meta.scheduled_task, self.held.info.elevated, kind)
            } else {
                kind
            };
            let key = format!("{texts}.error.{told}");
            let message = argus_core::i18n::format(&key, &[("name", &name)]);
            if message != key {
                return message;
            }
            let reason = error
                .localized_message()
                .unwrap_or(std::borrow::Cow::Borrowed(kind))
                .trim()
                .to_owned();
            return argus_core::i18n::format(
                &format!("{texts}.error.generic"),
                &[("name", &name), ("error", &reason)],
            );
        }
        let service = failure_texts::changes_service(command);
        // Which of a service's operations failed, said before the cause.
        let service_failure = service
            .then(|| failure_texts::service_failure(command, meta.service_action))
            .flatten();
        if let Some(message) = error.localized_message() {
            // The cause in Windows's or the host's words.
            if let Some(key) = service_failure {
                let message = message.trim();
                return argus_core::i18n::format(
                    key,
                    &[("name", &service_name(meta)), ("error", &message)],
                );
            }
            return message.into_owned();
        }
        let kind = error.kind();
        // A cause of Argus's own, worded not to repeat the operation.
        if let Some(key) = service_failure
            && let Some(text) = failure_texts::service_cause(kind)
        {
            return argus_core::i18n::format(
                key,
                &[("name", &service_name(meta)), ("error", &text)],
            );
        }
        if let HostActionError::Hotkey(err) = error
            && command.contains("hotkey")
        {
            let value = serde_json::to_value(err).unwrap_or(Value::Null);
            let shortcut = text(&value, "shortcut");
            let issue = text(&value, "issue");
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
                    ("code", &value["code"]),
                ],
            );
            if message != key {
                return message;
            }
        }
        let name = self.process_name(pid, meta);
        if let Some(action) = failure_texts::own_error_texts(command)
            && let Some(result) = failure_texts::format_action_cause(action, kind, &name)
        {
            return result;
        }
        if failure_texts::connection_failure(command).is_some()
            && let Some(result) = failure_texts::connection_cause(kind)
        {
            return result;
        }
        let group = if command == "run_task" {
            Some("tasks.error")
        } else if command == "set_startup_enabled" {
            Some("startup.toggle.error")
        } else if service {
            Some("services.error")
        } else {
            None
        };
        // Services are changed, not ended.
        let name = if service { service_name(meta) } else { name };
        if let Some(group) = group {
            let told = if command == "set_startup_enabled" {
                startup_failure_kind(meta.scheduled_task, self.held.info.elevated, kind)
            } else {
                kind
            };
            let key = format!("{group}.{told}");
            let result = argus_core::i18n::format(&key, &[("name", &name)]);
            if result != key {
                return result;
            }
        }
        // No text of Argus's tells this cause (a failure Windows gave no
        // code for, say): what failed, where the notice names it.
        let unexplained = tr!("app.unexplained");
        if let Some(key) = service_failure {
            return argus_core::i18n::format(key, &[("name", &name), ("error", &unexplained)]);
        }
        // `action_error` names what failed before it.
        if failure_texts::process_failure(command)
            .or(failure_texts::connection_failure(command))
            .is_some()
        {
            return unexplained;
        }
        match failure_texts::own_error_texts(command) {
            // Shown alone (`single_error` without a cause in other words).
            Some(group @ ("dump" | "debug")) => {
                return argus_core::i18n::format(
                    &format!("actions.{group}.failed"),
                    &[("name", &name), ("error", &unexplained)],
                );
            }
            // Its notice names the action (`actions.<action>.failed`).
            Some(_) => return unexplained,
            None => {}
        }
        tr!("app.failed")
    }
    /// Replacing the task cancels the timer on the next page change.
    /// Never trim the working set of a visible window.
    fn schedule_page_reclaim(&mut self, cx: &mut Context<Self>) {
        self.charts.page_reclaim = None;
        // Settings reads the same day indexes to estimate storage. A query
        // on the destination page keeps any index it uses after this cutoff.
        let index_cutoff =
            matches!(self.nav.page, Page::History | Page::Settings).then(Instant::now);
        if index_cutoff.is_none() && self.nav.page != Page::Performance {
            return;
        }
        self.charts.page_reclaim = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(2)).await;
            if this
                .read_with(cx, |this, _| {
                    if this.nav.page != Page::Performance {
                        this.release_inactive_charts();
                    }
                })
                .is_err()
            {
                return;
            }
            cx.background_executor()
                .spawn(async move {
                    if let Some(cutoff) = index_cutoff {
                        argus_core::history::release_indexes_before(cutoff);
                    }
                    crate::memory_pressure::decommit_unused_heaps();
                })
                .await;
        }));
    }

    pub(in crate::frontend) fn act(
        &mut self,
        action: FrontendAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // What the details pane shows may change.
        let shows_details = matches!(
            action,
            FrontendAction::Page(_)
                | FrontendAction::PageInPlace(_)
                | FrontendAction::Select(_)
                | FrontendAction::Pick(_)
                | FrontendAction::Details(_)
        );
        let slides = !matches!(action, FrontendAction::PageInPlace(_));
        match action {
            FrontendAction::Sort(key) => {
                // A column of another page's table orders nothing here.
                if key.page() != self.nav.page {
                    return;
                }
                let descending = match self.sort_of(self.nav.page) {
                    Some(sort) if sort.key == key => !sort.descending,
                    _ => key.descending_first(),
                };
                self.set_sort(tables::Sort { key, descending });
                self.rebuild_rows(false, cx);
            }
            FrontendAction::Page(page) | FrontendAction::PageInPlace(page) => {
                self.process.details_hold = None;
                self.process.treemap_hovered.take();
                if self.nav.page != page {
                    if self.nav.page == Page::Startup {
                        self.table_chrome.startup_order.reset();
                        self.table_chrome.held_order = false;
                    }
                    self.nav.located = None;
                    // The history page's list is another element than the
                    // other pages': the one left never says the pointer left it.
                    if page == Page::History || self.nav.page == Page::History {
                        self.table_chrome.pointer_in_table = false;
                    }
                    self.nav.page_epoch = self.nav.page_epoch.wrapping_add(1);
                    if self.nav.page == Page::History {
                        // Release the table's cached trend pixels and atlas tiles
                        // before the next page starts painting its own trends.
                        charts::release_sparklines(window);
                        if self.options.fixture.is_none() {
                            self.perf.history.release_unused_answers();
                            self.perf.history_parked.release_unused_answers();
                        }
                    }
                    self.schedule_page_reclaim(cx);
                    self.nav.page_direction = if slides {
                        (page.index() as f32 - self.nav.page.index() as f32).signum()
                    } else {
                        0.
                    };
                    self.nav.page_switched = Instant::now();
                    self.nav.page_enter_pending = slides;
                    if !slides {
                        // A new transition adopts its first place.
                        self.nav.mark.get_mut().epoch += 1;
                    }
                    self.overlay.drop_select();
                    // The page left keeps its text shaped for when it comes
                    // back: Settings shaped for tens of milliseconds on each
                    // arrival.
                    window.text_system().park_dropped_layouts();
                }
                self.process
                    .queries
                    .insert(self.nav.page, self.process.query.clone());
                self.nav.page = page;
                crate::memory_report::page(page);
                self.table_chrome.table = self
                    .table_chrome
                    .tables
                    .get(&self.nav.page)
                    .map(|table| table.0.clone());
                self.table_chrome.table_frame = self
                    .table_chrome
                    .tables
                    .get(&self.nav.page)
                    .map(|table| table.1.clone());
                self.prefs.set("page", self.nav.page);
                self.process.query = self
                    .process
                    .queries
                    .get(&self.nav.page)
                    .cloned()
                    .unwrap_or_default();
                self.process.search.update(cx, |s, cx| {
                    s.set_value(self.process.query.clone(), window, cx)
                });
                self.process.search_suggest.reset();
                self.table_chrome.horizontal = 0.;
                self.drop_menu(cx);
                // The network page shows its last rows when they were built for
                // how it shows them now, without building thousands of rows
                // while it enters; newer ones replace them after the entrance.
                if !(self.nav.page == Page::Network && self.show_kept_connections(cx)) {
                    self.rebuild_rows(false, cx);
                }
                self.table_chrome.list.scroll_to(ListOffset {
                    item_ix: 0,
                    offset_in_item: px(0.),
                });
                if self.nav.page == Page::History {
                    self.history_enter();
                }
                self.release_hidden_input_focus(window, cx);
                self.last_poll = Instant::now();
                self.poll_page(window, cx);
            }
            FrontendAction::View(view) => {
                self.release_details(cx);
                self.process.treemap_hovered.take();
                self.process.view = view;
                // Rows picked together in another view drop in one that
                // picks a row at a time: the selected row stays, alone.
                if !view.picks_together() {
                    let focus = self.process_focus().map(str::to_owned);
                    self.end_picks(focus.as_deref());
                }
                self.prefs.set("view", view);
                self.rebuild_rows(false, cx);
            }
            FrontendAction::TreemapMode(mode) => {
                self.process.treemap_hovered.take();
                self.process.treemap_mode = mode;
                self.prefs.set("treemapMode", mode);
                cx.notify();
            }
            FrontendAction::ConnectionView(view) => {
                self.net_lists.connection_view = view;
                self.prefs.set("connectionView", view);
                if self.nav.page == Page::Network {
                    self.refresh_connections(cx);
                }
            }
            FrontendAction::Select(key) => {
                // Only an actual row click toggles selection (see row_click).
                if self.nav.page == Page::Processes {
                    self.process.details_hold = None;
                    self.end_picks((!key.is_empty()).then_some(key.as_str()));
                }
                if key.is_empty() {
                    self.process.selected.remove(&self.nav.page);
                } else {
                    self.process.selected.insert(self.nav.page, key.clone());
                    if self.nav.page == Page::Processes {
                        self.details_track(&key, window, cx);
                    }
                }
            }
            FrontendAction::Pick(pick) => self.pick(pick, window, cx),
            FrontendAction::Fold(key) => {
                if self.nav.page == Page::Network {
                    // A program's connections; every match shows while searching.
                    let Some(app) = key.strip_prefix(lists::APP_PREFIX) else {
                        return;
                    };
                    if self.process.searching_in(self.nav.page) {
                        return;
                    }
                    if !self.net_lists.connection_folds.remove(app) {
                        self.net_lists.connection_folds.insert(app.to_owned());
                    }
                    let mut opened: Vec<_> = self.net_lists.connection_folds.iter().collect();
                    opened.sort();
                    self.prefs.set("openedConnectionApps", opened);
                    self.refresh_connections(cx);
                    return;
                }
                if let Some(group) = key.strip_prefix("u:") {
                    // While searching every match shows: headings cannot fold.
                    if self.process.searching() {
                        return;
                    }
                    self.fold_user(group, !self.process.user_folds.contains(group));
                } else if let Some(section) = key.strip_prefix("s:") {
                    if self.process.searching() {
                        return;
                    }
                    // A category folds in every user's group at once.
                    let section = model::split_scope(section).0;
                    if !self.process.sections.remove(section) {
                        self.process.sections.insert(section.into());
                    }
                    self.prefs.set(
                        "collapsedSections",
                        self.process.sections.iter().collect::<Vec<_>>(),
                    );
                } else if self.process.view == ProcessView::Tree {
                    if let Some(row) = self
                        .process
                        .rows
                        .iter()
                        .find(|row| row.key == key && row.expandable)
                    {
                        self.act(FrontendAction::TreeExpand(key, !row.expanded), window, cx);
                    }
                    return;
                } else {
                    let row = self
                        .process
                        .rows
                        .iter()
                        .find(|row| row.key == key && row.expandable)
                        .cloned();
                    let expanded = row
                        .as_ref()
                        .map_or_else(|| self.process.expanded.contains(&key), |row| row.expanded);
                    // A single-process app row uses its process identity as `row.key`,
                    // whereas a multi-process group uses its `AppKeys` group key.
                    // Keep both forms synchronized so search folds survive membership
                    // transitions between one and multiple processes.
                    let mut related = Vec::new();
                    if let Some(row) = &row {
                        match &row.kind {
                            model::RowKind::Process { snapshot, index } => {
                                if let Some(process) = snapshot.processes.get(*index as usize) {
                                    let visibility = self.visibility_rules(Page::Processes);
                                    let featured = self.featured_filter();
                                    let keys = model::AppKeys::of_shown(&snapshot.processes, |p| {
                                        visibility
                                            .as_ref()
                                            .is_none_or(|rules| !rules.hides_process(p))
                                            && featured
                                                .as_ref()
                                                .is_none_or(|filter| filter.features(p))
                                    });
                                    let app = keys.get(*index as usize);
                                    if !app.is_empty() {
                                        let scoped = match self.user_groups() {
                                            Some(users) => {
                                                model::scoped_key(app, users.id_of(process))
                                            }
                                            None => app.to_owned(),
                                        };
                                        related.push(scoped);
                                    }
                                }
                            }
                            model::RowKind::ProcessGroup {
                                snapshot,
                                indices,
                                group: model::GroupKind::App,
                                ..
                            } => {
                                for &idx in indices {
                                    if let Some(process) = snapshot.processes.get(idx as usize) {
                                        related.push(model::identity(process));
                                    }
                                }
                            }
                            _ => {}
                        }
                    }
                    if expanded {
                        self.process.expanded.remove(&key);
                        for other in &related {
                            self.process.expanded.remove(other);
                        }
                        if self.process.searching() {
                            self.process.search_folds.insert(key);
                            // Automatic user grouping changes the app key on
                            // sign-in and sign-out. Instance keys survive it
                            // without folding the same app for another user.
                            self.process.search_folds.extend(related);
                        }
                    } else {
                        self.process.search_folds.remove(&key);
                        for other in &related {
                            self.process.search_folds.remove(other);
                        }
                        self.process.expanded.insert(key);
                    }
                }
                // Rows unfolded under the pointer join the order it holds.
                self.rebuild_rows(self.holds_order(), cx);
            }
            FrontendAction::TreeExpand(key, expand) => {
                if self.nav.page != Page::Processes
                    || self.process.view != ProcessView::Tree
                    || self.process.searching()
                    || !self
                        .process
                        .rows
                        .iter()
                        .any(|row| row.key == key && row.expandable)
                {
                    return;
                }
                if expand {
                    self.process.tree_expanded.insert(key);
                } else {
                    self.process.tree_expanded.remove(&key);
                }
                self.rebuild_rows(self.holds_order(), cx);
            }
            FrontendAction::TreeExpandAll(expand) => {
                if self.nav.page != Page::Processes
                    || self.process.view != ProcessView::Tree
                    || self.process.searching()
                {
                    return;
                }
                self.process.tree_expanded = if expand {
                    self.snapshot
                        .as_deref()
                        .map_or_else(HashSet::new, |s| model::tree_parents(&s.processes))
                } else {
                    HashSet::new()
                };
                self.rebuild_rows(self.holds_order(), cx);
            }
            FrontendAction::Details(mode) => {
                self.set_details_mode(mode.unwrap_or(self.process.details_mode.next()));
            }
            FrontendAction::Pause => {
                self.paused = !self.paused;
                self.charts
                    .clock
                    .borrow_mut()
                    .set_paused(self.paused || self.control_paused);
                self.request(
                    AppCommand::SetPaused {
                        paused: self.paused || self.control_paused,
                    },
                    None,
                    RequestMeta::default(),
                    window,
                    cx,
                );
            }
            FrontendAction::Interval(ms) => {
                self.interval = ms;
                self.prefs.set("interval", ms);
                self.request(
                    AppCommand::SetInterval { ms },
                    None,
                    RequestMeta::default(),
                    window,
                    cx,
                );
            }
            FrontendAction::Device(device) => {
                // A device opened while hidden from the list returns to it.
                self.reveal_device(&device);
                self.perf.device = device;
                self.prefs.set("perfDevice", &self.perf.device);
                if self.nav.page != Page::Performance {
                    self.act(FrontendAction::Page(Page::Performance), window, cx);
                }
            }
            FrontendAction::CpuMode(mode) => {
                self.perf.cpu_mode = mode;
                self.prefs.set("cpuMode", mode);
                self.perf.cpu_page = DevicePage::Overview;
                self.prefs.set("cpuPage", DevicePage::Overview);
            }
            FrontendAction::CpuPage(page) => {
                self.perf.cpu_page = page;
                self.prefs.set("cpuPage", page);
            }
            FrontendAction::Invoke(cmd) => match cmd {
                UiCommand::SetDesktopMonitor(patch) => self.change_monitor(
                    crate::frontend::monitors::MonitorPatch::Desktop(*patch),
                    window,
                    cx,
                ),
                UiCommand::SetTaskbarMonitor(patch) => self.change_monitor(
                    crate::frontend::monitors::MonitorPatch::Taskbar(*patch),
                    window,
                    cx,
                ),
                other => {
                    if let UiCommand::SetStartupEnabled { id, enabled, .. } = &other
                        && !self.begin_startup_toggle(id, *enabled, window, cx)
                    {
                        return;
                    }
                    let (cmd, meta) = other.into_request();
                    self.request(cmd, None, meta, window, cx);
                }
            },
            FrontendAction::MonitorFormat(monitor, format) => {
                self.choose_format(monitor, format, window, cx);
            }
            FrontendAction::EditMonitor(monitor) => self.turn_editor(monitor, window, cx),
            FrontendAction::Dialog(kind, args) => self.open_dialog(&kind, args, window, cx),
            FrontendAction::Popup(items) => {
                self.open_popup(items, window, cx);
            }
            FrontendAction::Preference(key, value) => self.preference(&key, value, window, cx),
            FrontendAction::FitProcessColumn(key) => self.fit_process_column_now(&key, cx),
            FrontendAction::ProcessColumnsReset => {
                self.set_process_columns(columns::Preferences::default(), cx);
            }
            FrontendAction::ResourcePercentage(column, percent) => {
                let mut prefs = columns::Preferences::load(&self.prefs);
                let previous = prefs.resources;
                prefs.resources.set_percentage(column, percent);
                if prefs.resources != previous {
                    self.set_process_columns(prefs, cx);
                }
            }
            FrontendAction::ProcessSort { column, desc } => self.sort_processes(column, desc, cx),
            FrontendAction::ToggleProcessColumn(key) => self.toggle_process_column(&key, cx),
            FrontendAction::HideProcessColumn(key) => self.show_process_column(&key, false, cx),
            FrontendAction::ColumnsCategory(category) => {
                self.column_category(&category, window, cx);
            }
            FrontendAction::FinishOnboarding => self.finish_onboarding(window, cx),
            FrontendAction::ConfigurePrivilege => self.configure_privilege(window, cx),
            FrontendAction::RefreshDiskDetails(index) => {
                self.read_disk_details(index, window, cx);
            }
            FrontendAction::InspectTab(kind) => self.read_inspector(kind, window, cx),
            FrontendAction::WatchProcess(value) => self.dispatch_watch_process(value, window, cx),
            FrontendAction::GoToService(name) => self.go_to_service(&name, window, cx),
            FrontendAction::ClearSearch => self.clear_search(window, cx),
            FrontendAction::Feature(names, keep) => self.set_featured_names(&names, keep, cx),
            FrontendAction::FeaturedOnly(only) => self.set_featured_only(only, window, cx),
            FrontendAction::RevealProcess(value) => self.reveal_process_payload(value, window, cx),
            FrontendAction::RuleToggle(id) => self.update_rule_enabled(id, false, window, cx),
            FrontendAction::RuleDelete(id) => self.update_rule_enabled(id, true, window, cx),
            FrontendAction::OpenDetails(key) => {
                self.open_details_key(key.as_deref(), window, cx);
            }
            FrontendAction::DeleteNote(id) => self.set_mark(&id, "note", Value::Null, cx),
            FrontendAction::Pin(id) => self.toggle_pin(id.as_deref().unwrap_or_default(), cx),
            FrontendAction::SettingsSection(section) => {
                self.set_settings_section(&section, window, cx);
            }
            FrontendAction::LocateSetting(section, item) => {
                self.locate_setting(section, item, window, cx);
            }
            FrontendAction::SetDeviceHidden(value) => self.set_device_hidden(&value),
            FrontendAction::SetDeviceNameHidden(value) => self.set_device_name_hidden(&value),
            FrontendAction::RestoreDevices => self.restore_devices(),
            FrontendAction::SetDiskOrder(order) => self.set_disk_order(order),
            FrontendAction::ResetDeviceOrder => self.reset_device_order(),
            FrontendAction::SetFilter { preference, choice } => {
                self.set_filter(preference, &choice, cx);
            }
            FrontendAction::HistoryPage(page) => {
                self.set_history_page_and_load(page, window, cx);
            }
            FrontendAction::Copy(value, what) => self.copy_text(value, label(what), cx),
            FrontendAction::CopyAs(value, what) => self.copy_text(value, what, cx),
            FrontendAction::CopyDetails(key) => match self.details_text(&key) {
                Some(details) => self.copy_text(details, label("actions.copyWhat.details"), cx),
                // The process exited since its menu or pane offered this: the
                // clipboard keeps what it holds.
                None => self.notify_toast(widgets::ToastKind::Error, label("actions.staleProcess")),
            },
            FrontendAction::CopyPicked(details) => self.copy_picked(details, window, cx),
            FrontendAction::SelectedDialog(kind) => self.open_selected_action(kind, window, cx),
            FrontendAction::ExportTableCsv => self.export_table_csv(window, cx),
            FrontendAction::History(command @ pages::history::Command::Range(_)) => {
                return self.history_command(command, window, cx);
            }
            FrontendAction::History(command) => self.history_command(command, window, cx),
            FrontendAction::CloseOverlay => self.close_overlay(window, cx),
            FrontendAction::Confirm => self.confirm_dialog(window, cx),
        }
        if shows_details {
            self.sync_extra_counters();
        }
        cx.notify();
    }
    pub(in crate::frontend) fn key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = event.keystroke.key.as_str();
        let m = event.keystroke.modifiers;
        if self.process.details_hold.is_some() {
            self.release_details(cx);
            if key == "escape" {
                cx.stop_propagation();
                return;
            }
        }
        if self.overlay.popup.is_some() {
            self.menu_key(key, window, cx);
            cx.stop_propagation();
            return;
        }
        if self.nav.page == Page::History
            && self.overlay.modal.is_none()
            && self.overlay.popup.is_none()
            && self.history_key(key, m.shift, window, cx)
        {
            cx.stop_propagation();
            return;
        }
        let searching = self
            .process
            .search
            .read(cx)
            .focus_handle(cx)
            .is_focused(window);
        let section_searching = self.section_searching(window, cx);
        let history_searching = self.history_searching(window, cx);
        let typing = searching || section_searching || self.other_input_focused(window, cx);
        let unit_panel_visible = self.unit_panel_visible();
        if unit_panel_visible
            && !typing
            && self.overlay.modal.is_none()
            && self.overlay.popup.is_none()
            && matches!(key, "left" | "right")
            && self.step_performance_pin(if key == "left" { -1 } else { 1 }, cx)
        {
            cx.stop_propagation();
            return;
        }
        if key == "escape" {
            if self.process.picking_window {
                self.cancel_window_pick(cx);
                cx.stop_propagation();
                return;
            }
            if self.overlay.popup.is_some() || self.overlay.modal.is_some() {
                self.act(FrontendAction::CloseOverlay, window, cx);
            } else if unit_panel_visible
                && self
                    .overlay
                    .inputs
                    .get("unitPanelFilter")
                    .is_some_and(|input| {
                        let state = input.read(cx);
                        state.focus_handle(cx).is_focused(window) || !state.value().is_empty()
                    })
            {
                if let Some(input) = self.overlay.inputs.get("unitPanelFilter").cloned()
                    && !input.read(cx).value().is_empty()
                {
                    input.update(cx, |state, cx| state.set_value("", window, cx));
                }
                self.nav.focus.focus(window, cx);
                cx.notify();
                cx.stop_propagation();
                return;
            } else if unit_panel_visible && !typing && self.clear_active_performance_pin(cx) {
                cx.stop_propagation();
                return;
            } else if self.nav.page == Page::Startup && self.table_chrome.held_order {
                self.finish_startup_input(cx);
                cx.stop_propagation();
            } else if let Some(page) = self.section_search_page()
                && (section_searching || !self.section_search_query(page, cx).is_empty())
            {
                self.clear_section_search(page, window, cx);
                self.nav.focus.focus(window, cx);
                cx.notify();
            } else if self.nav.page == Page::History
                && self.history_has_search()
                && (history_searching || !self.history_search_query(cx).is_empty())
            {
                self.clear_history_search(window, cx);
                self.nav.focus.focus(window, cx);
                cx.notify();
            } else if searching || !self.process.query.is_empty() {
                // Esc in the search box clears it and gives the keyboard back to the list.
                self.process
                    .search
                    .update(cx, |s, cx| s.set_value("", window, cx));
                if self.nav.page == Page::Processes {
                    self.process.search_folds.clear();
                }
                self.process.query.clear();
                self.rebuild_rows(false, cx);
                self.nav.focus.focus(window, cx);
                cx.notify();
            } else if self.process.selected.contains_key(&self.nav.page)
                || (self.nav.page == Page::Processes && self.picking())
            {
                self.process.selected.remove(&self.nav.page);
                if self.nav.page == Page::Processes {
                    self.end_picks(None);
                }
                cx.notify();
            } else if !typing && window.is_window_active() {
                // Nothing left to clear: the window goes to the taskbar, as
                // Windows Task Manager's does (issue #452). Only a key the
                // user pressed in the active window does so; a test's keys
                // reach an inactive one.
                window.minimize_window();
            }
            return;
        }
        // Enter in a dialog belongs to the dialog (dialogs.rs, dialog_enter).
        if self.overlay.modal.is_some() {
            return;
        }
        // Ctrl+Tab and Ctrl+Shift+Tab: the next and the previous page, as
        // Ctrl+1–9 also while typing in the search box.
        if key == "tab" && m.control && !m.alt && !m.platform {
            self.act(
                FrontendAction::Page(self.nav.page.cycle(m.shift)),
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
                self.act(FrontendAction::Page(PAGES[index - 1].0), window, cx);
                cx.stop_propagation();
                return;
            }
            if key == "f" {
                self.focus_page_search(window, cx);
                cx.stop_propagation();
                return;
            }
            // "Run new task" from the page bar's "More", but not while typing.
            if key == "n" && !typing {
                self.act(FrontendAction::Dialog("task".into(), json!({})), window, cx);
                cx.stop_propagation();
                return;
            }
        }
        if section_searching {
            return;
        }
        if searching {
            // ↓ leaves the search box for the list, selecting the first row if none is.
            if key == "down" && !self.process.rows.is_empty() {
                if !self
                    .process
                    .selected
                    .get(&self.nav.page)
                    .is_some_and(|key| self.process.rows.iter().any(|row| &row.key == key))
                {
                    let first = self.process.rows[0].key.clone();
                    self.act(FrontendAction::Select(first), window, cx);
                }
                self.nav.focus.focus(window, cx);
                cx.stop_propagation();
            }
            return;
        }
        if typing {
            return;
        }
        let list_page = self.nav.page.is_list();
        let selected = self
            .process
            .selected
            .get(&self.nav.page)
            .and_then(|key| self.process.rows.iter().position(|r| &r.key == key));
        if list_page && matches!(key, "up" | "down" | "home" | "end" | "pageup" | "pagedown") {
            // A page is the rows that fit, less one.
            let page = || {
                self.table_chrome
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
                    .max(1)
            };
            let glide = matches!(key, "home" | "end" | "pageup" | "pagedown");
            if let Some(row) = navigation_row(&self.process.rows, key, selected, page) {
                let key = row.key.clone();
                if self.nav.page == Page::Startup
                    && let Some(table) = &self.table_chrome.table
                {
                    table.read(cx).focus_handle(cx).focus(window, cx);
                }
                // Keyboard moves select; they never toggle the selection off.
                // With Shift they take the rows from the anchor on the process
                // list, with Ctrl too besides those picked; in the
                // distribution view, which picks a row at a time, they move
                // as the arrow alone does.
                let action = if m.shift
                    && self.nav.page == Page::Processes
                    && self.process.view.picks_together()
                {
                    FrontendAction::Pick(picks::Pick::Range(key.clone(), m.control))
                } else {
                    FrontendAction::Select(key.clone())
                };
                self.act(action, window, cx);
                // As little as shows the row; a page or an end away it glides
                // there.
                self.bring_into_view(key, ScrollStrategy::Nearest, glide, cx);
            }
            cx.stop_propagation();
            return;
        }
        if matches!(key, "left" | "right")
            && (self.nav.page == Page::Processes
                || (self.nav.page == Page::Network
                    && self.net_lists.connection_view == ConnectionView::Apps))
        {
            if let Some(index) = selected {
                let row = self.process.rows[index].clone();
                let fold_locked = self.process.searching_in(self.nav.page)
                    && (self.nav.page != Page::Processes
                        || self.process.view == ProcessView::Tree
                        || row.section.is_some());
                if row.expandable && row.expanded == (key == "left") && !fold_locked {
                    self.act(FrontendAction::Fold(row.key), window, cx);
                } else {
                    let next = if key == "right" && row.expanded {
                        self.process.rows.get(index + 1)
                    } else if key == "left" && row.section.is_none() {
                        // From a top-level row, ← goes to its category heading.
                        self.process.rows[..index].iter().rev().find(|parent| {
                            parent.depth < row.depth || (row.depth == 0 && parent.section.is_some())
                        })
                    } else if key == "left" && row.nested {
                        // From a category heading, to its user's.
                        self.process.rows[..index]
                            .iter()
                            .rev()
                            .find(|parent| parent.user.is_some())
                    } else {
                        None
                    };
                    if let Some(next) = next {
                        let key = next.key.clone();
                        self.act(FrontendAction::Select(key), window, cx);
                    }
                }
                cx.stop_propagation();
            }
            return;
        }
        if matches!(key, "enter" | "space")
            && let Some(index) = selected
        {
            // Focused switches and header buttons handle their own activation.
            // Never also toggle the selected row underneath a focused control.
            if self.nav.page == Page::Startup
                && (event.is_held
                    || m.modified()
                    || !(self.nav.focus.is_focused(window)
                        || self.table_chrome.table.as_ref().is_some_and(|table| {
                            table.read(cx).focus_handle(cx).is_focused(window)
                        })))
            {
                return;
            }
            let row = self.process.rows[index].clone();
            if row.section.is_some() {
                self.act(FrontendAction::Fold(row.key), window, cx);
            } else if key == "enter" || self.nav.page == Page::Startup {
                self.activate_row(&row, window, cx);
            }
            cx.stop_propagation();
            return;
        }
        // Ctrl+A picks every row the process list shows, unless text is
        // selected, as Ctrl+C below leaves that to the window. The
        // distribution view picks a row at a time.
        if self.nav.page == Page::Processes
            && self.process.view.picks_together()
            && key == "a"
            && m.control
            && !m.shift
            && !m.alt
            && !m.platform
            && !gpui_kit::base::TextSelection::has_selection(window, cx)
        {
            self.act(FrontendAction::Pick(picks::Pick::All), window, cx);
            cx.stop_propagation();
            return;
        }
        // Ctrl+C copies the selected row's name and Ctrl+Shift+C its
        // details, unless text is selected: the window copies that instead.
        // A process's details are the details pane's, another list's the
        // columns it shows (`list_copy`).
        if self.nav.page.is_list()
            && key == "c"
            && m.control
            && !m.alt
            && !m.platform
            && !gpui_kit::base::TextSelection::has_selection(window, cx)
        {
            // Rows picked together copy a line each.
            if self.nav.page == Page::Processes && self.picking() {
                self.copy_picked(m.shift, window, cx);
                cx.stop_propagation();
                return;
            }
            if let Some(row) = selected
                .and_then(|index| self.process.rows.get(index))
                .filter(|row| row.section.is_none())
            {
                let action = if row.window().is_some() {
                    // A window has no details: both copy its title.
                    FrontendAction::Copy(row.title.clone(), "actions.copyWhat.windowTitle")
                } else if m.shift && self.nav.page == Page::Processes {
                    FrontendAction::CopyDetails(row.key.clone())
                } else if m.shift {
                    let Some(details) = self.cells_text(row, cx) else {
                        return;
                    };
                    FrontendAction::CopyAs(details, label("actions.copyWhat.details"))
                } else {
                    FrontendAction::Copy(row.title.clone(), "actions.copyWhat.name")
                };
                self.act(action, window, cx);
                cx.stop_propagation();
            }
            return;
        }
        if self.nav.page == Page::Processes
            && (key == "delete" || (m.alt && !m.shift && key == "e"))
        {
            self.open_selected_action("end", window, cx);
            // Shift+Delete ends it without asking; so does Delete when the
            // dialog no longer asks (`dialogs::CONFIRM_END`), having done so.
            if key == "delete" && m.shift && self.prefs.get(super::dialogs::CONFIRM_END, true) {
                self.confirm_dialog(window, cx);
            }
            return;
        }
        if key == "/" && !m.control && !m.alt && !m.platform {
            self.focus_page_search(window, cx);
            cx.stop_propagation();
            return;
        }
        // A letter or digit on the services list selects the next service
        // whose name begins with it, a Chinese name by its pinyin, as the
        // Services console does (issue #250).
        if self.nav.page == Page::Services
            && !typing
            && !m.control
            && !m.alt
            && !m.platform
            && let Some(typed) = event.keystroke.key_char.as_deref()
            && let [typed] = typed.chars().collect::<Vec<_>>()[..]
            && typed.is_alphanumeric()
        {
            let initials = self
                .process
                .rows
                .iter()
                .map(|row| {
                    row.section
                        .is_none()
                        .then(|| argus_view_logic::type_ahead::initial(&row.title))
                        .flatten()
                })
                .collect::<Vec<_>>();
            let selected = self
                .process
                .selected
                .get(&self.nav.page)
                .and_then(|key| self.process.rows.iter().position(|r| &r.key == key));
            if let Some(index) =
                argus_view_logic::type_ahead::next_match(&initials, selected, typed)
            {
                let key = self.process.rows[index].key.clone();
                self.act(FrontendAction::Select(key.clone()), window, cx);
                self.bring_into_view(key, ScrollStrategy::Nearest, false, cx);
            }
            cx.stop_propagation();
            return;
        }
        // Typing a letter or digit on the process list starts or extends a search.
        if self.nav.page == Page::Processes
            && !m.control
            && !m.alt
            && !m.platform
            && !event.is_held
            && let Some(typed) = event.keystroke.key_char.as_deref()
            && typed.chars().count() == 1
            && typed.chars().all(char::is_alphanumeric)
        {
            let query = format!("{}{typed}", self.process.query);
            self.process.search.update(cx, |state, cx| {
                state.set_value(query.clone(), window, cx);
                state.focus(window, cx);
            });
            self.process.search_folds.clear();
            self.process.query = query;
            self.rebuild_rows(false, cx);
            cx.stop_propagation();
            cx.notify();
        }
    }
    /// Puts `value` on the clipboard and confirms it by `what` it is. Fixture
    /// input must not overwrite the user's clipboard: the text goes to
    /// `inspectLayout.lastCopy` instead.
    pub(in crate::frontend) fn copy_text(
        &mut self,
        value: String,
        what: String,
        cx: &mut Context<Self>,
    ) {
        if self.options.fixture.is_some() {
            self.trace.last_copy = Some(value);
        } else {
            cx.write_to_clipboard(ClipboardItem::new_string(value));
        }
        self.notify_toast_for(
            widgets::ToastKind::Success,
            tr!("actions.copied", what = what),
            1800,
        );
    }
    /// Focuses `input` and selects its existing text.
    pub(in crate::frontend) fn focus_search_input(
        input: &Entity<InputState>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        input.update(cx, |state, cx| state.focus(window, cx));
        window.defer(cx, |window, cx| {
            window.dispatch_action(Box::new(gpui_kit::component::input::SelectAll), cx);
        });
    }

    /// Whether any page or form text input holds keyboard focus.
    fn other_input_focused(&self, window: &Window, cx: &App) -> bool {
        self.overlay
            .inputs
            .values()
            .chain(self.overlay.forms.values())
            .any(|input| input.read(cx).focus_handle(cx).is_focused(window))
    }

    /// Whether the input stored under `key` in `overlay.inputs` is drawn in the
    /// window's current page and subpage state.
    fn overlay_input_drawn(&self, key: &str) -> bool {
        match key {
            "historyFrom" | "historyTo" | "historySearch" | "historyReadingSearch" => {
                self.history_input_drawn(key)
            }
            "componentsSearch" => self.nav.page == Page::Components,
            "unitPanelFilter" => self.unit_panel_visible(),
            _ if key.starts_with("limit-") => self.nav.page == Page::Components,
            // Settings search (`settingsSearch`), appearance boxes, proxy and rule drafts.
            _ => self.nav.page == Page::Settings,
        }
    }

    /// Hands keyboard focus back to `nav.focus` when it rests on a text input
    /// that the current page does not draw.
    pub(in crate::frontend) fn release_hidden_input_focus(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.overlay.modal.is_some() {
            return;
        }
        let hidden_title_search = !self.has_search()
            && self
                .process
                .search
                .read(cx)
                .focus_handle(cx)
                .is_focused(window);
        let hidden_overlay_input = self.overlay.inputs.iter().any(|(key, input)| {
            input.read(cx).focus_handle(cx).is_focused(window) && !self.overlay_input_drawn(key)
        });
        let hidden_form_input = self
            .overlay
            .forms
            .values()
            .any(|input| input.read(cx).focus_handle(cx).is_focused(window));
        if hidden_title_search || hidden_overlay_input || hidden_form_input {
            self.nav.focus.focus(window, cx);
        }
    }

    /// Ctrl+F and `/`: focuses the active page's search box (switching to the
    /// process page when the active page does not draw one) and selects its text.
    fn focus_page_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        use argus_view_logic::page::SearchTarget;
        match self.nav.page.search_target(self.history_has_search()) {
            SearchTarget::TitleBar => {
                // The page itself may own the keyboard, outside the table's
                // focus path. End its hold when handing off to search.
                self.leave_startup_keyboard(cx);
                Self::focus_search_input(&self.process.search.clone(), window, cx);
                cx.notify();
            }
            SearchTarget::SectionRail => {
                self.focus_section_search(window, cx);
            }
            SearchTarget::HistoryTable => {
                self.focus_history_search(window, cx);
            }
            SearchTarget::Processes => {
                if self.nav.page != Page::Processes {
                    self.act(FrontendAction::Page(Page::Processes), window, cx);
                }
                Self::focus_search_input(&self.process.search.clone(), window, cx);
                cx.notify();
            }
        }
    }
    /// Enter or a double click: what the row's page does with it.
    pub(in crate::frontend) fn activate_row(
        &mut self,
        row: &Row,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match self.nav.page {
            // A window comes to the front, as in Windows Task Manager.
            Page::Processes if let Some((shown, owner)) = row.window() => {
                let command = UiCommand::ControlProcessWindow {
                    pid: owner.pid,
                    create_time: owner.create_time.0,
                    window: shown.handle,
                    action: argus_core::app_windows::WindowAction::BringToFront,
                    name: Some(row.title.clone()),
                };
                self.act(FrontendAction::Invoke(command), window, cx);
            }
            Page::Processes => {
                self.reveal_details(&row.key);
                cx.notify();
            }
            Page::Startup => {
                if let Some(item) = row.startup_info()
                    && item.blocked.is_none()
                {
                    self.act(
                        FrontendAction::Invoke(UiCommand::SetStartupEnabled {
                            id: item.id.clone(),
                            name: Some(item.name.clone()),
                            enabled: !item.enabled,
                        }),
                        window,
                        cx,
                    );
                }
            }
            // A program's heading folds its connections.
            Page::Network if row.expandable => {
                self.act(FrontendAction::Fold(row.key.clone()), window, cx);
            }
            _ => {
                if let Some(pid) = row.pid().filter(|&pid| pid != 0) {
                    self.act(
                        FrontendAction::RevealProcess(json!({"pid": pid})),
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
            && matches!(self.nav.page, Page::Processes | Page::Performance)
            && self.overlay.modal.is_none()
            && !self
                .process
                .search
                .read(cx)
                .focus_handle(cx)
                .is_focused(window);
        self.set_control_paused(paused, window, cx);
    }
    fn set_control_paused(&mut self, paused: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.control_paused != paused {
            self.control_paused = paused;
            self.charts
                .clock
                .borrow_mut()
                .set_paused(self.paused || paused);
            self.request(
                AppCommand::SetPaused {
                    paused: self.paused || paused,
                },
                None,
                RequestMeta::default(),
                window,
                cx,
            );
        }
    }
    pub(in crate::frontend) fn begin_window_pick(&mut self, cx: &mut Context<Self>) {
        self.drop_menu(cx);
        self.process.picking_window = true;
        self.process.pending_window_pick = None;
        if self.options.fixture.is_none() {
            crate::platform::start_window_picker(&self.host);
        }
        cx.notify();
    }
    pub(in crate::frontend) fn cancel_window_pick(&mut self, cx: &mut Context<Self>) {
        if !self.process.picking_window && self.process.pending_window_pick.is_none() {
            return;
        }
        self.process.picking_window = false;
        self.process.pending_window_pick = None;
        if self.options.fixture.is_none() {
            crate::platform::cancel_window_picker(&self.host);
        }
        cx.notify();
    }
    fn find_picked_process(
        &self,
        pid: u64,
        create_time: Option<i64>,
    ) -> Option<argus_core::ProcessRow> {
        let pid = u32::try_from(pid).ok()?;
        self.snapshot
            .as_deref()?
            .processes
            .iter()
            .find(|p| {
                p.pid == pid
                    && match create_time {
                        Some(expected) if p.create_time.0 > 0 => p.create_time.0 == expected,
                        _ => true,
                    }
            })
            .cloned()
    }
    pub(in crate::frontend) fn window_picked(
        &mut self,
        outcome: &WindowPickOutcome,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.process.picking_window = false;
        match outcome {
            WindowPickOutcome::Picked { pid, create_time } => {
                let notice = label("shell.pickWindow.dragNotice");
                self.overlay.toasts.retain(|toast| toast.text != notice);
                if *pid == 0 {
                    cx.notify();
                    return;
                }
                let pid = *pid;
                let create_time = *create_time;
                self.act(FrontendAction::CloseOverlay, window, cx);
                if let Some(process) = self.find_picked_process(pid, create_time) {
                    self.process.pending_window_pick = None;
                    self.act(FrontendAction::Page(Page::Processes), window, cx);
                    self.reveal(&process, window, cx);
                    self.nav.focus.focus(window, cx);
                } else if self.options.fixture.is_none() {
                    self.process.pending_window_pick = Some((pid, create_time));
                    self.act(FrontendAction::Page(Page::Processes), window, cx);
                    self.host
                        .app()
                        .sampler
                        .send(crate::sampler::Control::Refresh);
                } else {
                    self.notify_toast(
                        widgets::ToastKind::Info,
                        tr!("processes.pidExited", pid = pid),
                    );
                }
            }
            WindowPickOutcome::Clicked => {
                self.notify_toast(
                    widgets::ToastKind::Info,
                    label("shell.pickWindow.dragNotice"),
                );
            }
            WindowPickOutcome::Cancelled => {}
        }
        cx.notify();
    }
}

/// The text a startup entry's `kind` of failure is told with. Task Scheduler
/// refuses a scheduled task by the task's own security settings, not a file's
/// or a registry key's. Those may refuse administrators too, so the text
/// suggests running as administrator only while Argus does not
/// (`scheduled_task`: the request's ID named a task).
fn startup_failure_kind(scheduled_task: bool, elevated: bool, kind: &'static str) -> &'static str {
    match kind {
        "accessDenied" if scheduled_task && elevated => "taskAccessDeniedElevated",
        "accessDenied" if scheduled_task => "taskAccessDenied",
        _ => kind,
    }
}

#[cfg(test)]
mod navigation_tests {
    use super::{Row, navigation_row};

    #[test]
    fn arrows_and_pages_never_wrap_a_selection_across_collapsed_groups() {
        for mask in 0u16..256 {
            let rows: Vec<_> = (0..8)
                .map(|i| {
                    let mut row = Row::service(Default::default(), i.to_string(), String::new());
                    row.section = (mask & (1 << i) == 0).then_some("folded");
                    row
                })
                .collect();
            let items: Vec<_> = (0..rows.len())
                .filter(|&i| rows[i].section.is_none())
                .collect();
            let target = |key, pos| navigation_row(&rows, key, pos, || 10).map(|r| r.key.as_str());
            for key in ["home", "up", "pageup", "end", "down", "pagedown"] {
                if items.is_empty() {
                    assert_eq!(target(key, None), None);
                    continue;
                }
                for (n, &i) in items.iter().enumerate() {
                    let expected = match key {
                        "up" => items[n.saturating_sub(1)],
                        "down" => items[(n + 1).min(items.len() - 1)],
                        "home" | "pageup" => items[0],
                        _ => *items.last().unwrap(),
                    };
                    assert_eq!(
                        target(key, Some(i)),
                        Some(rows[expected].key.as_str()),
                        "{mask} {key} {i}"
                    );
                }
            }
        }
    }

    #[test]
    fn all_six_navigation_keys_leave_an_empty_list_unselected() {
        for key in ["up", "pageup", "end", "down", "pagedown", "home"] {
            assert!(navigation_row(&[], key, None, || 10).is_none(), "{key}");
        }
    }
}

#[cfg(test)]
mod startup_failure_tests {
    use super::startup_failure_kind;
    use crate::app_command::RequestMeta;
    use argus_core::i18n::{Locale, text_in};

    #[test]
    fn a_scheduled_task_refused_is_told_by_its_own_permissions() {
        // Not elevated, Argus may suggest running as administrator; elevated,
        // the refusal stands whatever the rights.
        assert_eq!(
            startup_failure_kind(true, false, "accessDenied"),
            "taskAccessDenied"
        );
        assert_eq!(
            startup_failure_kind(true, true, "accessDenied"),
            "taskAccessDeniedElevated"
        );
        // Other causes, and entries that are no tasks, keep their texts.
        for elevated in [false, true] {
            assert_eq!(startup_failure_kind(true, elevated, "notFound"), "notFound");
            assert_eq!(
                startup_failure_kind(false, elevated, "accessDenied"),
                "accessDenied"
            );
        }
        crate::catalog::register();
        for locale in Locale::ALL {
            for group in ["startup.delete.error", "startup.toggle.error"] {
                for told in ["taskAccessDenied", "taskAccessDeniedElevated"] {
                    let key = format!("{group}.{told}");
                    assert_ne!(text_in(locale, &key), key, "{locale:?}");
                }
            }
        }
    }

    #[test]
    fn a_refusal_is_told_by_the_entry_the_request_named_whatever_is_listed_now() {
        // A Run key entry and a scheduled task of one name: each request
        // carries its own entry's kind from when it was sent, so neither the
        // other entry nor a list refreshed while it waited changes the text.
        let run = RequestMeta::startup("hkcuRun|Updater", Some("Updater".into()));
        let task = RequestMeta::startup(r"userTask|\Updater", Some("Updater".into()));
        assert_eq!(
            startup_failure_kind(run.scheduled_task, false, "accessDenied"),
            "accessDenied"
        );
        assert_eq!(
            startup_failure_kind(task.scheduled_task, false, "accessDenied"),
            "taskAccessDenied"
        );
    }
}
