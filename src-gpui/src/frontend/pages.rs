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
pub(super) use about::UpdateCheck;
use argus_view_logic::fonts::FontRole;
pub(super) use details::{ExitedDetails, cpu_time, date_time};
use gpui_kit::component::ActiveTheme;
pub(super) use settings::{AdapterListing, FontTarget, PluginPanel, monitor_family};
impl Desktop {
    pub(in crate::frontend) fn page_content(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if self.nav.page != Page::History {
            self.perf.history.release_detached();
            self.perf.history_parked.release_detached();
        }
        // The process page comes back with its details pane as it is then.
        if self.nav.page != Page::Processes {
            self.charts.pane_fade.leave(&self.charts.live_motions);
        }
        match self.nav.page {
            Page::Processes => {
                self.process.details_width.advance(window, cx);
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
                // A hidden pane shown for one row (`details_peek`) is done
                // with once that row is no longer selected: selecting it
                // again later keeps the pane hidden.
                if self.process.details_peek.is_some()
                    && self.details_target() != self.process.details_peek.as_deref()
                {
                    self.process.details_peek = None;
                }
                // The pane fades where it is and nothing slides. Meanwhile the
                // list runs on under it, and shows there as much as the pane
                // has faded: neither edge moves, and no part of the window is
                // empty or changes at once. The columns keep the widths they
                // have beside the pane until it is gone (`table_view`), so
                // that a selection that comes back sooner finds them in place.
                let width = if self.details_present(cx) {
                    px(self.details_display_width(window))
                } else {
                    px(0.)
                };
                // After the pane: the columns share the room it leaves them.
                let table = self.table_view(window, cx);
                let pane = (width > px(0.)).then(|| self.details_pane(width, cx));
                let (fade, motions) = (&self.charts.pane_fade, &self.charts.live_motions);
                let under = fade.crossing(motions);
                let list = div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .bottom_0()
                    .right(if under { px(0.) } else { width })
                    .child(table);
                // Drawn here rather than in the table, at the list's edge:
                // the bar, and under it the list's groups beside it. While
                // the pane fades, they also go or come at the edge beside it.
                let mut edges: Vec<AnyElement> = Vec::new();
                let rail = self.table_group_rail();
                let bar = self.table_scrollbar(cx);
                let list = if under {
                    let beside = if gpui_kit::gpui::is_right_to_left_interface() {
                        width
                    } else {
                        -width
                    };
                    let beside = |part: AnyElement| {
                        let part = shift::shifted(part, point(beside, px(0.)), 1.);
                        fade.draw_pane(part, motions)
                    };
                    edges.extend(self.table_group_rail().map(beside));
                    edges.extend(
                        self.table_scrollbar(cx)
                            .map(|bar| bar.named("table-scrollbar-beside"))
                            .map(|bar| beside(bar.into_any_element())),
                    );
                    edges.extend(rail.map(|rail| fade.draw_under(rail)));
                    edges.extend(bar.map(|bar| fade.draw_under(bar)));
                    if self.shows_treemap() {
                        let tiles = div()
                            .absolute()
                            .top_0()
                            .left_0()
                            .bottom_0()
                            .right(width)
                            .child(self.treemap_beside(width, window, cx));
                        edges.push(fade.draw_pane(tiles, motions));
                        // The two widths make up for each other all over: the
                        // blocks let the card through, and twice the same one
                        // would be darker than once.
                        fade.draw_under(list)
                    } else {
                        if let Some([own, beside]) = self.table_columns_scrollbars(width, cx) {
                            edges.push(fade.draw_under(own));
                            edges.push(fade.draw_pane(beside, motions));
                        }
                        shift::live_end(list, fade.under(), width).into_any_element()
                    }
                } else {
                    edges.extend(rail);
                    edges.extend(bar.map(|bar| bar.into_any_element()));
                    list.into_any_element()
                };
                // A search narrows the list: an accent ring around it says so at a glance.
                let filtered = self.process.searching_in(self.nav.page);
                let accent = self.nav.palette.accent;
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
                                        self.nav.palette.stroke
                                    })
                                    .rounded(px(8.))
                                    .overflow_hidden()
                                    .bg(self.nav.palette.layer)
                                    .child(list)
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .min_h_0()
                                            .relative()
                                            // The accent header separator, over the
                                            // table's own (its component colour).
                                            .when(filtered && !self.shows_treemap(), |d| {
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
                                    .children(edges)
                                    // On Mica, blending the fading pane into the card
                                    // in one surface can flash on screen. Keep the
                                    // original fades and let DWM combine the two.
                                    .when(under && crate::platform::supports_backdrop(), |card| {
                                        card.child(
                                            canvas(
                                                |_, _, _| {},
                                                |bounds, _, window, _| {
                                                    window.separate_composition_layers(bounds);
                                                },
                                            )
                                            .absolute()
                                            .inset_0(),
                                        )
                                    })
                                    .children(pane),
                            ),
                    )
                    .child(self.vitals_splitter(window, cx))
                    .into_any_element()
            }
            Page::Performance => self.performance_view(window, cx),
            Page::History => self.history_view(window, cx),
            Page::Components => self.components_view(window, cx),
            Page::Settings => self.settings_view(window, cx),
            Page::About => self.about_view(window, cx),
            Page::Services | Page::Startup | Page::Network => {
                let table = self.table_view(window, cx);
                let footer = match self.nav.page {
                    Page::Services => {
                        let items = self
                            .net_lists
                            .services
                            .as_deref()
                            .map(Vec::as_slice)
                            .unwrap_or(&[]);
                        let running = items.iter().filter(|s| s.state == "running").count();
                        Some((
                            tr!("services.summary", running = running, total = items.len()),
                            label("services.manageHint"),
                        ))
                    }
                    Page::Startup => {
                        let items = self
                            .net_lists
                            .startup
                            .as_deref()
                            .map(Vec::as_slice)
                            .unwrap_or(&[]);
                        let enabled = items.iter().filter(|s| s.enabled).count();
                        Some((
                            tr!("startup.summary", enabled = enabled, total = items.len()),
                            label("startup.note"),
                        ))
                    }
                    Page::Network => {
                        let (listen, est, udp) = self.net_lists.connection_counts;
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
                    .border_color(self.nav.palette.stroke)
                    .rounded(px(8.))
                    .overflow_hidden()
                    .bg(self.nav.palette.layer)
                    .child(div().flex_1().min_h_0().child(table))
                    .when_some(footer, |d, (summary, note)| {
                        d.child(
                            div()
                                .flex_shrink_0()
                                .px_3()
                                .py_1p5()
                                .border_t_1()
                                .border_color(self.nav.palette.stroke)
                                .flex()
                                .justify_between()
                                .items_center()
                                .gap_3()
                                .text_size(theme::font(12.))
                                .text_color(self.nav.palette.muted)
                                .child(summary)
                                .child(div().truncate().child(note)),
                        )
                    })
                    .into_any_element()
            }
        }
    }
    /// A column filter of the page's list as its header menu offers it: each
    /// choice, checked when it is the one in force.
    pub(in crate::frontend) fn filter_menu(&self, filter: &tables::ColumnFilter) -> Vec<MenuItem> {
        let selected = self
            .table_chrome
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
                    FrontendAction::SetFilter {
                        preference: filter.preference,
                        choice: choice.to_owned(),
                    },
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
        if self.nav.page == Page::History {
            return self.history_controls(cx);
        }
        div().into_any_element()
    }

