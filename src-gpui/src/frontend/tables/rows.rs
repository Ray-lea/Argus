//! The rows a table shows: built from the sample, held in their places under
//! the pointer, and marked with their notes and pins.
use super::*;

/// The note and pin of the row marked `key`.
pub(super) fn row_mark(marks: &Value, key: &str) -> (Option<String>, bool) {
    (
        marks[key]["note"].as_str().map(str::to_owned),
        boolean(&marks[key], "pinned"),
    )
}
/// The interface's preference: whether the pointer over a list
/// holds its order (on unless turned off).
pub(in crate::frontend) const HOLD_ORDER: &str = "holdOrderOnHover";
impl Desktop {
    /// Whether a background rebuild should preserve the current interaction.
    /// Startup decides which rows to hold when the new values arrive. Keep
    /// its input mode across the write acknowledgement and intervening polls,
    /// even when there is no pointer over the list (keyboard or touch).
    pub(in crate::frontend) fn holds_order(&self) -> bool {
        self.nav.page == Page::Startup
            || (self.table_chrome.pointer_in_table && self.hover_holds_order())
            || self.overlay.modal.is_some()
            || self.overlay.popup.is_some()
    }
    /// Whether the pointer over the process list holds its order (`HOLD_ORDER`).
    pub(in crate::frontend) fn hover_holds_order(&self) -> bool {
        self.prefs.get(HOLD_ORDER, true)
    }
    /// Whether the list shown keeps its rows out of the order it sorts by.
    pub(in crate::frontend) fn order_held(&self) -> bool {
        match self.nav.page {
            Page::History => self.history_order_held(),
            _ => self.table_chrome.held_order,
        }
    }
    /// The pointer has left the list: the rows it held sort again, unless a
    /// menu or dialog still holds them.
    pub(in crate::frontend) fn pointer_left_table(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.table_chrome.pointer_in_table = false;
        self.release_details(cx);
        self.table_chrome.tips.dismiss(window, cx);
        if self.nav.page == Page::Startup {
            self.startup_pointer_left(cx);
            return;
        }
        if self.holds_order() {
            return;
        }
        match self.nav.page {
            Page::Processes => self.rebuild_rows(false, cx),
            Page::History if self.order_held() => self.history_table_redraw(window, cx),
            _ => {}
        }
    }
    pub(in crate::frontend) fn rebuild_rows(&mut self, hold: bool, cx: &mut Context<Self>) {
        self.rebuild_rows_prepared(hold, None, cx);
    }
    /// Sampling, monitors, rules and timelines keep running while hidden.
    /// A held order or multi-selection must still follow every change of
    /// membership, even a process disappearing for just one sample.
    /// The details pane takes the PIDs for extra counters from these rows.
    pub(in crate::frontend) fn defer_process_rows(&self, window: &Window) -> bool {
        self.options.fixture.is_none()
            && self.snapshot.is_some()
            && self.hidden_since.is_some()
            && !window.is_visible()
            && !self.holds_order()
            && !self.picking()
            && (self.process_focus().is_none() || !self.details_shown())
            && self.process.pending_window_pick.is_none()
    }

