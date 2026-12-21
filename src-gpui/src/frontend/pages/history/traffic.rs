//! Monthly browser for the daily totals. The chart and its selection stay
//! intact while browsing the calendar.
use super::*;
use crate::app_command::{AppCommand, RequestMeta};
use crate::frontend::widgets::Tone;
use argus_core::history::TrafficDay;

#[derive(Default)]
pub(super) struct View {
    /// None follows the current month across midnight.
    month: Option<(i32, u8)>,
    selected: Option<i64>,
    pub(super) apps: Option<Apps>,
    scroll: ScrollHandle,
    pub(super) estimates: Vec<TrafficDay>,
    pub(super) asked: Option<(i64, Instant)>,
    pub(super) backfilled: bool,
    pub(super) generation: Option<u64>,
    popup: Option<Popup>,
    adapter: Option<(std::sync::Arc<str>, std::sync::Arc<str>)>,
}

impl View {
    fn selected_row<'a>(
        &self,
        rows: impl Iterator<Item = &'a TrafficDay>,
    ) -> Option<&'a TrafficDay> {
        rows.filter(|row| !row.unavailable)
            .max_by_key(|row| (Some(row.day) == self.selected, row.day))
    }

    // A prepaint callback runs on the next frame, possibly after a month reply.
    fn still_showing(&self, day: time::Date, today: time::Date, rows: &[TrafficDay]) -> bool {
        let month = self.month.unwrap_or((today.year(), today.month().into()));
        if month != (day.year(), day.month().into()) {
            return false;
        }
        let Some((first, count)) = picker::month_days(month.0, month.1) else {
            return false;
        };
        let from = calendar_day(first);
        let range = from..from + i64::from(count);
        self.selected_row(rows.iter().filter(|r| range.contains(&r.day)))
            .is_some_and(|row| row.day == calendar_day(day))
    }

    pub(super) fn invalidate(&mut self) {
        *self = Self {
            month: self.month,
            ..Default::default()
        };
    }

    pub(super) fn accept_month(&mut self, parts: &[TrafficDay]) -> Vec<TrafficDay> {
        if !self.backfilled {
            self.estimates.clear();
        }
        let changed_baseline = self.backfilled
            && parts.iter().any(|row| {
                !row.unavailable
                    && row.since_ms.is_some()
                    && self
                        .estimates
                        .iter()
                        .any(|prior| prior.day == row.day && prior.since_ms != row.since_ms)
            });
        if changed_baseline {
            // A ledger-only refresh can introduce the first direct sample.
            // Requery the prefix immediately, without adding overlapping bytes.
            self.asked = None;
        }
        self.backfilled = !changed_baseline && !parts.iter().any(|r| r.unavailable);
        let mut rows = Vec::new();
        for part in parts {
            if part.estimated {
                self.estimates.push(part.clone());
            } else {
                rows.push(part.clone());
            }
        }
        TrafficDay::include_history(&mut rows, &self.estimates);
        // Rows are newest first. Keep the selected identity across months,
        // but use the same label as the picker after a rename.
        if let Some((id, name)) = &mut self.adapter
            && let Some(adapter) = rows
                .iter()
                .flat_map(|row| &row.breakdown)
                .find(|a| a.id == *id)
        {
            name.clone_from(&adapter.name);
        }
        if self
            .selected
            .is_some_and(|day| !rows.iter().any(|r| r.day == day && !r.unavailable))
        {
            self.selected = None;
            self.apps = None;
        } else if self.scroll.offset().y >= px(0.)
            && self
                .apps
                .as_ref()
                .is_some_and(|apps| apps.live && !matches!(apps.rows, Heard::NotYet))
        {
            // Leave a visible ranking in place. Returning from the calendar
            // after a refresh should fetch today's ranking on demand.
            self.apps = None;
        }
        rows
    }

    fn reset_month(&mut self, from: i64, to: i64) {
        if self.asked.is_some_and(|(previous, _)| previous != from)
            || self.selected.is_some_and(|day| !(from..=to).contains(&day))
        {
            self.selected = None;
            self.apps = None;
            self.scroll.set_offset(point(px(0.), px(0.)));
        }
        self.backfilled = false;
        self.estimates.clear();
    }
}

#[derive(Clone, Copy)]
enum Popup {
    Year(i32),
    Years(i32),
    Adapters,
}

pub(super) struct Apps {
    pub(super) generation: u64,
    live: bool,
    pub(super) rows: Heard<Vec<(String, u64)>>,
}

fn calendar_day(date: time::Date) -> i64 {
    date.midnight().assume_utc().unix_timestamp() / 86_400
}

fn total(row: &TrafficDay) -> u64 {
    row.received.saturating_add(row.sent)
}