    pub(in crate::frontend) fn configure_privilege(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.request(
            crate::app_command::AppCommand::CompleteOnboarding {
                version: welcome::configuration()["onboardingVersion"]
                    .as_u64()
                    .unwrap_or(0) as u32,
            },
            Some(Answer::Settings),
            crate::app_command::RequestMeta::default(),
            window,
            cx,
        );
        self.act(FrontendAction::CloseOverlay, window, cx);
        self.set_settings_section("privilege", window, cx);
    }

    pub(in crate::frontend) fn set_history_page_and_load(
        &mut self,
        next: history::Source,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.set_history_page(next) && self.nav.page == Page::History {
            // The process list goes, or comes anew, without a word of the pointer.
            self.table_chrome.pointer_in_table = false;
            self.release_hidden_input_focus(window, cx);
            self.load_history(window, cx);
        }
        cx.notify();
    }

    pub(in crate::frontend) fn dispatch_watch_process(
        &mut self,
        value: Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.pending.values().any(|pending| {
            matches!(
                &pending.command,
                crate::app_command::PendingCommand::WatchProcess { op } if *op != "status"
            )
        }) {
            return;
        }
        let generation = self.perf.watch_generation.unwrap_or(0) + 1;
        self.perf.watch_generation = Some(generation);
        if self.options.fixture.is_some() {
            self.trace.watch_action = Some(value.clone());
        }
        if let Ok(action) = serde_json::from_value::<argus_core::watch::WatchAction>(value) {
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
    }

    pub(in crate::frontend) fn go_to_service(
        &mut self,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.act(FrontendAction::Page(Page::Services), window, cx);
        // Like showService: a remembered search or filter must not
        // hide the service being shown.
        self.clear_search(window, cx);
        self.clear_filters(Page::Services, cx);
        self.process.selected.insert(Page::Services, name.into());
    }

    pub(in crate::frontend) fn clear_search(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.nav.page == Page::Processes {
            self.process.search_folds.clear();
        }
        self.process.query.clear();
        self.process
            .search
            .update(cx, |s, cx| s.set_value("", window, cx));
        self.rebuild_rows(false, cx);
    }

    pub(in crate::frontend) fn reveal_process_payload(
        &mut self,
        value: Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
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
            self.act(FrontendAction::CloseOverlay, window, cx);
            self.act(FrontendAction::Page(Page::Processes), window, cx);
            self.locate_process(&process, value["selectOnly"] != true, window, cx);
        } else {
            self.notify_toast(
                widgets::ToastKind::Info,
                tr!("processes.pidExited", pid = value["pid"]),
            );
        }
    }