    pub(in crate::frontend) fn resume_process_rows(&mut self, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.process.rows_deferred) && self.nav.page == Page::Processes {
            self.refresh_width_rows(Some(WIDTH_ROWS_EVERY), cx);
            self.rebuild_rows(self.holds_order(), cx);
            cx.notify();
        }
    }

    pub(in crate::frontend) fn rebuild_rows_prepared(
        &mut self,
        hold: bool,
        prepared: Option<model::ProcessListing>,
        cx: &mut Context<Self>,
    ) {
        let started = Instant::now();
        self.process.rows_deferred = false;
        let mut rows = if self.nav.page == Page::Processes {
            let listing = if let Some(listing) = prepared {
                listing
            } else if let Some(snapshot) = self.snapshot.as_ref() {
                let users = self.user_groups();
                model::process_listing(
                    snapshot,
                    model::ProcessOptions {
                        mode: self.process.view,
                        query: &self.process.query,
                        sort: self.process.sorts.processes.0,
                        descending: self.process.sorts.processes.1,
                        expanded: &self.process.expanded,
                        search_folds: &self.process.search_folds,
                        tree_expanded: &self.process.tree_expanded,
                        sections: &self.process.sections,
                        hosted: &self.hosted_services(),
                        visibility: self.visibility_rules(Page::Processes).as_ref(),
                        featured: self.featured_filter().as_ref(),
                        users: users.as_ref(),
                        user_folds: &self.process.user_folds,
                        type_grouping: self.type_grouping(),
                        open: false,
                    },
                )
            } else {
                model::ProcessListing::default()
            };
            self.process.app_counts = listing.app_counts;
            listing.rows
        } else {
            let page = self.nav.page;
            let spec = self.list_spec(page);
            match page {
                Page::Network => {
                    let (source, owners) = self.connection_source();
                    lists::list_rows(
                        &spec,
                        lists::ListSource::Connections(
                            source.as_deref().map(Vec::as_slice).unwrap_or(&[]),
                        ),
                        &owners,
                    )
                }
                Page::Services => lists::list_rows(
                    &spec,
                    lists::ListSource::Services(
                        self.net_lists
                            .services
                            .as_deref()
                            .map(Vec::as_slice)
                            .unwrap_or(&[]),
                    ),
                    &HashMap::new(),
                ),
                Page::Startup => lists::list_rows(
                    &spec,
                    lists::ListSource::Startup(
                        self.net_lists
                            .startup
                            .as_deref()
                            .map(Vec::as_slice)
                            .unwrap_or(&[]),
                    ),
                    &HashMap::new(),
                ),
                _ => Vec::new(),
            }
        };
        // The other lists come with their marks, pinned rows first.
        if self.nav.page == Page::Processes {
            self.mark_rows(&mut rows);
            // A search, a fold or another order leaves the measured list as
            // it is; another view or grouping builds it again.
            self.refresh_width_rows(None, cx);
        }
        if hold && self.nav.page == Page::Processes {
            let fresh: Vec<String> = rows.iter().map(|r| r.key.clone()).collect();
            rows = Row::keep_places(&self.process.rows, rows);
            self.table_chrome.held_order = !rows.iter().map(|r| &r.key).eq(fresh.iter());
        } else if hold
            && self.nav.page == Page::Startup
            && self.process.sorts.startup.0 == StartupSort::Enabled
        {
            self.startup_rows(&mut rows, cx);
        } else {
            if self.nav.page == Page::Startup {
                self.table_chrome.startup_order.reset();
            }
            self.table_chrome.held_order = false;
        }
        let rows = Arc::new(rows);
        self.install_rows(rows.clone(), cx);
        if self.nav.page == Page::Network {
            self.keep_connection_rows(rows);
        }
        super::trace_work(
            "rows",
            Some(&format!("{} {}", self.nav.page, self.process.rows.len())),
            started,
        );
        let elapsed = started.elapsed().as_micros() as u64;
        self.work.rows_us += elapsed;
        self.work.rows_max_us = self.work.rows_max_us.max(elapsed);
        self.work.row_builds += 1;
    }
    /// Gives process rows the note and pin of their row marks.
    fn mark_rows(&self, rows: &mut [Row]) {
        let marks = self.marks();
        for row in rows {
            if let Some(key) = &row.mark_key {
                (row.note, row.pinned) = row_mark(&marks, key);
            }
        }
    }
    /// Shows `rows` on the current page's table.
    pub(in crate::frontend) fn install_rows(
        &mut self,
        rows: Arc<Vec<Row>>,
        cx: &mut Context<Self>,
    ) {
        self.process.rows_epoch = self.process.rows_epoch.wrapping_add(1);
        if rows.len() != self.process.rows.len() {
            self.table_chrome
                .list
                .reset_with_uniform_height(rows.len(), px(ROW_HEIGHT));
        }
        let previous_rows = std::mem::replace(&mut self.process.rows, rows);
        // Rows picked together that no longer show drop out of the picks.
        self.follow_picks();
        self.configure_table(cx);
        let mut detached_rows = Vec::new();
        let active_page = self.nav.page;
        for (table_page, (state, _)) in &self.table_chrome.tables {
            if *table_page != active_page {
                let released = state.update(cx, |state, _| state.delegate_mut().release_detached());
                if let Some(released) = released {
                    detached_rows.push(released);
                }
            }
        }
        // Retain old rows until delegates release them, then reclaim the value trees off-thread.
        if !previous_rows.is_empty() || !detached_rows.is_empty() {
            cx.background_executor()
                .spawn(async move {
                    drop(previous_rows);
                    drop(detached_rows);
                })
                .detach();
        }
    }
    pub(in crate::frontend) fn marks(&self) -> Value {
        self.marks_of(self.nav.page)
    }
    /// A page's row marks, under the interface's preference.
    pub(in crate::frontend) fn marks_of(&self, page: Page) -> Value {
        self.prefs.get(
            &format!(
                "rowMarks.{}",
                if page == Page::Network {
                    "connections"
                } else {
                    page.as_str()
                }
            ),
            json!({}),
        )
    }
    pub(in crate::frontend) fn set_mark(
        &mut self,
        key: &str,
        field: &str,
        value: Value,
        cx: &mut Context<Self>,
    ) {
        let mut marks = self.marks();
        if !marks[key].is_object() {
            marks[key] = json!({});
        }
        marks[key][field] = value;
        self.prefs.set(
            &format!(
                "rowMarks.{}",
                if self.nav.page == Page::Network {
                    "connections"
                } else {
                    self.nav.page.as_str()
                }
            ),
            marks,
        );
        self.rebuild_rows(false, cx);
    }
    /// The running process `pid` in the latest snapshot.
    pub(in crate::frontend) fn process(&self, pid: u32) -> Option<&argus_core::ProcessRow> {
        self.snapshot
            .as_ref()?
            .processes
            .iter()
            .find(|process| process.pid == pid)
    }
    /// Display names of the services running in each process, by PID.
    pub(in crate::frontend) fn hosted_services(&self) -> Arc<HashMap<u64, Vec<String>>> {
        self.net_lists
            .services
            .as_ref()
            .map(|services| Arc::clone(&services.hosted))
            .unwrap_or_default()
    }
}