impl Desktop {
    fn load_traffic_apps(&mut self, day: time::Date, window: &mut Window, cx: &mut Context<Self>) {
        let today = self.traffic_today();
        let Some(view) = &mut self.perf.history.traffic else {
            return;
        };
        if view.apps.is_some()
            || view.adapter.is_some()
            || view.scroll.offset().y >= px(0.)
            || !self
                .held
                .history_traffic
                .get()
                .is_some_and(|rows| view.still_showing(day, today, rows))
        {
            return;
        }
        let Some(next) = day.next_day() else {
            return;
        };
        let from = picker::midnight(day);
        let to = picker::midnight(next);
        let generation = self.next_request;
        let fixture = self.options.fixture.is_some();
        let rows = if fixture {
            Heard::Told(
                self.held
                    .history_given
                    .table
                    .as_ref()
                    .filter(|given| given.from >= from && given.to <= to)
                    .map(|given| given.table.app_totals())
                    .unwrap_or_default(),
            )
        } else {
            Heard::NotYet
        };
        view.selected = Some(calendar_day(day));
        view.apps = Some(Apps {
            generation,
            live: day == today,
            rows,
        });
        if !fixture {
            self.request(
                AppCommand::HistoryTrafficApps { from, to },
                None,
                RequestMeta {
                    generation: Some(generation),
                    ..Default::default()
                },
                window,
                cx,
            );
        }
        self.history_redraw(window, cx);
    }

