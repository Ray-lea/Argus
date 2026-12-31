//! The history's cards on the Settings page, under data and history: whether
//! it records, what it records and how many processes a frame keeps, how long
//! and how much it keeps, how older days are merged, where the records are
//! kept, and what they take now.
use super::super::section_rail::SectionCard;
use super::super::settings::short_time;
use super::*;
use crate::frontend::widgets::{ButtonExt, Tone};
use crate::platform::file_picker::Pick;
use argus_app::commands::HistoryUsageView;
use argus_core::history::{HistoryDetail, RecordGroups, WriteFailure};

/// What keeps the records from their folder, as the notice and the card say it.
fn not_saved_key(failure: WriteFailure) -> &'static str {
    match failure {
        WriteFailure::Denied => "history.notSaved.denied",
        WriteFailure::Full => "history.notSaved.full",
        WriteFailure::Other => "history.notSaved.other",
    }
}

/// The time limits offered, in days, and the size limits, in MiB; 0 is none.
const KEEP_DAYS: [u64; 7] = [7, 14, 30, 90, 180, 365, 0];
const KEEP_MIB: [u64; 7] = [256, 512, 1024, 2048, 5120, 10240, 0];
const MIB: u64 = 1 << 20;
/// How older days are kept, in the order offered.
const DETAILS: [HistoryDetail; 3] = [
    HistoryDetail::Full,
    HistoryDetail::Minute7,
    HistoryDetail::Minute30,
];
/// Processes a frame keeps: about 20, about 40, every active one.
const PROCESSES: [u64; 3] = [20, 40, 0];
/// A merged day beside its five-second records: 12.8 % in a day's replay.
const MERGED: f64 = 0.13;
/// Whether a group of readings is recorded.
type Recorded = fn(&RecordGroups) -> bool;
/// What can be left out, in the order shown: whether it is read through the
/// privileged service when Argus runs with standard rights, and whether it
/// is recorded.
const GROUPS: [(&str, bool, Recorded); 12] = [
    ("cpuExtra", false, |record| record.cpu_extra),
    ("sensors", true, |record| record.sensors),
    ("memoryDetail", false, |record| record.memory_detail),
    ("counts", false, |record| record.counts),
    ("disks", false, |record| record.disks),
    ("nics", false, |record| record.nics),
    ("gpus", false, |record| record.gpus),
    ("npus", false, |record| record.npus),
    ("batteryDetail", false, |record| record.battery_detail),
    ("processDisk", false, |record| record.process_disk),
    ("processNetwork", true, |record| record.process_network),
    ("processGpu", false, |record| record.process_gpu),
];

/// After how many days older days are merged into a frame a minute; never
/// while every record is kept.
fn merged_after(detail: HistoryDetail) -> Option<u64> {
    match detail {
        HistoryDetail::Full => None,
        HistoryDetail::Minute7 => Some(7),
        HistoryDetail::Minute30 => Some(30),
    }
}

/// What `days` of records take at `per_day` bytes a day, merged after `merge` days.
fn kept_bytes(days: u64, per_day: f64, merge: Option<u64>) -> f64 {
    match merge {
        None => days as f64 * per_day,
        Some(merge) => {
            days.min(merge) as f64 * per_day + days.saturating_sub(merge) as f64 * per_day * MERGED
        }
    }
}

/// How many whole days fit in `bytes` (at most ten years).
fn days_in(bytes: u64, per_day: f64, merge: Option<u64>) -> u64 {
    let mut days = 0;
    while days < 3650 && kept_bytes(days + 1, per_day, merge) <= bytes as f64 {
        days += 1;
    }
    days
}

