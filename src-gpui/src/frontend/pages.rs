//! Page composition keeps domain queries separate from native widgets.
mod about;
pub(in crate::frontend) mod components;
mod details;
pub(in crate::frontend) mod history;
pub(in crate::frontend) mod performance;
pub(in crate::frontend) mod section_rail;
mod settings;
mod vitals;
pub(in crate::frontend) mod watch;
use super::*;
pub(super) use details::{cpu_time, date_time};
use gpui_kit::component::ActiveTheme;
impl Desktop {
    pub(in crate::frontend) fn page_content(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        match self.page.as_str() {
            "processes" => {
                if self.snapshot.is_none() {
                    return div()
                        .flex_1()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(tr!("shell.loadingProcesses"))
                        .into_any_element();
                }
                let vitals = self.vitals_band(window, cx);
                let table = self.table_view(window, cx);
                // The pane follows its handle without easing while dragged.
                let dragging = self.drag.as_ref().is_some_and(|drag| drag.0 == "details");
                let target = if self.details_shown() {
                    px(self.details_display_width(window))
                } else {
                    px(0.)
                };
                let width = gpui_kit::base::motion::transition(
                    "details-width",
                    target,
                    if dragging {
                        gpui_kit::base::motion::Transition::new(Duration::ZERO)
                    } else {
                        theme::transition()
                    },
                    window,
                    cx,
                );
                // While the pane eases to another width (opening, closing, a key
                // step), the list keeps the whole card and is only drawn narrower,
                // and the pane keeps its final place and is drawn moved (details.rs):
                // both replay their last paint instead of laying out their rows
                // again every frame, and settle at the end.
                let sliding = (width - target).abs() > px(0.01);
                let (reserved, hidden) = if sliding {
                    (px(0.), width)
                } else {
                    (width, px(0.))
                };
                let details = (width > px(0.5)).then(|| {
                    (
                        div().w(width).h_full().flex_shrink_0(),
                        self.details_pane(width, window, cx),
                    )
                });
                let (spacer, pane) = details.unzip();
                let list = super::shift::clipped(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .bottom_0()
                        .right(reserved)
                        .child(table),
                    px(0.),
                    hidden,
                );
                // Drawn here rather than in the table, at the edge the list shows.
                let bar = self
                    .table_scrollbar(cx)
                    .map(|bar| super::shift::shifted(bar, point(-hidden, px(0.)), 1.));
                // A search narrows the list: an accent ring around it says so at a glance.
                let filtered = !self.query.trim().is_empty();
                let accent = self.palette.accent;
                div()
                    .relative()
                    .size_full()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .child(vitals)
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .mx(px(12.))
                            .flex()
                            .relative()
                            // The interface's 3 px ring (a spread box shadow) as a
                            // border just outside the card: GPUI paints a shadow
                            // under the whole box, where it would tint the
                            // translucent card itself.
                            .when(filtered, |d| {
                                d.child(
                                    div()
                                        .absolute()
                                        .top(px(-3.))
                                        .left(px(-3.))
                                        .right(px(-3.))
                                        .bottom(px(-3.))
                                        .rounded(px(11.))
                                        .border(px(3.))
                                        .border_color(accent.opacity(0.16)),
                                )
                            })
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .min_h_0()
                                    .flex()
                                    .border_1()
                                    .border_color(if filtered {
                                        accent.opacity(0.7)
                                    } else {
                                        self.palette.stroke
                                    })
                                    .rounded(px(8.))
                                    .overflow_hidden()
                                    .bg(self.palette.layer)
                                    .child(list)
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .min_h_0()
                                            .relative()
                                            // The accent header separator, over the
                                            // table's own (its component colour).
                                            .when(filtered, |d| {
                                                d.child(
                                                    div()
                                                        .absolute()
                                                        .top(
                                                            tables::process_header_height()
                                                                - px(1.),
                                                        )
                                                        .left_0()
                                                        .right_0()
                                                        .h(px(1.))
                                                        .bg(accent.opacity(0.4)),
                                                )
                                            }),
                                    )
                                    .children(spacer)
                                    .children(pane)
                                    .children(bar),
                            ),
                    )
                    .into_any_element()
            }
            "performance" => self.performance_view(window, cx),
            "history" => self.history_view(window, cx),
            "components" => self.components_view(window, cx),
            "settings" => self.settings_view(window, cx),
            "about" => self.about_view(window, cx),
            "services" | "startup" | "network" => {
                let table = self.table_view(window, cx);
                let footer = match self.page.as_str() {
                    "services" => {
                        let items = self.services.as_deref().map(Vec::as_slice).unwrap_or(&[]);
                        let running = items.iter().filter(|s| s.state == "running").count();
                        Some((
                            tr!("services.summary", running = running, total = items.len()),
                            label("services.manageHint"),
                        ))
                    }
                    "startup" => {
                        let items = self.startup.as_deref().map(Vec::as_slice).unwrap_or(&[]);
                        let enabled = items.iter().filter(|s| s.enabled).count();
                        Some((
                            tr!("startup.summary", enabled = enabled, total = items.len()),
                            label("startup.note"),
                        ))
                    }
                    "network" => {
                        let items = self
                            .connections
                            .as_deref()
                            .map(Vec::as_slice)
                            .unwrap_or(&[]);
                        let listen = items.iter().filter(|c| c.state == Some("listen")).count();
                        let est = items
                            .iter()
                            .filter(|c| c.state == Some("established"))
                            .count();
                        let udp = items.iter().filter(|c| c.protocol == "udp").count();
                        Some((
                            format!(
                                "{} {} · {} {} · {} {}",
                                label("connections.filter.listen.label"),
                                listen,
                                label("connections.filter.established.label"),
                                est,
                                label("connections.protocolFilter.udp"),
                                udp
                            ),
                            label("connections.note"),
                        ))
                    }
                    _ => None,
                };
                // Stretched in the page's column: a full width plus the margins
                // would push the card's right edge and its scrollbar out of the window.
                div()
                    .flex_1()
                    .min_h_0()
                    .mx(px(12.))
                    .flex()
                    .flex_col()
                    .border_1()
                    .border_color(self.palette.stroke)
                    .rounded(px(8.))
                    .overflow_hidden()
                    .bg(self.palette.layer)
                    .child(div().flex_1().min_h_0().child(table))
                    .when_some(footer, |d, (summary, note)| {
                        d.child(
                            div()
                                .flex_shrink_0()
                                .px_3()
                                .py_1p5()
                                .border_t_1()
                                .border_color(self.palette.stroke)
                                .flex()
                                .justify_between()
                                .items_center()
                                .gap_3()
                                .text_size(theme::font(12.))
                                .text_color(self.palette.muted)
                                .child(summary)
                                .child(div().truncate().child(note)),
                        )
                    })
                    .into_any_element()
            }
            _ => div().into_any_element(),
        }
    }
    /// A column filter of the page's list as its header menu offers it: each
    /// choice, checked when it is the one in force.
    pub(in crate::frontend) fn filter_menu(&self, filter: &tables::ColumnFilter) -> Vec<MenuItem> {
        let selected = self
            .filters
            .get(filter.preference)
            .map(String::as_str)
            .unwrap_or("all");
        filter
            .choices
            .iter()
            .map(|&(choice, text)| {
                MenuItem::new(
                    label(text),
                    Action::Preference(format!("filter.{}", filter.preference), json!(choice)),
                )
                .checked(selected == choice)
            })
            .collect()
    }
    /// The history page's time range in the page bar (`compact`: as a
    /// drop-down), and its "Latest".
    pub(in crate::frontend) fn page_controls(
        &self,
        _compact: bool,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if self.page == "history" {
            return self.history_controls(cx);
        }
        div().into_any_element()
    }
    pub(in crate::frontend) fn preference(
        &mut self,
        key: &str,
        value: Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match key {
            caption::KEEP_ON_TOP => {
                self.keep_on_top(value.as_bool().unwrap_or(false));
                cx.notify();
                return;
            }
            "hideSystem.processes" | "hideSystem.network" => {
                self.prefs.set(key, value.as_bool().unwrap_or(false));
                self.rebuild_rows(false, cx);
                cx.notify();
                return;
            }
            tables::HOLD_ORDER => {
                self.prefs.set(key, value.as_bool().unwrap_or(true));
                // Turned off under the pointer: the rows re-sort at once.
                if self.page == "processes" {
                    self.rebuild_rows(self.holds_order(), cx);
                }
                cx.notify();
                return;
            }
            // Leak alerts apply to the sample on screen at once.
            leaks::ALERTS => {
                self.set_leak_alerts(value.as_bool().unwrap_or(true), cx);
                return;
            }
            leaks::IGNORED => {
                self.set_ignored_leaks(serde_json::from_value(value).unwrap_or_default(), cx);
                return;
            }
            model::USER_GROUPING => {
                self.prefs
                    .set(key, model::UserGrouping::parse(&value).key());
                self.rebuild_rows(false, cx);
                cx.notify();
                return;
            }
            "processColumnsAutoWidth" => {
                let mut preferences = columns::Preferences::load(&self.prefs);
                preferences.auto_width = value.as_bool().unwrap_or(true);
                if !preferences.auto_width && preferences.widths.is_empty() {
                    self.capture_process_widths(&mut preferences, cx);
                }
                // Turned on again: every column follows its contents.
                if preferences.auto_width {
                    preferences.overrides.clear();
                }
                self.set_process_columns(preferences, cx);
                return;
            }
            "processColumnsFullWidth" => {
                let mut preferences = columns::Preferences::load(&self.prefs);
                preferences.full_width = value.as_bool().unwrap_or(false);
                self.set_process_columns(preferences, cx);
                return;
            }
            "fitProcessColumn" => {
                if let Some(key) = value.as_str() {
                    self.fit_process_column_now(key, cx);
                }
                return;
            }
            "processColumnsReset" => {
                self.set_process_columns(columns::Preferences::default(), cx);
                return;
            }
            "processSort" => {
                if let Some(key) = value["key"].as_str() {
                    self.sort_processes(key, value["desc"].as_bool().unwrap_or(false), cx);
                }
                return;
            }
            "toggleProcessColumn" => {
                if let Some(key) = value.as_str() {
                    self.toggle_process_column(key, cx);
                }
                return;
            }
            "columnsCategory" => {
                self.column_category(value.as_str().unwrap_or("all"), window, cx);
                return;
            }
            "finishOnboarding" => {
                self.finish_onboarding(window, cx);
                return;
            }
            "configurePrivilege" => {
                self.request(
                    crate::app_command::AppCommand::CompleteOnboarding {
                        version: welcome::configuration()["onboardingVersion"]
                            .as_u64()
                            .unwrap_or(0) as u32,
                    },
                    Some("settings"),
                    crate::app_command::RequestMeta::default(),
                    window,
                    cx,
                );
                self.act(Action::CloseOverlay, window, cx);
                self.preference("settingsSection", json!("privilege"), window, cx);
                return;
            }
            "uiMotion" => {
                self.prefs.set(
                    "motion.ui",
                    match value.as_str() {
                        Some("on") => Some(true),
                        Some("off") => Some(false),
                        _ => None,
                    },
                );
                self.apply_motion(cx);
                cx.notify();
                return;
            }
            "windowMotion" => {
                self.prefs.set(
                    "motion.window",
                    match value.as_str() {
                        Some("on") => Some(true),
                        Some("off") => Some(false),
                        _ => None,
                    },
                );
                self.apply_motion(cx);
                cx.notify();
                return;
            }
            "motion.chartMode" => {
                self.prefs.set(key, value);
                self.apply_motion(cx);
                cx.notify();
                return;
            }
            "uiScale" => {
                let scale = appearance::SCALE.parse(&value.to_string());
                self.ui_scale = scale;
                self.prefs.set(key, scale);
                // Once this update is over: the new scale resizes the viewport at
                // once, and the window's bounds observers update the desktop,
                // which may not be updated twice at a time.
                window.defer(cx, move |window, cx| {
                    appearance::apply_scale(scale, window, cx)
                });
                cx.notify();
                return;
            }
            units::PREFERENCE => {
                let unit = units::ByteUnit::parse(value.as_str().unwrap_or_default());
                self.prefs.set(key, unit.key());
                unit.apply();
                // Cached views and the tables' widths hold figures in the old units.
                window.refresh();
                cx.notify();
                return;
            }
            "fontSize" => {
                let size = appearance::FONT_SIZE.parse(&value.to_string());
                self.font_size = size;
                self.prefs.set(key, size);
                appearance::apply_font_size(size);
                // Applying the theme again carries the size to the components;
                // every view draws its text again.
                self.set_theme(self.palette.dark, window, cx);
                window.refresh();
                return;
            }
            performance::rail::HIDE => {
                self.set_device_hidden(&value, window);
                cx.notify();
                return;
            }
            performance::rail::RESTORE => {
                self.restore_devices();
                cx.notify();
                return;
            }
            performance::rail::DISK_ORDER => {
                self.set_disk_order(performance::rail::DiskOrder::parse(
                    value.as_str().unwrap_or_default(),
                ));
                cx.notify();
                return;
            }
            performance::rail::RESET_ORDER => {
                self.reset_device_order();
                cx.notify();
                return;
            }
            "diskPage" => self.disk_page = value.as_str().unwrap_or("overview").into(),
            "historyPage" => {
                let next = if value.as_str() == Some("watch") {
                    "watch"
                } else {
                    "system"
                };
                if self.set_history_page(next) && self.page == "history" {
                    self.load_history(window, cx);
                }
                cx.notify();
                return;
            }
            DISK_RAW_HEX => self.disk_raw_hex = value.as_bool().unwrap_or(false),
            "refreshDiskDetails" => {
                if let Some(index) = value.as_u64() {
                    self.read_disk_details(index, window, cx);
                }
                return;
            }
            star::REMIND => {
                // Turned off while its card shows: the card leaves.
                if value.as_bool() == Some(false) {
                    self.dismiss_star();
                }
            }
            "navPosition" => self.nav_top = value.as_str() != Some("side"),
            "navExpanded" => self.nav_expanded = value.as_bool().unwrap_or(false),
            "historyRange" => {
                if let Some(id) = value.as_str() {
                    self.history_range_preference(id, window, cx);
                }
            }
            "watchProcess" => {
                if self.pending.values().any(|pending| {
                    matches!(
                        &pending.command,
                        crate::app_command::PendingCommand::WatchProcess { op } if *op != "status"
                    )
                }) {
                    return;
                }
                let generation = self
                    .data
                    .get("watchGeneration")
                    .and_then(Value::as_u64)
                    .unwrap_or(0)
                    + 1;
                self.data
                    .insert("watchGeneration".into(), json!(generation));
                if self.options.fixture.is_some() {
                    self.data.insert("watchLastAction".into(), value.clone());
                }
                if let Ok(action) = serde_json::from_value::<argus_core::watch::WatchAction>(value)
                {
                    self.request(
                        crate::app_command::AppCommand::WatchProcess { action },
                        None,
                        crate::app_command::RequestMeta {
                            generation: Some(generation),
                            ..Default::default()
                        },
                        window,
                        cx,
                    );
                }
                return;
            }
            "goToService" => {
                if let Some(name) = value.as_str() {
                    self.act(Action::Page("services".into()), window, cx);
                    // Like showService: a remembered search or filter must not
                    // hide the service being shown.
                    self.preference("clearSearch", Value::Null, window, cx);
                    self.set_filter("services", "all", cx);
                    self.selected.insert("services".into(), name.into());
                }
                return;
            }
            "clearSearch" => {
                self.query.clear();
                self.search.update(cx, |s, cx| s.set_value("", window, cx));
                self.rebuild_rows(false, cx);
                return;
            }
            "revealProcess" => {
                let target_pid = value["pid"].as_u64().and_then(|v| u32::try_from(v).ok());
                let target_create = value["createTime"].as_i64();
                let history_frame = value["historyFrame"].as_i64();
                let found = target_pid.and_then(|pid| {
                    self.snapshot
                        .as_ref()?
                        .processes
                        .iter()
                        .find(|p| {
                            p.pid == pid
                                && target_create.is_none_or(|ct| p.create_time.0 == ct)
                                && (history_frame.is_none()
                                    || history::recorded_target(
                                        &value,
                                        history_frame,
                                        std::slice::from_ref(*p),
                                    )
                                    .is_some())
                        })
                        .cloned()
                });
                if let Some(process) = found {
                    self.act(Action::CloseOverlay, window, cx);
                    self.act(Action::Page("processes".into()), window, cx);
                    self.reveal(&process, window, cx);
                } else {
                    self.notify_toast(
                        widgets::ToastKind::Info,
                        tr!("processes.pidExited", pid = value["pid"]),
                    );
                }
                return;
            }
            "ruleToggle" | "ruleDelete" => {
                let mut rules = values(&self.data["settings"]["rules"]).to_vec();
                if key == "ruleDelete" {
                    rules.retain(|r| r["id"] != value);
                } else {
                    for rule in &mut rules {
                        if rule["id"] == value {
                            rule["enabled"] = json!(!boolean(rule, "enabled"));
                        }
                    }
                }
                if let Ok(rules) = serde_json::from_value(Value::Array(rules)) {
                    self.request(
                        crate::app_command::AppCommand::SetRules { rules },
                        Some("settings"),
                        crate::app_command::RequestMeta::default(),
                        window,
                        cx,
                    );
                }
                return;
            }
            "updateCheck" | "updateChannel" | "updateRoute" | "updateProxy" => {
                let mut settings = self.data["settings"].clone();
                settings[key] = value;
                if let (Ok(channel), Ok(route)) = (
                    serde_json::from_value(settings["updateChannel"].clone()),
                    serde_json::from_value(settings["updateRoute"].clone()),
                ) {
                    self.request(
                        crate::app_command::AppCommand::SetUpdateSettings {
                            check: boolean(&settings, "updateCheck"),
                            channel,
                            route,
                            proxy: text(&settings, "updateProxy").to_owned(),
                        },
                        Some("settings"),
                        crate::app_command::RequestMeta::default(),
                        window,
                        cx,
                    );
                }
                return;
            }
            "openDetails" => {
                self.reveal_details();
                if let Some(key) = value.as_str()
                    && self.selected.get(&self.page).map(String::as_str) != Some(key)
                {
                    self.act(Action::Select(key.into()), window, cx);
                }
                cx.notify();
                return;
            }
            "deleteNote" => {
                if let Some(id) = value.as_str() {
                    self.set_mark(id, "note", Value::Null, cx);
                }
                return;
            }
            "pin" => {
                let id = value.as_str().unwrap_or_default();
                self.set_mark(
                    id,
                    "pinned",
                    json!(!boolean(&self.marks()[id], "pinned")),
                    cx,
                );
                return;
            }
            _ if key.starts_with("dialog.") => {
                if let Some(modal) = &mut self.modal {
                    if !modal.args.is_object() {
                        modal.args = json!({});
                    }
                    modal.args[&key[7..]] = value;
                }
                cx.notify();
                return;
            }
            "settingsSection" => {
                if let Some(index) = settings::SECTIONS
                    .iter()
                    .position(|section| Some(*section) == value.as_str())
                {
                    self.settings_rail.open_at(index);
                }
                if self.page != "settings" {
                    self.act(Action::Page("settings".into()), window, cx);
                }
            }
            _ if key.starts_with("filter.") => {
                self.set_filter(&key[7..], value.as_str().unwrap_or("all"), cx);
                cx.notify();
                return;
            }
            _ => {}
        }
        self.prefs.set(key, value);
        // Columns set as a whole (by a test control) still tell the sampler
        // which counters the rows need.
        if key == columns::PREFERENCE {
            self.sync_extra_counters(true);
        }
        cx.notify();
    }
    /// Shows a process in the list: clears the search, unfolds its category, group
    /// and ancestors, selects it, opens the details and scrolls to it.
    pub(in crate::frontend) fn reveal(
        &mut self,
        process: &argus_core::ProcessRow,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self
            .visibility_rules("processes")
            .is_some_and(|rules| rules.hides_process(process))
        {
            self.prefs.set(visibility::preference("processes"), false);
        }
        self.query.clear();
        self.search.update(cx, |s, cx| s.set_value("", window, cx));
        if let Some(users) = self.user_groups() {
            let group = users.id_of(process).to_owned();
            self.fold_user(&group, false);
        }
        let app = self.app_row_key(process);
        let identity = model::identity(process);
        if self.view == "apps" {
            self.expanded.insert(app);
        } else if self.view == "tree"
            && let Some(snapshot) = self.snapshot.as_ref()
        {
            let mut child = process;
            let mut visited = HashSet::from([identity.clone()]);
            for _ in 0..snapshot.processes.len() {
                if child.ppid == 0 {
                    break;
                }
                let Some(next) = snapshot
                    .processes
                    .iter()
                    .find(|p| p.pid == child.ppid && p.create_time <= child.create_time)
                else {
                    break;
                };
                let next_id = model::identity(next);
                if !visited.insert(next_id.clone()) {
                    break;
                }
                self.tree_expanded.insert(next_id);
                child = next;
            }
        }
        let section = if process.app_window {
            "apps"
        } else if process.windows_process {
            "windows"
        } else {
            "background"
        };
        self.sections.remove(section);
        self.prefs.set(
            "collapsedSections",
            self.sections.iter().collect::<Vec<_>>(),
        );
        self.rebuild_rows(false, cx);
        self.reveal_details();
        self.last_select = None;
        self.act(Action::Select(identity.clone()), window, cx);
        if let Some(index) = self.rows.iter().position(|row| row.key == identity)
            && let Some(table) = &self.table
        {
            table.update(cx, |state, cx| state.scroll_to_row(index, cx));
        }
    }
}