    pub(in crate::frontend) fn update_rule_enabled(
        &mut self,
        id: Value,
        delete: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // A rule's id is a text: anything else names none of them.
        let id = id.as_str().map(str::to_owned);
        let edit = crate::frontend::backend::settings_edit::rules(move |rules| {
            let id = id.as_deref();
            if delete {
                rules.retain(|rule| Some(rule.id.as_str()) != id);
            } else {
                for rule in rules {
                    if Some(rule.id.as_str()) == id {
                        rule.enabled = !rule.enabled;
                    }
                }
            }
        });
        self.edit_settings(edit, window, cx);
    }

    pub(in crate::frontend) fn open_details_key(
        &mut self,
        key: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(peek) = key
            .map(str::to_owned)
            .or_else(|| self.process.selected.get(&Page::Processes).cloned())
        {
            self.reveal_details(&peek);
        }
        if let Some(key) = key
            && self
                .process
                .selected
                .get(&self.nav.page)
                .map(String::as_str)
                != Some(key)
        {
            self.act(FrontendAction::Select(key.into()), window, cx);
        }
        cx.notify();
    }

    pub(in crate::frontend) fn toggle_pin(&mut self, id: &str, cx: &mut Context<Self>) {
        self.set_mark(
            id,
            "pinned",
            json!(!boolean(&self.marks()[id], "pinned")),
            cx,
        );
    }