impl Desktop {
    /// The recorder has started failing to write its folder: a notice that
    /// leads to where the folder is changed, which says it too until the
    /// records reach a folder again.
    pub(in crate::frontend) fn history_not_saved(
        &mut self,
        failure: WriteFailure,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use crate::frontend::widgets::{Handler, ToastKind};
        let locate: Handler = std::rc::Rc::new(
            |this: &mut Desktop, window: &mut Window, cx: &mut Context<Desktop>| {
                this.locate_setting("data", "historyPlace", window, cx)
            },
        );
        self.toast_with(
            ToastKind::Error,
            label(not_saved_key(failure)),
            15000,
            vec![(label("history.notSaved.locate"), locate)],
        );
        self.history_saving_changed(window, cx);
    }

    /// Whether the records reach their folder has changed: the settings read
    /// it again, if they have read it at all (opening them reads it anyway).
    pub(in crate::frontend) fn history_saving_changed(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use crate::app_command::{AppCommand, RequestMeta};
        if self.held.history_usage.came() {
            self.request(
                AppCommand::HistoryUsage,
                Some(Answer::HistoryUsage),
                RequestMeta::default(),
                window,
                cx,
            );
        }
        cx.notify();
    }

    /// The history's cards, in the order the settings list them.
    pub(in crate::frontend) fn history_cards(
        &self,
        cards: &mut Vec<SectionCard>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.held.settings.unread {
            cards.push(self.setting_text(
                "history",
                "HistoryIcon",
                "settings.data.history.title",
                "app.settingsUnread",
                vec![],
            ));
            return;
        }
        let usage = self.held.history_usage.get();
        let on = self.held.settings.history;
        cards.push(self.history_recording_card(window, cx));
        let screen_off = self.toggle(
            "historyScreenOffOnAc",
            label("settings.data.history.record.screenOffOnAc"),
            self.held.settings.history_screen_off_on_ac,
            false,
            |this, enabled, window, cx| {
                this.history_set(json!({ "screenOffOnAc": enabled }), window, cx);
            },
            window,
            cx,
        );
        cards.push(
            self.setting_text(
                "historyScreenOffOnAc",
                "HistoryIcon",
                "settings.data.history.record.screenOffOnAc",
                "settings.data.history.record.screenOffOnAcDesc",
                vec![screen_off],
            )
            .folded("historyScreenOffOnAc", on),
        );
        // What is recorded matters only while it records. The limits, the
        // merging and the folder still hold the records kept: maintenance
        // goes on while it is off.
        cards.push(
            self.history_record_card(usage, cx)
                .folded("historyRecord", on),
        );
        cards.push(self.history_limit_card(usage, cx));
        cards.push(self.history_detail_card(cx));
        cards.push(self.history_place_card(usage, cx));
        cards.push(self.history_saved_card(usage, cx));
    }

    /// Whether readings that need the privileged service are read: Argus runs
    /// as administrator, or the service runs and lets it in.
    fn history_service_ready(&self) -> bool {
        self.held.info.elevated
            || self
                .held
                .privilege
                .get()
                .is_some_and(widgets::service_connected)
    }

    /// Saves a part of the history's options; the rest stay as they are.
    fn history_set(&mut self, options: Value, window: &mut Window, cx: &mut Context<Self>) {
        if let Ok(options) = serde_json::from_value(options) {
            self.request(
                crate::app_command::AppCommand::SetHistoryOptions { options },
                Some(Answer::Settings),
                crate::app_command::RequestMeta::default(),
                window,
                cx,
            );
        }
    }

    fn history_recording_card(&self, window: &mut Window, cx: &mut Context<Self>) -> SectionCard {
        let history = self.held.settings.history;
        let toggle = self.setting_toggle(
            "history",
            "settings.data.history.title",
            history,
            |enabled| crate::app_command::AppCommand::SetHistoryEnabled { enabled },
            window,
            cx,
        );
        self.setting_text(
            "history",
            "HistoryIcon",
            "settings.data.history.title",
            if history {
                "settings.data.history.on"
            } else {
                "settings.data.history.off"
            },
            vec![toggle],
        )
    }