    fn traffic_apps(&self, view: &View, day: time::Date, cx: &Context<Self>) -> AnyElement {
        let p = self.nav.palette;
        let mut list = div()
            .flex_none()
            .min_h(px(140.))
            .font_features(theme::tabular());
        let mut count = None;
        let message = match view.apps.as_ref().map(|apps| &apps.rows) {
            None => {
                let scroll = view.scroll.clone();
                let owner = cx.entity().downgrade();
                // Both thumb drags and wheel scrolling pass through prepaint.
                list = list.child(
                    canvas(
                        move |bounds, window, _| {
                            if scroll.offset().y < px(0.) && bounds.top() < scroll.bounds().bottom()
                            {
                                let owner = owner.clone();
                                window.on_next_frame(move |window, cx| {
                                    let _ = owner.update(cx, |this, cx| {
                                        this.load_traffic_apps(day, window, cx)
                                    });
                                });
                            }
                        },
                        |_, _, _, _| {},
                    )
                    .h(px(1.))
                    .w_full(),
                );
                None
            }
            Some(Heard::NotYet) => Some("history.table.loading"),
            Some(Heard::Nothing) => Some("history.traffic.error"),
            Some(Heard::Told(rows)) if rows.is_empty() => {
                count = Some(0);
                Some("history.traffic.noApps")
            }
            Some(Heard::Told(rows)) => {
                count = Some(rows.len());
                for (i, (name, bytes)) in rows.iter().enumerate() {
                    list = list.child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(12.))
                            .pl(px(16.))
                            .pr(px(22.))
                            .py(px(10.))
                            .border_b_1()
                            .border_color(p.stroke)
                            .hover(move |s| s.bg(p.hover))
                            .child(
                                div()
                                    .w(px(26.))
                                    .text_color(p.muted)
                                    .child((i + 1).to_string()),
                            )
                            .child(div().flex_1().min_w_0().truncate().child(name.clone()))
                            .child(
                                div()
                                    .text_color(p.network)
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(theme::bytes(*bytes as f64, false)),
                            ),
                    );
                }
                None
            }
        };
        if let Some(key) = message {
            list = list.child(
                div()
                    .py(px(38.))
                    .text_center()
                    .text_color(p.muted)
                    .child(label(key)),
            );
        }
        div()
            .flex_none()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .bg(p.layer_strong)
                    .px(px(16.))
                    .py(px(9.))
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(label("history.traffic.appUsage")),
                    )
                    .when_some(count, |d, n| {
                        d.child(div().text_color(p.muted).child(n.to_string()))
                    })
                    .child(div().flex_1())
                    .child(
                        div()
                            .pr(px(6.))
                            .text_color(p.muted)
                            .child(month_day_of(day.midnight().assume_utc())),
                    ),
            )
            .child(list)
            .into_any_element()
    }

    fn traffic_today(&self) -> time::Date {
        local(self.history_now())
            .unwrap_or(time::OffsetDateTime::UNIX_EPOCH)
            .date()
    }

    pub(super) fn toggle_traffic(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let opening = self.perf.history.traffic.take().is_none();
        if opening {
            self.perf.history.hover = None;
            self.perf.history.gliding = None;
            self.perf.history.traffic = Some(View::default());
        }
        self.load_history(window, cx);
        // Use the page slide so the returning chart and its cached layers
        // move together, without changing the selected navigation tab.
        if self.history_motion(cx) {
            self.nav.page_direction = if opening { 1. } else { -1. };
            self.nav.page_enter_pending = true;
        }
        self.refresh_region(regions::RegionKind::Page, cx);
        cx.notify();
    }

    pub(super) fn load_traffic(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.options.fixture.is_some() || self.awaits(&Answer::HistoryTraffic) {
            return;
        }
        let today = self.traffic_today();
        let Some(view) = &mut self.perf.history.traffic else {
            return;
        };
        let (year, month) = view.month.unwrap_or((today.year(), today.month().into()));
        let Some((first, count)) = picker::month_days(year, month) else {
            return;
        };
        let from = calendar_day(first);
        let to = from + i64::from(count) - 1;
        if let Some((asked, when)) = view.asked
            && asked == from
        {
            if (view.month.is_some() && view.backfilled) || when.elapsed() < Duration::from_secs(30)
            {
                return;
            }
        } else {
            view.reset_month(from, to);
            self.held.forget(&Answer::HistoryTraffic);
        }
        let backfill = !view.backfilled;
        let generation = self.next_request;
        view.generation = Some(generation);
        view.asked = Some((from, Instant::now()));
        self.request(
            AppCommand::HistoryTraffic { from, to, backfill },
            Some(Answer::HistoryTraffic),
            RequestMeta {
                generation: Some(generation),
                ..Default::default()
            },
            window,
            cx,
        );
    }

    pub(super) fn dismiss_traffic_popup(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self
            .perf
            .history
            .traffic
            .as_mut()
            .and_then(|v| v.popup.take())
            .is_none()
        {
            return false;
        }
        self.history_redraw(window, cx);
        true
    }

    fn traffic_month(&mut self, next: (i32, u8), window: &mut Window, cx: &mut Context<Self>) {
        let today = self.traffic_today();
        let current = (today.year(), u8::from(today.month()));
        if let Some(view) = &mut self.perf.history.traffic {
            view.month = (next != current).then_some(next);
            view.selected = None;
            view.apps = None;
            view.scroll.set_offset(point(px(0.), px(0.)));
            view.popup = None;
        }
        self.load_traffic(window, cx);
        self.history_redraw(window, cx);
    }

    fn traffic_popup(
        &self,
        popup: Popup,
        view: &View,
        rows: &[&TrafficDay],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.nav.palette;
        let today = self.traffic_today();
        let current = (today.year(), u8::from(today.month()));
        let active = view.month.unwrap_or(current);
        let mut panel = div()
            .absolute()
            .top(px(36.))
            .w(px(302.))
            .p(px(10.))
            .flex()
            .flex_col()
            .gap(px(5.))
            .rounded(px(8.))
            .border_1()
            .border_color(p.stroke)
            .bg(widgets::solid(p.flyout))
            .occlude();
        match popup {
            Popup::Year(year) | Popup::Years(year) => {
                let years = matches!(popup, Popup::Years(_));
                let change = |by: i32| {
                    let id = if by < 0 {
                        "traffic-year-prev"
                    } else {
                        "traffic-year-next"
                    };
                    let next = year + by * if years { 12 } else { 1 };
                    let enabled = next <= current.0 && next + if years { 11 } else { 0 } >= 1970;
                    div()
                        .id(id)
                        .relative()
                        .size(px(30.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(5.))
                        .child(
                            icon(
                                if by < 0 {
                                    "ChevronLeft"
                                } else {
                                    "ChevronRight"
                                },
                                if enabled { p.ink } else { p.faint },
                            )
                            .size(px(15.)),
                        )
                        .child(layout::anchor_probe(id, self.nav.anchors.clone()))
                        .when(enabled, |d| {
                            d.cursor_pointer()
                                .hover(move |s| s.bg(p.hover))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    if let Some(view) = &mut this.perf.history.traffic {
                                        view.popup = Some(if years {
                                            Popup::Years(next)
                                        } else {
                                            Popup::Year(next)
                                        });
                                    }
                                    this.history_redraw(window, cx);
                                }))
                        })
                };
                let mut title = div()
                    .id("traffic-years")
                    .relative()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .h(px(30.))
                    .px(px(8.))
                    .rounded(px(5.))
                    .font_weight(FontWeight::SEMIBOLD);
                if years {
                    title = title.child(format!(
                        "{} – {}",
                        year.max(1970),
                        (year + 11).min(current.0)
                    ));
                } else {
                    title = title
                        .child(tr!("history.traffic.year", year = year))
                        .child(icon("ChevronDown", p.muted).size(px(13.)))
                        .child(layout::anchor_probe(
                            "traffic-years",
                            self.nav.anchors.clone(),
                        ))
                        .cursor_pointer()
                        .hover(move |s| s.bg(p.hover))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            if let Some(view) = &mut this.perf.history.traffic {
                                let end = current.0 - (current.0 - year) / 12 * 12;
                                view.popup = Some(Popup::Years(end - 11));
                            }
                            this.history_redraw(window, cx);
                        }));
                }
                panel = panel.right(px(70.)).child(
                    div()
                        .flex()
                        .items_center()
                        .pb(px(6.))
                        .border_b_1()
                        .border_color(p.stroke)
                        .child(title)
                        .child(div().flex_1())
                        .child(change(-1))
                        .child(change(1)),
                );
                let names = label("format.monthNames");
                for line in 0..3 {
                    let mut strip = div().flex().gap(px(4.));
                    for column in 1..=4 {
                        let month = line * 4 + column;
                        let target = year + i32::from(month) - 1;
                        let next = (year, month);
                        let name = names
                            .split_whitespace()
                            .nth(usize::from(month - 1))
                            .map_or_else(|| month.to_string(), str::to_owned);
                        let (text, selected, now, enabled, key) = if years {
                            (
                                target.to_string(),
                                target == active.0,
                                target == current.0,
                                (1970..=current.0).contains(&target),
                                format!("traffic-year-{target}"),
                            )
                        } else {
                            (
                                tr!("history.traffic.month", month = name),
                                next == active,
                                next == current,
                                next <= current,
                                format!("traffic-month-{month}"),
                            )
                        };
                        strip = strip.child(
                            div()
                                .id(("traffic-month", usize::from(month)))
                                .relative()
                                .flex_1()
                                .h(px(38.))
                                .rounded(px(5.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(text)
                                .child(layout::anchor_probe(key, self.nav.anchors.clone()))
                                .when(selected, |d| {
                                    d.bg(p.accent.opacity(0.15))
                                        .text_color(p.accent)
                                        .font_weight(FontWeight::SEMIBOLD)
                                })
                                .when(now && !selected, |d| {
                                    d.border_1().border_color(p.accent.opacity(0.6))
                                })
                                .when(!enabled, |d| d.text_color(p.faint))
                                .when(enabled, |d| {
                                    d.cursor_pointer()
                                        .hover(move |s| s.bg(p.hover_strong))
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            if years {
                                                if let Some(view) = &mut this.perf.history.traffic {
                                                    view.popup = Some(Popup::Year(target));
                                                }
                                                this.history_redraw(window, cx);
                                            } else {
                                                this.traffic_month(next, window, cx)
                                            }
                                        }))
                                }),
                        );
                    }
                    panel = panel.child(strip);
                }
                panel = panel.child(
                    div()
                        .flex()
                        .justify_between()
                        .border_t_1()
                        .border_color(p.stroke)
                        .pt(px(8.))
                        .child(
                            self.btn(
                                "traffic-last-year",
                                label("history.traffic.lastYear"),
                                None,
                                Tone::Plain,
                            )
                            .child(layout::anchor_probe(
                                "traffic-last-year",
                                self.nav.anchors.clone(),
                            ))
                            .on_click(cx.listener(
                                move |this, _, window, cx| {
                                    this.traffic_month((current.0 - 1, current.1), window, cx)
                                },
                            )),
                        )
                        .child(
                            self.btn(
                                "traffic-today",
                                label("history.traffic.thisMonth"),
                                None,
                                Tone::Plain,
                            )
                            .child(layout::anchor_probe(
                                "traffic-today",
                                self.nav.anchors.clone(),
                            ))
                            .on_click(cx.listener(
                                move |this, _, window, cx| this.traffic_month(current, window, cx),
                            )),
                        ),
                );
            }
            Popup::Adapters => {
                let mut options = vec![None];
                for row in rows {
                    for a in &row.breakdown {
                        if !options.iter().flatten().any(|(id, _)| *id == a.id) {
                            options.push(Some((a.id.clone(), a.name.clone())));
                        }
                    }
                }
                let mut choices = div()
                    .id("traffic-choices")
                    .max_h(px(246.))
                    .overflow_y_scroll();
                for (i, option) in options.into_iter().enumerate() {
                    let title = option.as_ref().map_or_else(
                        || {
                            label(if rows.iter().any(|r| r.estimated) {
                                "history.traffic.allCards"
                            } else {
                                "history.traffic.all"
                            })
                        },
                        |(_, name)| name.to_string(),
                    );
                    let active =
                        option.as_ref().map(|x| &x.0) == view.adapter.as_ref().map(|x| &x.0);
                    choices = choices.child(
                        div()
                            .id(("traffic-option", i))
                            .relative()
                            .px(px(10.))
                            .py(px(7.))
                            .rounded(px(5.))
                            .cursor_pointer()
                            .hover(move |s| s.bg(p.hover_strong))
                            .when(active, |d| {
                                d.text_color(p.accent).bg(p.accent.opacity(0.12))
                            })
                            .child(title)
                            .child(layout::anchor_probe(
                                format!("traffic-option-{i}"),
                                self.nav.anchors.clone(),
                            ))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                if let Some(view) = &mut this.perf.history.traffic {
                                    view.adapter = option.clone();
                                    view.apps = None;
                                    view.scroll.set_offset(point(px(0.), px(0.)));
                                }
                                this.dismiss_traffic_popup(window, cx);
                            })),
                    );
                }
                let legacy = rows.iter().filter(|r| !r.estimated).any(|r| {
                    r.breakdown.is_empty()
                        || r.breakdown.iter().fold((0u64, 0u64), |(rx, tx), a| {
                            (rx.saturating_add(a.received), tx.saturating_add(a.sent))
                        }) != (r.received, r.sent)
                });
                panel = panel.right(px(290.)).child(choices).when(legacy, |d| {
                    d.child(
                        div()
                            .border_t_1()
                            .border_color(p.stroke)
                            .pt(px(6.))
                            .text_color(p.muted)
                            .child(label("history.traffic.legacy")),
                    )
                });
            }
        }
        div()
            .absolute()
            .inset_0()
            .child(
                div()
                    .id("traffic-dismiss")
                    .absolute()
                    .inset_0()
                    .occlude()
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.dismiss_traffic_popup(window, cx);
                    })),
            )
            .child(panel)
            .into_any_element()
    }

    pub(super) fn traffic_view(&self, view: &View, cx: &mut Context<Self>) -> AnyElement {
        let p = self.nav.palette;
        let today = self.traffic_today();
        let current = (today.year(), u8::from(today.month()));
        let (year, month) = view.month.unwrap_or(current);
        let Some((first, count)) = picker::month_days(year, month) else {
            return div().into_any_element();
        };
        let from = calendar_day(first);
        let range = from..from + i64::from(count);
        let rows = self
            .held
            .history_traffic
            .get()
            .into_iter()
            .flatten()
            .filter(|r| range.contains(&r.day))
            .collect::<Vec<_>>();
        let all_rows = rows;
        let filtered;
        let rows = if let Some((id, _)) = &view.adapter {
            filtered = all_rows
                .iter()
                .filter_map(|row| {
                    if row.unavailable {
                        return Some((*row).clone());
                    }
                    let a = row.breakdown.iter().find(|a| &a.id == id)?;
                    Some(TrafficDay {
                        day: row.day,
                        received: a.received,
                        sent: a.sent,
                        adapters: vec![a.name.clone()],
                        estimated: row.estimated,
                        ..Default::default()
                    })
                })
                .collect::<Vec<_>>();
            filtered.iter().collect::<Vec<_>>()
        } else {
            all_rows.clone()
        };
        let selected = view.selected_row(rows.iter().copied());
        let names = label("format.monthNames");
        let name = names
            .split_whitespace()
            .nth(usize::from(month) - 1)
            .map_or_else(|| month.to_string(), str::to_owned);
        let arrow = |id: &'static str, glyph: &'static str, by: i32, cx: &Context<Self>| {
            let next = picker::shift_month((year, month), by);
            let enabled = next <= current && next.0 >= 1970;
            div()
                .id(id)
                .relative()
                .size(px(30.))
                .rounded(px(5.))
                .flex()
                .items_center()
                .justify_center()
                .child(icon(glyph, if enabled { p.ink } else { p.faint }).size(px(15.)))
                .child(layout::anchor_probe(id, self.nav.anchors.clone()))
                .when(enabled, |d| {
                    d.cursor_pointer()
                        .hover(move |s| s.bg(p.hover_strong))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.traffic_month(next, window, cx);
                        }))
                })
        };
        let trigger = |id: &'static str, title: String, popup: Popup| {
            div()
                .id(id)
                .relative()
                .flex()
                .items_center()
                .justify_center()
                .gap(px(6.))
                .h(px(30.))
                .px(px(8.))
                .rounded(px(5.))
                .cursor_pointer()
                .hover(move |s| s.bg(p.hover_strong))
                .child(
                    div()
                        .max_w(px(165.))
                        .truncate()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(title),
                )
                .child(icon("ChevronDown", p.muted).size(px(13.)))
                .child(layout::anchor_probe(id, self.nav.anchors.clone()))
                .on_click(cx.listener(move |this, _, window, cx| {
                    if let Some(view) = &mut this.perf.history.traffic {
                        view.popup = Some(popup);
                    }
                    this.history_redraw(window, cx);
                }))
        };
        let heading = div()
            .flex()
            .items_center()
            .flex_none()
            .gap(px(8.))
            .child(
                div()
                    .flex_1()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(theme::font(16.))
                    .child(label("history.traffic.title")),
            )
            .child(trigger(
                "traffic-adapters",
                view.adapter.as_ref().map_or_else(
                    || {
                        label(if all_rows.iter().any(|r| r.estimated) {
                            "history.traffic.allCards"
                        } else {
                            "history.traffic.all"
                        })
                    },
                    |(_, name)| name.to_string(),
                ),
                Popup::Adapters,
            ))
            .child(arrow("traffic-previous", "ChevronLeft", -1, cx))
            .child(trigger(
                "traffic-jump",
                tr!("history.picker.month", year = year, month = name),
                Popup::Year(year),
            ))
            .child(arrow("traffic-next", "ChevronRight", 1, cx))
            .child(
                self.btn("traffic-close", label("common.close"), None, Tone::Plain)
                    .child(layout::anchor_probe(
                        "traffic-close",
                        self.nav.anchors.clone(),
                    ))
                    .on_click(cx.listener(|this, _, window, cx| this.toggle_traffic(window, cx))),
            );
        let cells = |date: String, values: [String; 3], header: bool| {
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .font_features(theme::tabular())
                .child(div().flex_1().min_w_0().child(date))
                .children(values.into_iter().enumerate().map(|(i, v)| {
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_right()
                        .when(i == 2 && !header, |d| d.font_weight(FontWeight::SEMIBOLD))
                        .child(v)
                }))
        };
        let header = div()
            .flex_none()
            .bg(p.layer_strong)
            .px(px(16.))
            .py(px(9.))
            .text_color(p.muted)
            .child(cells(
                label("history.traffic.date"),
                [
                    "history.traffic.upload",
                    "history.traffic.download",
                    "history.traffic.total",
                ]
                .map(label),
                true,
            ));
        let show_apps = view.adapter.is_none() && selected.is_some();
        let weeks = (first.weekday().number_days_from_monday() + count).div_ceil(7);
        let mut card = div()
            .flex_none()
            .h(relative(if show_apps { 0.91 } else { 1.0 }))
            .min_h(px(136. + f32::from(weeks) * 52.))
            .flex()
            .flex_col()
            .child(self.traffic_grid(first, count, &rows, selected.map(|r| r.day), cx));
        if let Some(row) = selected {
            let day = first + time::Duration::days(row.day - from);
            let mut date = month_day_of(day.midnight().assume_utc());
            if day == today {
                date = format!("{} · {}", date, label("history.picker.today"));
            }
            let adapters = row
                .adapters
                .iter()
                .map(AsRef::as_ref)
                .collect::<Vec<&str>>()
                .join(" · ");
            let amounts = [row.sent, row.received, total(row)].map(|n| {
                let value = theme::bytes(n as f64, false);
                if row.estimated {
                    format!("≈ {value}")
                } else {
                    value
                }
            });
            let adapters = if row.estimated {
                let source = label("history.traffic.historical");
                if adapters.is_empty() {
                    source
                } else {
                    format!("{source} · {adapters}")
                }
            } else {
                adapters
            };
            let entry = div()
                .px(px(16.))
                .py(px(10.))
                .child(cells(date, amounts, false))
                .child(
                    div()
                        .mt(px(3.))
                        .text_color(p.muted)
                        .text_size(theme::font(12.))
                        .child(adapters),
                );
            card = card
                .child(header.border_t_1().border_color(p.stroke))
                .child(entry.flex_none());
        } else {
            let key = match &self.held.history_traffic {
                _ if rows.iter().any(|r| r.unavailable) => "history.traffic.error",
                Heard::Nothing => "history.traffic.error",
                Heard::NotYet if self.options.fixture.is_none() => "history.table.loading",
                _ => "history.picker.error.empty",
            };
            card = card.child(
                div()
                    .flex_none()
                    .py(px(40.))
                    .text_center()
                    .text_color(p.muted)
                    .child(label(key)),
            );
        }
        div()
            .relative()
            .size_full()
            .min_h_0()
            .px(px(14.))
            .pb(px(14.))
            .flex()
            .flex_col()
            .text_size(theme::font(13.))
            .text_color(p.ink)
            .line_height(relative(1.4))
            .gap(px(10.))
            .child(heading)
            .child(
                div()
                    .id("traffic-page")
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .bg(p.layer)
                    .rounded(px(8.))
                    .border_1()
                    .border_color(p.stroke)
                    .track_scroll(&view.scroll)
                    .overflow_y_scroll()
                    .child(card)
                    .when_some(selected.filter(|_| show_apps), |d, row| {
                        d.child(self.traffic_apps(
                            view,
                            first + time::Duration::days(row.day - from),
                            cx,
                        ))
                    })
                    .child(scrollbar::scrollbar("traffic-scroll", &view.scroll, p.dark)),
            )
            .when_some(view.popup, |d, popup| {
                d.child(self.traffic_popup(popup, view, &all_rows, cx))
            })
            .into_any_element()
    }

    fn traffic_grid(
        &self,
        first: time::Date,
        count: u8,
        rows: &[&TrafficDay],
        selected: Option<i64>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.nav.palette;
        let today = calendar_day(self.traffic_today());
        let start = calendar_day(first);
        let offset = first.weekday().number_days_from_monday();
        let weeks = (offset + count).div_ceil(7);
        let weekdays = label("history.picker.weekdays");
        let header = div()
            .flex()
            .flex_none()
            .bg(p.layer_strong)
            .py(px(8.))
            .text_color(p.muted)
            .children(
                weekdays
                    .split_whitespace()
                    .map(|s| div().flex_1().text_center().child(s.to_owned())),
            );
        let mut grid = div()
            .id("traffic-grid")
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .font_features(theme::tabular());
        for week in 0..weeks {
            let mut line = div().flex().flex_1().min_h(px(52.));
            for column in 0..7 {
                let index = week * 7 + column;
                let day = start + i64::from(index) - i64::from(offset);
                let cell = div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .border_color(p.stroke)
                    .when(column > 0, |d| d.border_l_1())
                    .when(week > 0, |d| d.border_t_1());
                if index < offset || index >= offset + count {
                    line = line.child(cell);
                    continue;
                }
                let number = index - offset + 1;
                let row = rows.iter().find(|r| r.day == day);
                let active = Some(day) == selected;
                let mut tile = div()
                    .id(("traffic-day", usize::from(number)))
                    .relative()
                    .size_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(px(2.))
                    .when(active, |d| {
                        d.bg(p.network.opacity(0.12))
                            .border_1()
                            .border_color(p.network.opacity(0.65))
                            .rounded(px(5.))
                    })
                    .child(
                        div()
                            .text_color(if day == today {
                                p.accent
                            } else if row.is_some() {
                                p.ink
                            } else {
                                p.faint
                            })
                            .when(day == today, |d| d.font_weight(FontWeight::BOLD))
                            .child(number.to_string()),
                    );
                if row.is_some_and(|r| r.unavailable) {
                    tile = tile.child(div().text_color(p.muted).child("!"));
                } else if let Some(row) = row {
                    tile = tile
                        .cursor_pointer()
                        .when(!active, |d| d.hover(move |s| s.bg(p.hover)))
                        .child(
                            div()
                                .text_color(p.network)
                                .font_weight(FontWeight::SEMIBOLD)
                                .child({
                                    let value = theme::bytes(total(row) as f64, false);
                                    if row.estimated {
                                        format!("≈{value}")
                                    } else {
                                        value
                                    }
                                }),
                        )
                        .child(layout::anchor_probe(
                            format!("traffic-day-{number}"),
                            self.nav.anchors.clone(),
                        ))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            if let Some(view) = &mut this.perf.history.traffic {
                                view.selected = Some(day);
                                view.apps = None;
                                view.scroll.set_offset(point(px(0.), px(0.)));
                            }
                            this.history_redraw(window, cx);
                            cx.notify();
                        }));
                } else {
                    tile = tile.child(div().text_color(p.faint).child(if day > today {
                        ""
                    } else {
                        "—"
                    }));
                }
                line = line.child(cell.child(tile));
            }
            grid = grid.child(line);
        }
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(header)
            .child(grid)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{Apps, Heard, Instant, TrafficDay, View, point, px};

    #[test]
    fn deferred_app_load_rechecks_the_day_after_a_refresh_or_month_switch() {
        let today = time::Date::from_calendar_date(2026, time::Month::March, 2).unwrap();
        let yesterday = today.previous_day().unwrap();
        let mut view = View::default();
        let mut rows = [yesterday, today].map(|date| TrafficDay {
            day: super::calendar_day(date),
            ..Default::default()
        });
        assert!(view.still_showing(today, today, &rows));
        rows[1].unavailable = true;
        assert!(!view.still_showing(today, today, &rows));
        assert!(view.still_showing(yesterday, today, &rows));
        view.month = Some((2026, 2));
        assert!(!view.still_showing(yesterday, today, &rows));
    }

    #[test]
    fn adapter_selection_follows_the_latest_name_for_the_same_id() {
        let mut view = View {
            adapter: Some(("abc".into(), "Old".into())),
            ..Default::default()
        };
        let mut latest = TrafficDay {
            day: 42,
            ..Default::default()
        };
        latest.breakdown = serde_json::from_str(
            r#"[{"id":"other","name":"Old","received":1,"sent":0},{"id":"abc","name":"New","received":2,"sent":0}]"#,
        ).unwrap();
        let mut earlier = latest.clone();
        earlier.day = 41;
        earlier.breakdown[1].name = "Old".into();
        view.accept_month(&[earlier, latest]);
        assert_eq!(view.adapter, Some(("abc".into(), "New".into())));
        view.accept_month(&[]);
        assert_eq!(view.adapter, Some(("abc".into(), "New".into())));
    }

    #[test]
    fn refresh_only_expires_a_completed_live_ranking_back_at_the_top() {
        let rows = [TrafficDay {
            day: 42,
            ..Default::default()
        }];
        let mut view = View {
            selected: Some(42),
            apps: Some(Apps {
                generation: 1,
                live: true,
                rows: Heard::NotYet,
            }),
            ..Default::default()
        };
        view.accept_month(&rows);
        view.apps.as_mut().unwrap().rows = Heard::Told(vec![]);
        view.scroll.set_offset(point(px(0.), px(-120.)));
        view.accept_month(&rows);
        assert!(view.apps.is_some());
        view.scroll.set_offset(point(px(0.), px(0.)));
        view.accept_month(&rows);
        assert!(view.apps.is_none());
        assert_eq!(view.selected, Some(42));
        view.apps = Some(Apps {
            generation: 2,
            live: false,
            rows: Heard::Told(vec![]),
        });
        view.accept_month(&rows);
        assert!(view.apps.is_some());
    }

    #[test]
    fn rollover_drops_app_selection_and_clear_invalidates_replies() {
        let mut view = View {
            asked: Some((10, Instant::now())),
            selected: Some(11),
            apps: Some(Apps {
                generation: 2,
                live: false,
                rows: Heard::NotYet,
            }),
            generation: Some(3),
            ..Default::default()
        };
        view.reset_month(41, 70);
        assert!(view.selected.is_none() && view.apps.is_none());
        view.estimates.push(TrafficDay::default());
        view.backfilled = true;
        view.invalidate();
        assert!(view.asked.is_none() && view.generation.is_none());
        assert!(view.estimates.is_empty() && !view.backfilled);
    }

    #[test]
    fn first_direct_sample_rechecks_the_cached_full_day_estimate() {
        let mut view = View::default();
        let estimate = TrafficDay {
            day: 42,
            estimated: true,
            received: 100,
            ..Default::default()
        };
        view.accept_month(std::slice::from_ref(&estimate));
        view.asked = Some((31, Instant::now()));
        let direct = TrafficDay {
            day: 42,
            since_ms: Some(123),
            received: 7,
            ..Default::default()
        };
        let rows = view.accept_month(std::slice::from_ref(&direct));
        assert_eq!(rows[0].received, 7);
        assert!(!view.backfilled && view.asked.is_none());

        let prior = TrafficDay {
            since_ms: direct.since_ms,
            received: 90,
            ..estimate
        };
        view.asked = Some((31, Instant::now()));
        let rows = view.accept_month(&[direct.clone(), prior]);
        assert_eq!(rows[0].received, 97);
        let rows = view.accept_month(&[direct]);
        assert_eq!(rows[0].received, 97);
        assert!(view.backfilled && view.asked.is_some());
    }

    #[test]
    fn reentry_and_unavailable_days_release_the_previous_app_ranking() {
        let mut view = View {
            selected: Some(10),
            ..Default::default()
        };
        view.reset_month(41, 70);
        assert!(view.selected.is_none());
        view.selected = Some(42);
        view.apps = Some(Apps {
            generation: 7,
            live: false,
            rows: Heard::NotYet,
        });
        let bad = TrafficDay {
            day: 42,
            unavailable: true,
            ..Default::default()
        };
        let good = TrafficDay {
            day: 43,
            estimated: true,
            ..Default::default()
        };
        let rows = view.accept_month(&[bad, good.clone()]);
        assert!(!view.backfilled && view.apps.is_none() && view.selected.is_none());
        assert_eq!(rows.iter().find(|r| !r.unavailable).unwrap().day, 43);
        view.accept_month(&[good]);
        assert!(view.backfilled);
        assert_eq!(view.estimates.len(), 1);
    }
}