    pub(in crate::frontend) fn set_settings_section(
        &mut self,
        section: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.clear_section_search("settings", window, cx);
        self.nav.located = None;
        if let Some(index) = settings::SECTIONS.iter().position(|s| *s == section) {
            self.nav.settings_rail.open_at(index);
        }
        if self.nav.page != Page::Settings {
            self.act(FrontendAction::Page(Page::Settings), window, cx);
        }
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
            // The marks after the names: the rows and their widths are laid
            // out again; the history table reads them as it is drawn.
            argus_view_logic::name_marks::HUNG
            | argus_view_logic::name_marks::SIGNATURE
            | argus_view_logic::name_marks::X86
            | argus_view_logic::name_marks::ELEVATED => {
                self.prefs.set(key, value.as_bool().unwrap_or(true));
                // Programs are checked while their mark is shown.
                self.sync_extra_counters();
                self.rebuild_rows(false, cx);
                cx.notify();
                return;
            }
            argus_view_logic::featured::ONLY | argus_view_logic::featured::PREFERENCE => {
                self.prefs.set(key, value);
                self.rebuild_rows(false, cx);
                cx.notify();
                return;
            }
            tables::HOLD_ORDER => {
                self.prefs.set(key, value.as_bool().unwrap_or(true));
                // Turned off under the pointer: the rows re-sort at once.
                if self.nav.page == Page::Processes {
                    self.rebuild_rows(self.holds_order(), cx);
                } else if self.nav.page == Page::Startup {
                    self.schedule_startup_order(Duration::ZERO, cx);
                } else if self.nav.page == Page::History {
                    self.history_table_redraw(window, cx);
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
            model::TYPE_GROUPING => {
                self.prefs
                    .set(key, model::TypeGrouping::parse(&value).key());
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
                self.nav.ui_scale = scale;
                self.prefs.set(key, scale);
                // Once this update is over: the new scale resizes the viewport at
                // once, and the window's bounds observers update the desktop,
                // which may not be updated twice at a time.
                window.defer(cx, move |window, cx| {
                    appearance::apply_scale(scale, window, cx)
                });
                self.restyle_rules(cx);
                self.restyle_editor(cx);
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
                self.nav.font_size = size;
                self.prefs.set(key, size);
                appearance::apply_font_size(size);
                // Applying the theme again carries the size to the components;
                // every view draws its text again.
                self.set_theme(self.nav.palette.dark, window, cx);
                window.refresh();
                return;
            }
            appearance::FONT_FAMILY | appearance::MONO_FAMILY => {
                let Some(role) = FontRole::of_key(key) else {
                    return;
                };
                // Null for the theme's family: a name that is no family's
                // saves as that too.
                let family = argus_view_logic::fonts::saved(&value);
                self.prefs.set(key, &family);
                theme::choose_font(role, family);
                // As for the font size; measurements kept across frames
                // follow `theme::font_epoch`.
                self.set_theme(self.nav.palette.dark, window, cx);
                window.refresh();
                return;
            }
            "diskPage" => {
                self.perf.disk_page = DevicePage::saved(value.as_str().unwrap_or_default());
            }
            "historyPage" => {
                let page = history::Source::named(value.as_str().unwrap_or_default());
                self.set_history_page_and_load(page, window, cx);
                return;
            }
            DISK_RAW_HEX => self.perf.disk_raw_hex = value.as_bool().unwrap_or(false),
            "navPosition" => self.nav.nav_top = value.as_str() != Some("side"),
            "navExpanded" => self
                .nav
                .side_nav
                .set_expanded(value.as_bool().unwrap_or(false)),
            "historyRange" => {
                if let Some(id) = value.as_str() {
                    self.history_range_preference(id, window, cx);
                    self.prefs.set(key, value);
                    return;
                }
            }
            "updateCheck" | "updateChannel" | "updateRoute" | "updateProxy" => {
                use crate::frontend::backend::settings_edit::{UpdateChange, update_settings};
                // The update settings are saved together: those held as the
                // command is sent, with the one named changed.
                let change = match key {
                    "updateCheck" => Some(UpdateChange::Check(value.as_bool().unwrap_or(false))),
                    "updateChannel" => serde_json::from_value(value)
                        .ok()
                        .map(UpdateChange::Channel),
                    "updateRoute" => serde_json::from_value(value).ok().map(UpdateChange::Route),
                    // "updateProxy", the last of the four.
                    _ => Some(UpdateChange::Proxy(
                        value.as_str().unwrap_or_default().to_owned(),
                    )),
                };
                // A channel or a route that is none saves nothing.
                if let Some(change) = change {
                    self.edit_settings(update_settings(change), window, cx);
                }
                return;
            }
            _ => {}
        }
        self.prefs.set(key, value);
        // Columns set as a whole (by a test control) still tell the sampler
        // which counters the rows need.
        if key == columns::PREFERENCE {
            self.sync_extra_counters();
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
        self.locate_process(process, true, window, cx);
    }

    /// A status alert selects the row without forcing a closed pane open.
    fn locate_process(
        &mut self,
        process: &argus_core::ProcessRow,
        show_details: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self
            .visibility_rules(Page::Processes)
            .is_some_and(|rules| rules.hides_process(process))
        {
            self.prefs
                .set(visibility::preference(Page::Processes), false);
        }
        // Likewise a process the featured filter leaves out.
        if self
            .featured_filter()
            .is_some_and(|featured| !featured.features(process))
        {
            self.prefs.set(argus_view_logic::featured::ONLY, false);
        }
        self.process.search_folds.clear();
        self.process.query.clear();
        self.process
            .search
            .update(cx, |s, cx| s.set_value("", window, cx));
        if let Some(users) = self.user_groups() {
            let group = users.id_of(process).to_owned();
            self.fold_user(&group, false);
        }
        let app = self.app_row_key(process);
        let identity = model::identity(process);
        if self.process.view == ProcessView::Apps {
            self.process.expanded.insert(app.clone());
        } else if self.process.view == ProcessView::Tree
            && let Some(snapshot) = self.snapshot.as_ref()
        {
            let mut child = process;
            let mut visited = HashSet::from([identity.clone()]);
            for _ in 0..snapshot.processes.len() {
                if child.ppid == 0 {
                    break;
                }
                let Some(next) = snapshot.processes.iter().find(|p| {
                    p.pid != child.pid && p.pid == child.ppid && model::parent_predates(p, child)
                }) else {
                    break;
                };
                let next_id = model::identity(next);
                if !visited.insert(next_id.clone()) {
                    break;
                }
                self.process.tree_expanded.insert(next_id);
                child = next;
            }
        }
        // The category of the row it is listed in: its app's, in the apps view,
        // from the members the list shows (as `process_rows` files the row).
        let section = match self.snapshot.as_deref() {
            Some(snapshot) if self.process.view == ProcessView::Apps => {
                let keys = model::AppKeys::of(&snapshot.processes);
                let (key, _) = model::split_scope(&app);
                let rules = self.visibility_rules(Page::Processes);
                let featured = self.featured_filter();
                let shown: Vec<&argus_core::ProcessRow> = keys
                    .members(&snapshot.processes, key)
                    .filter(|p| {
                        rules.as_ref().is_none_or(|rules| !rules.hides_process(p))
                            && featured
                                .as_ref()
                                .is_none_or(|featured| featured.features(p))
                    })
                    .collect();
                if shown.is_empty() {
                    model::SectionKind::of([process])
                } else {
                    model::SectionKind::of(shown)
                }
            }
            _ => model::SectionKind::of([process]),
        };
        self.process.sections.remove(section.key());
        self.prefs.set(
            "collapsedSections",
            self.process.sections.iter().collect::<Vec<_>>(),
        );
        self.rebuild_rows(false, cx);
        // The distribution view has a block for the program, none for one of
        // its processes.
        if self.shows_treemap()
            && let Some(row) = self.process.rows.iter().find(|row| {
                row.section.is_none() && row.members().any(|p| model::identity(p) == identity)
            })
        {
            let key = row.key.clone();
            if show_details {
                self.reveal_details(&key);
            }
            self.act(FrontendAction::Select(key), window, cx);
            return;
        }
        if show_details {
            self.reveal_details(&identity);
        }
        self.act(FrontendAction::Select(identity.clone()), window, cx);
        // In the middle of the list, clear of the headings held at its top;
        // a row that shows already stays where it is.
        self.bring_into_view(identity, ScrollStrategy::Center, false, cx);
    }
}