    /// What is recorded: the groups that can be left out, each with what it
    /// holds, the processes a frame keeps, and what a day takes.
    fn history_record_card(
        &self,
        usage: Option<&HistoryUsageView>,
        cx: &mut Context<Self>,
    ) -> SectionCard {
        let p = self.nav.palette;
        let settings = &self.held.settings;
        let ready = self.history_service_ready();
        let option = |key: &'static str, on: bool, fixed: bool, badge: Option<AnyElement>| {
            div()
                .id(SharedString::from(format!("history-record-{key}")))
                .flex()
                .items_start()
                .gap(px(8.))
                .min_w_0()
                .when(!fixed, |d| d.cursor_pointer())
                .child(div().pt(px(1.)).child(self.check_box(on, fixed)))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .min_w_0()
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap(px(6.))
                                .child(label(&format!("settings.data.history.record.{key}")))
                                .children(badge),
                        )
                        .child(
                            div()
                                .text_size(theme::font(12.))
                                .text_color(p.muted)
                                .child(label(&format!("settings.data.history.record.{key}Desc"))),
                        ),
                )
                .when(!fixed, |d| {
                    d.on_click(cx.listener(move |this, _, window, cx| {
                        let options = json!({ "record": { key: !on } });
                        this.history_set(options, window, cx);
                    }))
                })
                .into_any_element()
        };
        let mut grid = div()
            .grid()
            .grid_cols(2)
            .gap_x(px(24.))
            .gap_y(px(10.))
            .child(option(
                "always",
                true,
                true,
                Some(self.history_badge(None, label("settings.data.history.record.alwaysBadge"))),
            ));
        for (key, service, recorded) in GROUPS {
            if key == "npus"
                && self
                    .snapshot
                    .as_ref()
                    .is_none_or(|s| s.hardware.npus.is_empty())
                && !self.perf.history.channels.iter().any(|c| c.key == "npu")
            {
                continue;
            }
            let on = recorded(&settings.history_record);
            let badge = service.then(|| {
                if ready {
                    self.history_badge(
                        Some(("ShieldCheckIcon", p.muted)),
                        label("history.menu.byService"),
                    )
                } else {
                    self.history_badge(
                        Some(("ShieldAlertIcon", p.io)),
                        label("history.menu.needsService"),
                    )
                }
            });
            grid = grid.child(option(key, on, false, badge));
        }
        let processes = u64::from(settings.history_processes);
        let select = self.select(
            "history-processes",
            label("settings.data.history.record.processes"),
            PROCESSES
                .iter()
                .map(|n| label(&format!("settings.data.history.record.processes{n}")))
                .collect(),
            PROCESSES.iter().position(|n| *n == processes),
            false,
            move |this, index, window, cx| {
                this.history_set(json!({ "processes": PROCESSES[index] }), window, cx);
            },
            cx,
        );
        let per_day = usage.map_or(0., |u| u.usage.estimate.bytes_per_day as f64);
        let body = div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(grid)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .child(label("settings.data.history.record.processes"))
                            .child(
                                div()
                                    .text_size(theme::font(12.))
                                    .text_color(p.muted)
                                    .child(label("settings.data.history.record.processesDesc")),
                            ),
                    )
                    .child(select),
            )
            .when(per_day > 0., |d| {
                d.child(
                    div()
                        .text_size(theme::font(12.))
                        .text_color(p.muted)
                        .child(tr!(
                            "settings.data.history.record.estimate",
                            size = theme::bytes(per_day, false)
                        )),
                )
            })
            .into_any_element();
        self.setting_with_body(
            "historyRecord",
            "LayersIcon",
            "settings.data.history.record.title",
            "settings.data.history.record.desc",
            body,
        )
    }

    /// A quiet framed note beside an option: always recorded, or the service.
    fn history_badge(&self, glyph: Option<(&str, Hsla)>, text: String) -> AnyElement {
        let p = self.nav.palette;
        div()
            .flex()
            .items_center()
            .gap(px(4.))
            .h(px(18.))
            .px(px(5.))
            .border_1()
            .border_color(p.stroke_strong)
            .rounded(px(4.))
            .text_size(theme::font(11.))
            .text_color(p.muted)
            .whitespace_nowrap()
            .when_some(glyph, |d, (glyph, color)| {
                d.child(icon(glyph, color).size(px(12.)))
            })
            .child(text)
            .into_any_element()
    }

    /// How long and how much is kept: either limit or none, the first reached
    /// applying; what the two give with what a day takes now.
    fn history_limit_card(
        &self,
        usage: Option<&HistoryUsageView>,
        cx: &mut Context<Self>,
    ) -> SectionCard {
        let p = self.nav.palette;
        let settings = &self.held.settings;
        let days = settings.history_keep_days.map(u64::from).filter(|d| *d > 0);
        let bytes = settings.history_keep_bytes.filter(|b| *b > 0);
        let merge = merged_after(settings.history_detail);
        let time = self.select(
            "history-keep-days",
            label("settings.data.history.limit.time"),
            KEEP_DAYS
                .iter()
                .map(|d| match d {
                    0 => label("settings.data.history.limit.none"),
                    365 => label("settings.data.history.limit.year"),
                    d => tr!("settings.data.history.limit.days", count = *d),
                })
                .collect(),
            KEEP_DAYS.iter().position(|d| Some(*d) == days.or(Some(0))),
            false,
            move |this, index, window, cx| {
                let value = KEEP_DAYS[index];
                let narrower = value != 0 && days.is_none_or(|d| value < d);
                let options = json!({ "keepDays": (value != 0).then_some(value) });
                this.history_confirm_limit(narrower, options, window, cx);
            },
            cx,
        );
        let size = self.select(
            "history-keep-bytes",
            label("settings.data.history.limit.space"),
            KEEP_MIB
                .iter()
                .map(|m| match m {
                    0 => label("settings.data.history.limit.none"),
                    m => theme::bytes((m * MIB) as f64, false),
                })
                .collect(),
            KEEP_MIB
                .iter()
                .position(|m| Some(m * MIB) == bytes.or(Some(0))),
            false,
            move |this, index, window, cx| {
                let value = KEEP_MIB[index] * MIB;
                let narrower = value != 0 && bytes.is_none_or(|b| value < b);
                let options = json!({ "keepBytes": (value != 0).then_some(value) });
                this.history_confirm_limit(narrower, options, window, cx);
            },
            cx,
        );
        let per_day = usage.map_or(0., |u| u.usage.estimate.bytes_per_day as f64);
        let desc = match (days, bytes) {
            (None, None) => div()
                .text_color(p.danger)
                .child(label("settings.data.history.limit.unbounded")),
            _ if per_day <= 0. => div().child(label("settings.data.history.limit.desc")),
            _ => {
                let by_size = bytes.map(|b| days_in(b, per_day, merge));
                let kept = match (days, by_size) {
                    (Some(d), Some(s)) => d.min(s),
                    (Some(d), None) => d,
                    (None, Some(s)) => s,
                    (None, None) => 0,
                };
                let by = if by_size.is_some_and(|s| days.is_none_or(|d| s < d)) {
                    "settings.data.history.limit.bySpace"
                } else {
                    "settings.data.history.limit.byTime"
                };
                div()
                    .flex()
                    .flex_col()
                    .child(label("settings.data.history.limit.desc"))
                    .child(tr!(
                        "settings.data.history.limit.estimate",
                        count = kept,
                        by = label(by),
                        size = theme::bytes(kept_bytes(kept, per_day, merge), false)
                    ))
            }
        };
        let caption = |key: &str| {
            div()
                .text_size(theme::font(12.))
                .text_color(p.muted)
                .child(label(key))
                .into_any_element()
        };
        let title = label("settings.data.history.limit.title");
        let element = self.setting(
            "historyLimit",
            self.glyph("CalendarRangeIcon"),
            title.clone(),
            Some(desc.into_any_element()),
            None,
            vec![
                caption("settings.data.history.limit.time"),
                time,
                caption("settings.data.history.limit.space"),
                size,
            ],
        );
        SectionCard::new(
            element,
            [
                title,
                label("settings.data.history.limit.desc"),
                label("settings.data.history.limit.time"),
                label("settings.data.history.limit.space"),
            ],
        )
    }

    /// Saves a limit, asking first when it is narrower: what no longer fits goes.
    fn history_confirm_limit(
        &mut self,
        narrower: bool,
        options: Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !narrower {
            self.history_set(options, window, cx);
            return;
        }
        self.ask(
            label("settings.data.history.limit.confirmTitle"),
            label("settings.data.history.limit.confirmBody"),
            label("settings.data.history.limit.apply"),
            true,
            move |this, window, cx| this.history_set(options.clone(), window, cx),
            window,
            cx,
        );
    }

    /// How days past a week or a month are kept: every five-second frame, or
    /// one frame a minute.
    fn history_detail_card(&self, cx: &mut Context<Self>) -> SectionCard {
        let current = self.held.settings.history_detail;
        let merge_now = merged_after(current);
        let select = self.select(
            "history-detail",
            label("settings.data.history.detail.title"),
            DETAILS
                .iter()
                .map(|detail| label(&format!("settings.data.history.detail.{}", detail.as_str())))
                .collect(),
            DETAILS.iter().position(|detail| *detail == current),
            false,
            move |this, index, window, cx| {
                let detail = DETAILS[index];
                let merge = merged_after(detail);
                let options = json!({ "detail": detail.as_str() });
                // Merging sooner than now loses detail that cannot come back.
                let sooner = merge.is_some_and(|m| merge_now.is_none_or(|now| m < now));
                if !sooner {
                    this.history_set(options, window, cx);
                    return;
                }
                this.ask(
                    label("settings.data.history.detail.confirmTitle"),
                    tr!(
                        "settings.data.history.detail.confirmBody",
                        count = merge.unwrap_or(7)
                    ),
                    label("settings.data.history.detail.merge"),
                    true,
                    move |this, window, cx| this.history_set(options.clone(), window, cx),
                    window,
                    cx,
                );
            },
            cx,
        );
        // Keeping every record needs no words beyond the option's own name.
        let title = label("settings.data.history.detail.title");
        let merged_desc = label("settings.data.history.detail.mergedDesc");
        let element = self.setting(
            "historyDetail",
            self.glyph("ChartLineIcon"),
            title.clone(),
            (current != HistoryDetail::Full).then(|| merged_desc.clone().into_any_element()),
            None,
            vec![select],
        );
        SectionCard::new(element, [title, merged_desc])
    }

    /// Asks for a folder to keep the records in, in a dialog that stays above
    /// the main window; once one is chosen, the card asks whether the records
    /// go along.
    fn pick_history_place(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.options.fixture.is_some() {
            return;
        }
        let dialog = rfd::FileDialog::new().set_title(label("settings.data.history.place.pick"));
        let Some(picker) = self.start_picker(window, cx, "history-place", dialog, Pick::Folder)
        else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let Some(path) = picker.choose().await else {
                return;
            };
            drop(picker);
            let _ = this.update(cx, |this, cx| {
                this.perf.history_move_to = Some(path.to_string_lossy().into_owned());
                this.perf.history_move_records = true;
                cx.notify();
            });
        })
        .detach();
    }

    /// Where the records are kept: the folder (the default one or another),
    /// opened in File Explorer or changed; a folder chosen asks, under the
    /// card, whether the records go along.
    fn history_place_card(
        &self,
        usage: Option<&HistoryUsageView>,
        cx: &mut Context<Self>,
    ) -> SectionCard {
        let p = self.nav.palette;
        let dir = usage.map(|u| u.dir.clone()).unwrap_or_default();
        let custom = usage.is_some_and(|u| u.custom);
        let not_saved = usage.and_then(|u| u.not_saved).map(not_saved_key);
        let busy = self.overlay.busy.contains("historyMove");
        let desc = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(8.))
            .child(div().min_w_0().text_color(p.ink).child(dir.clone()))
            .when(!custom && usage.is_some(), |d| {
                d.child(
                    div()
                        .text_color(p.faint)
                        .child(label("settings.data.history.place.default")),
                )
            })
            .when_some(not_saved, |d, key| {
                d.child(div().w_full().text_color(p.danger).child(label(key)))
            })
            .into_any_element();
        let open = self
            .btn(
                "history-open-dir",
                label("settings.data.history.place.open"),
                Some("FolderOpenIcon"),
                Tone::Plain,
            )
            .inert(busy)
            .on_click(cx.listener(|this, _, window, cx| {
                this.request(
                    crate::app_command::AppCommand::HistoryOpenDir,
                    None,
                    crate::app_command::RequestMeta::default(),
                    window,
                    cx,
                );
            }))
            .into_any_element();
        let change = self
            .btn(
                "history-change-dir",
                label("settings.data.history.place.change"),
                None,
                Tone::Plain,
            )
            .inert(busy)
            .on_click(cx.listener(|this, _, window, cx| this.pick_history_place(window, cx)))
            .into_any_element();
        let mut controls = vec![open, change];
        if custom {
            controls.push(
                self.btn(
                    "history-default-dir",
                    label("settings.data.history.place.reset"),
                    None,
                    Tone::Plain,
                )
                .inert(busy)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.perf.history_move_to = Some(String::new());
                    this.perf.history_move_records = true;
                    cx.notify();
                }))
                .into_any_element(),
            );
        }
        let body = self.perf.history_move_to.as_deref().map(|to| {
            let to = if to.is_empty() {
                usage.map(|u| u.default_dir.clone()).unwrap_or_default()
            } else {
                to.to_owned()
            };
            self.history_move_panel(to, usage, busy, cx)
        });
        let title = label("settings.data.history.place.title");
        let element = self.setting_card(
            "historyPlace",
            self.glyph("FolderIcon"),
            title.clone(),
            Some(desc),
            None,
            controls,
            body,
        );
        SectionCard::new(element, [title, dir])
    }

    /// The folder chosen, whether the records go along, and the step itself.
    fn history_move_panel(
        &self,
        to: String,
        usage: Option<&HistoryUsageView>,
        busy: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.nav.palette;
        let along = self.perf.history_move_records;
        let size = theme::bytes(usage.map_or(0., |u| u.usage.bytes as f64), false);
        let cancel = self
            .btn(
                "history-move-cancel",
                label("common.cancel"),
                None,
                Tone::Plain,
            )
            .inert(busy)
            .on_click(cx.listener(|this, _, _, cx| {
                this.perf.history_move_to = None;
                cx.notify();
            }))
            .into_any_element();
        let confirm = self
            .btn(
                "history-move-confirm",
                label(if along {
                    "settings.data.history.place.moveAndChange"
                } else {
                    "settings.data.history.place.changeOnly"
                }),
                None,
                Tone::Accent,
            )
            .inert(busy)
            .on_click(cx.listener(move |this, _, window, cx| {
                let Some(to) = this.perf.history_move_to.clone() else {
                    return;
                };
                let command = if to.is_empty() {
                    crate::app_command::AppCommand::HistoryResetDir {
                        move_records: along,
                    }
                } else {
                    crate::app_command::AppCommand::HistoryMove {
                        dir: to,
                        move_records: along,
                    }
                };
                this.overlay.busy.insert("historyMove".into());
                this.request(
                    command,
                    Some(Answer::Settings),
                    crate::app_command::RequestMeta::default(),
                    window,
                    cx,
                );
                cx.notify();
            }))
            .into_any_element();
        div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .p(px(12.))
            .border_1()
            .border_color(p.stroke)
            .rounded(px(6.))
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_color(p.muted)
                            .child(label("settings.data.history.place.new")),
                    )
                    .child(div().min_w_0().child(to)),
            )
            .child(
                div()
                    .id("history-move-records")
                    .flex()
                    .items_start()
                    .gap(px(8.))
                    .cursor_pointer()
                    .child(div().pt(px(1.)).child(self.check_box(along, false)))
                    .child(tr!("settings.data.history.place.records", size = size))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.perf.history_move_records = !along;
                        cx.notify();
                    })),
            )
            .child(
                div()
                    .text_size(theme::font(12.))
                    .text_color(p.muted)
                    .child(label("settings.data.history.place.pause")),
            )
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap(px(8.))
                    .child(cancel)
                    .child(confirm),
            )
            .into_any_element()
    }

    /// What is kept now: its size and first day, split into the system's
    /// readings, the processes and the observations; and a way to clear it.
    fn history_saved_card(
        &self,
        usage: Option<&HistoryUsageView>,
        cx: &mut Context<Self>,
    ) -> SectionCard {
        let p = self.nav.palette;
        let bytes = usage.map_or(0., |u| u.usage.bytes as f64);
        let summary = match usage {
            None => label("settings.data.history.counting"),
            Some(_) if bytes <= 0. => label("settings.data.history.empty"),
            Some(usage) => {
                let size = theme::bytes(bytes, false);
                match usage.usage.first.filter(|t| *t > 0) {
                    Some(first) => tr!(
                        "settings.data.history.sizeSince",
                        size = size,
                        date = short_time(first)
                    ),
                    None => tr!("settings.data.history.size", size = size),
                }
            }
        };
        let breakdown = usage.map(|u| &u.usage.breakdown);
        let parts = [
            ("system", p.accent, breakdown.map_or(0, |b| b.system)),
            ("processes", p.memory, breakdown.map_or(0, |b| b.processes)),
            ("watch", p.io, breakdown.map_or(0, |b| b.watch)),
        ]
        .map(|(key, color, size)| (key, color, size as f64));
        let total = parts.iter().map(|(_, _, size)| size).sum::<f64>();
        let desc = div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(summary.clone())
            .when(total > 0., |d| {
                d.child(
                    div()
                        .flex()
                        .h(px(6.))
                        .w_full()
                        .max_w(px(360.))
                        .rounded(px(3.))
                        .overflow_hidden()
                        .bg(p.stroke)
                        .children(parts.iter().filter(|(_, _, s)| *s > 0.).map(
                            |(_, color, size)| {
                                div().h_full().w(relative((size / total) as f32)).bg(*color)
                            },
                        )),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(px(12.))
                        .children(parts.iter().map(|(key, color, size)| {
                            div()
                                .flex()
                                .items_center()
                                .gap(px(5.))
                                .child(div().size(px(8.)).rounded(px(2.)).bg(*color))
                                .child(tr!(
                                    "settings.data.history.part",
                                    name = label(&format!("settings.data.history.parts.{key}")),
                                    size = theme::bytes(*size, false)
                                ))
                        })),
                )
            })
            .into_any_element();
        let clearing = self.overlay.busy.contains("clearHistory");
        let clear = self
            .btn(
                "clear-history",
                label("settings.data.history.clear"),
                Some("TrashIcon"),
                Tone::Plain,
            )
            .inert(clearing || bytes <= 0.)
            .on_click(cx.listener(|this, _, window, cx| this.clear_history(window, cx)))
            .into_any_element();
        let title = label("settings.data.history.saved");
        let element = self.setting(
            "savedHistory",
            self.glyph("StorageIcon"),
            title.clone(),
            Some(desc),
            None,
            vec![clear],
        );
        SectionCard::new(
            element,
            [title, summary, label("settings.data.history.clear")],
        )
    }
}
