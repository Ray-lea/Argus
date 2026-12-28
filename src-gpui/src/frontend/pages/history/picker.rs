//! The custom range, a dialog of its own opened from the range pill's
//! "Custom…" (the pill's drop-down keeps the common ranges for everyday use): the
//! common ranges on the left; a month of days, each with how much of it was
//! recorded, and the exact start and end; and, folded under them until asked
//! for, the last 30 days hour by hour beside the events found in them. A
//! common range applies at once; days, typed times, hours and events on
//! Apply (a day's double click at once); Cancel or Esc leaves the range as
//! it was.
use super::series::{DAY, GapReason, HOUR, MINUTE, Part, Points};
use super::state::Range;
use super::*;
use crate::frontend::dialogs::Modal;
use crate::frontend::widgets::Tone;
use argus_core::history::{HistoryEvent, ResourceKind};
use gpui_kit::component::dialog::Dialog;
use gpui_kit::component::input::{InputEvent, InputState};
use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;

/// A common range, by what it covers.
#[derive(Clone, Copy, PartialEq)]
enum Preset {
    Last(i64),
    Today,
    Yesterday,
    All,
}
const PRESETS: [(&str, Preset); 10] = [
    ("last5m", Preset::Last(5 * MINUTE)),
    ("last15m", Preset::Last(15 * MINUTE)),
    ("last1h", Preset::Last(HOUR)),
    ("last6h", Preset::Last(6 * HOUR)),
    ("last24h", Preset::Last(DAY)),
    ("last7d", Preset::Last(7 * DAY)),
    ("last30d", Preset::Last(30 * DAY)),
    ("all", Preset::All),
    ("today", Preset::Today),
    ("yesterday", Preset::Yesterday),
];

/// What the 30-day map can show, and the readings each needs.
const HEATS: [(&str, &[&str]); 6] = [
    ("cpu", &["cpu"]),
    ("gpu", &["gpu"]),
    ("npu", &["npu"]),
    ("mem", &["memUsed", "memTotal"]),
    ("temp", &["cpuTemp"]),
    ("net", &["netReceive"]),
];
/// The event kinds to list, "all" first.
const FILTERS: [&str; 9] = [
    "all", "cpu", "temp", "mem", "gpu", "npu", "net", "disk", "gap",
];
/// Days the map and the events cover, today included.
const OVERVIEW_DAYS: usize = 30;
/// The map's height, the room for the hours beside it and the days under it.
const MAP_HEIGHT: f32 = 150.;
const MAP_GUTTER: f32 = 34.;
const MAP_FOOT: f32 = 18.;
/// A calendar day, and a month of them.
const CELL_W: f32 = 30.;
const CELL_H: f32 = 28.;
const MONTH_W: f32 = 7. * CELL_W;
/// The margin of the month's panel at either side, and the narrower one in
/// a dialog with no room for a month of whole days (`MonthFit`).
const MAIN_PAD: f32 = 14.;
const NARROW_PAD: f32 = 6.;
/// The common ranges' column, and the dialog's width: the columns, their
/// border and the dialog's margins.
const PRESETS_W: f32 = 132.;
const PANEL_W: f32 = PRESETS_W + MONTH_W + 2. * 14. + 2. + 48.;
/// Wider with the overview open: the events in a column beside the
/// calendar and the 30 days of hours under it.
const PANEL_WIDE: f32 = 720.;
/// What the dialog keeps from the window's edges, the least width of the
/// events beside the calendar, and their height under it: a window too
/// narrow for the columns side by side (`stacked`) has them one under
/// another.
const DIALOG_MARGIN: f32 = 16.;
const EVENTS_MIN_W: f32 = 200.;
const EVENTS_STACKED_H: f32 = 240.;
/// The dialog body's margins at either side, one under another.
const STACKED_MARGIN: f32 = 16.;
/// The most events listed.
const EVENTS_SHOWN: usize = 40;

/// The picker while open: the range it would apply, and how it is being chosen.
pub(super) struct Picker {
    pub(super) from: i64,
    pub(super) to: i64,
    /// A first day was clicked: a click on a later day ends the range there.
    picking: bool,
    /// The range ends at the present and follows it.
    pub(super) follow: bool,
    /// The month shown: year and month (1–12).
    month: (i32, u8),
    error: Option<String>,
    filter: &'static str,
    /// Hours dragged over on the map: where the drag began and where it is.
    drag: Option<(usize, usize)>,
    hover: Option<usize>,
    /// Where the map was laid out, for the pointer.
    map: Rc<Cell<Bounds<Pixels>>>,
    /// What the hours were last asked for, and the events when.
    asked: Option<(i64, i64, Vec<String>)>,
    events_asked: Option<Instant>,
    /// The days and hours worked out from the answer, and for which answer.
    derived: Option<(DerivedKey, Derived)>,
}

impl Picker {
    /// The picker's state for the test controls (`history.pickerState`):
    /// the range it would apply, the calendar's column its first day is in
    /// (0 for Monday), whether that day waits for a last one, and whether
    /// the last 30 days show (`overview`).
    pub(super) fn inspect(&self, overview: bool) -> Value {
        json!({
            "range": [self.from, self.to],
            "column": date_of(self.from).map(|day| day.weekday().number_days_from_monday()),
            "picking": self.picking,
            "overview": overview,
        })
    }
}

/// How wide a column of the month's days is, and the margin of its panel.
#[derive(Clone, Copy)]
struct MonthFit {
    cell: f32,
    pad: f32,
}

impl MonthFit {
    /// In the dialog `width` wide, its columns one under another (`stacked`)
    /// or side by side, `scale` device pixels to a logical one: where it has
    /// no room for a month of whole days, the panel's margins narrow, and so
    /// do the seven columns, each as wide as the others. Those are whole
    /// device pixels, which the layout keeps as they are: rounded one by one
    /// from a fraction, seven of them can come to more than the month that
    /// holds them, and the last day of a week goes on to the next line.
    fn of(width: f32, stacked: bool, scale: f32) -> Self {
        let device = |length| gpui_kit::gpui::round_to_device_pixel(length, scale);
        let border = gpui_kit::gpui::round_stroke_to_device_pixel(1., scale);
        let room = device(width) - 4. * border - 2. * device(STACKED_MARGIN);
        let full = device(CELL_W);
        if stacked && room - 2. * device(MAIN_PAD) < 7. * full {
            let narrow = ((room - 2. * device(NARROW_PAD)) / 7.).floor();
            return Self {
                cell: narrow.clamp(1., full) / scale,
                pad: NARROW_PAD,
            };
        }
        // Keep the normal month where its seven individually snapped days fit.
        let cell = if 7. * full <= device(MONTH_W) {
            CELL_W
        } else {
            (full - 1.) / scale
        };
        Self {
            cell,
            pad: MAIN_PAD,
        }
    }
}

type DerivedKey = (i64, usize, i64, &'static str);

/// The answer by day: hours recorded and the mean CPU, by local midnight; and
/// the actual local hours of the last 30 days, oldest first.
#[derive(Default)]
struct Derived {
    days: HashMap<i64, (u32, f64)>,
    starts: Vec<i64>,
    cells: Vec<HeatHour>,
}

#[derive(Clone, Copy)]
struct HeatHour {
    day: usize,
    from: i64,
    to: i64,
    // Vertical coordinates on the local 00:00–24:00 axis.
    top: f32,
    bottom: f32,
    value: Option<f64>,
}

fn day_hours(day: usize, start: i64, end: i64, wall: impl Fn(i64) -> (u8, u8)) -> Vec<HeatHour> {
    let mut cells = Vec::new();
    let mut from = start;
    while from < end {
        let (hour, minute) = if end - start == DAY {
            (((from - start) / HOUR) as u8, 0)
        } else {
            wall(from)
        };
        let to = (from + HOUR - i64::from(minute) * MINUTE).min(end);
        let top = f32::from(hour) + f32::from(minute) / 60.;
        cells.push(HeatHour {
            day,
            from,
            to,
            top,
            bottom: f32::from(hour) + 1.,
            value: None,
        });
        from = to;
    }
    // Split the repeated clock hour between its occurrences. A skipped hour
    // has no cell, so it can neither show a reading nor accept a click.
    for group in cells.chunk_by_mut(|a, b| a.bottom == b.bottom) {
        if group.len() == 1 {
            continue;
        }
        let top = group[0].top;
        let first = group[0].from;
        let elapsed = (group.last().unwrap().to - first) as f32;
        for cell in group {
            cell.top = top + (cell.from - first) as f32 / elapsed;
            cell.bottom = top + (cell.to - first) as f32 / elapsed;
        }
    }
    cells
}

fn heat_hit(cells: &[HeatHour], day: usize, hour: f32) -> Option<usize> {
    let i = cells.partition_point(|c| c.day < day || (c.day == day && c.bottom <= hour));
    cells
        .get(i)
        .filter(|c| c.day == day && hour >= c.top)
        .map(|_| i)
}

fn heat_range(cells: &[HeatHour], a: usize, b: usize) -> Option<(i64, i64)> {
    Some((cells.get(a.min(b))?.from, cells.get(a.max(b))?.to))
}

/// The local date of `ts`.
fn date_of(ts: i64) -> Option<time::Date> {
    local(ts).map(|t| t.date())
}

/// The first instant of a local date. Some time zones skip or repeat midnight.
fn midnight(date: time::Date) -> i64 {
    moment_with(date.midnight(), local)
}

/// The moment `clock` shows `wall`: the first of the two where the clocks
/// were put back over it, and the moment they went forward where they skipped
/// it. A day is not always 24 hours, so `wall` is no fixed time from midnight.
fn moment_with(
    wall: time::PrimitiveDateTime,
    clock: impl Fn(i64) -> Option<time::OffsetDateTime>,
) -> i64 {
    let utc = wall.assume_utc().unix_timestamp();
    let offset = |sec: i64| clock(sec * 1000).map_or(0, |t| i64::from(t.offset().whole_seconds()));
    // The offsets in force a day either side: no zone changes twice in between.
    let [before, after] = [-86_400, 86_400].map(|by| utc - offset(utc + by));
    let shown = |sec: i64| sec + offset(sec);
    if let Some(sec) = [before, after].into_iter().find(|&sec| shown(sec) == utc) {
        return sec * 1000;
    }
    let (mut lo, mut hi) = (after.min(before), after.max(before));
    while hi - lo > 1 {
        let mid = lo + (hi - lo) / 2;
        if shown(mid) >= utc {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    hi * 1000
}

pub(super) fn day_start(ts: i64) -> i64 {
    date_of(ts).map_or(ts - ts.rem_euclid(DAY), midnight)
}

/// The first of a month and the number of its days.
fn month_days(year: i32, month: u8) -> Option<(time::Date, u8)> {
    let month = time::Month::try_from(month).ok()?;
    let first = time::Date::from_calendar_date(year, month, 1).ok()?;
    Some((first, month.length(year)))
}

fn shift_month((year, month): (i32, u8), by: i32) -> (i32, u8) {
    let index = year * 12 + i32::from(month) - 1 + by;
    (index.div_euclid(12), (index.rem_euclid(12) + 1) as u8)
}

/// `2026/11/19 16:40`, as the picker's boxes show times.
fn format_local(ts: i64) -> String {
    local(ts).map_or_else(String::new, |t| {
        format!(
            "{:04}/{:02}/{:02} {:02}:{:02}",
            t.year(),
            u8::from(t.month()),
            t.day(),
            t.hour(),
            t.minute()
        )
    })
}

/// A local time typed as year, month, day and, optionally, hour and minute,
/// with any separators between them.
fn parse_local(text: &str) -> Option<i64> {
    parse_local_with(text, local)
}

fn parse_local_with(
    text: &str,
    clock: impl Fn(i64) -> Option<time::OffsetDateTime>,
) -> Option<i64> {
    let numbers = text
        .split(|c: char| !c.is_ascii_digit())
        .filter(|part| !part.is_empty())
        .map(|part| part.parse::<u32>().ok())
        .collect::<Option<Vec<_>>>()?;
    let (year, month, day, hour, minute) = match numbers[..] {
        [y, m, d] => (y, m, d, 0, 0),
        [y, m, d, h, min] => (y, m, d, h, min),
        _ => return None,
    };
    let date = time::Date::from_calendar_date(
        i32::try_from(year).ok()?,
        time::Month::try_from(u8::try_from(month).ok()?).ok()?,
        u8::try_from(day).ok()?,
    )
    .ok()?;
    // 24:00 ends the day.
    let wall = if (hour, minute) == (24, 0) {
        date.next_day()?.midnight()
    } else {
        date.with_hms(u8::try_from(hour).ok()?, u8::try_from(minute).ok()?, 0)
            .ok()?
    };
    Some(moment_with(wall, clock))
}

impl Picker {
    fn new(from: i64, to: i64, follow: bool) -> Self {
        let month = date_of(to).map_or((2026, 1), |d| (d.year(), u8::from(d.month())));
        Self {
            from,
            to,
            picking: false,
            follow,
            month,
            error: None,
            filter: "all",
            drag: None,
            hover: None,
            map: Rc::new(Cell::new(Bounds::default())),
            asked: None,
            events_asked: None,
            derived: None,
        }
    }
}

impl Desktop {
    /// Opens the picker on the range shown, with the boxes filled in.
    pub(super) fn history_open_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_dialog("historyRange", json!({}), window, cx);
        let now = self.history_now();
        let (from, to) = self.perf.history.extent;
        let picker = Picker::new(from, to.min(now), self.perf.history.follow);
        self.history_picker_inputs(window, cx);
        self.perf.history.picker = Some(picker);
        self.history_picker_fill(window, cx);
        self.history_picker_load(window, cx);
        cx.notify();
    }

    /// The dialog closed (Cancel, Esc, a range applied): the pending range goes.
    pub(in crate::frontend) fn history_picker_closed(&mut self) {
        self.perf.history.picker = None;
    }

    /// Closes the dialog once a range is applied.
    fn history_end_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.perf.history.picker = None;
        if self
            .overlay
            .modal
            .as_ref()
            .is_some_and(|m| m.kind == crate::frontend::dialogs::ModalKind::HistoryRange)
        {
            self.close_overlay(window, cx);
        }
    }

    /// The start and end boxes, made once: Enter in either applies.
    fn history_picker_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for key in ["historyFrom", "historyTo"] {
            if self.overlay.inputs.contains_key(key) {
                continue;
            }
            let input = cx.new(|cx| InputState::new(window, cx));
            self.subscriptions.push(cx.subscribe_in(
                &input,
                window,
                |this, _, event, window, cx| {
                    if matches!(event, InputEvent::PressEnter { .. }) {
                        this.history_picker_apply(window, cx);
                    }
                },
            ));
            self.overlay.inputs.insert(key.into(), input);
        }
    }

    /// Writes the pending range into the boxes.
    fn history_picker_fill(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(picker) = &self.perf.history.picker else {
            return;
        };
        for (key, ts) in [("historyFrom", picker.from), ("historyTo", picker.to)] {
            if let Some(input) = self.overlay.inputs.get(key).cloned() {
                let text = format_local(ts);
                input.update(cx, |state, cx| state.set_value(text, window, cx));
            }
        }
    }

    /// The pending range from a day, the map or an event: the boxes follow,
    /// and so does the calendar when the range leaves it.
    fn history_picker_set(
        &mut self,
        from: i64,
        to: i64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let now = self.history_now();
        let first = self.perf.history.first.unwrap_or(from);
        let Some(picker) = &mut self.perf.history.picker else {
            return;
        };
        picker.from = from.max(first.min(from)).min(now);
        picker.to = to.min(now).max(picker.from + MINUTE);
        picker.follow = picker.to >= now - MINUTE;
        picker.error = None;
        if let Some(end) = date_of(picker.to - 1) {
            picker.month = (end.year(), u8::from(end.month()));
        }
        self.history_picker_fill(window, cx);
        self.history_picker_load(window, cx);
        cx.notify();
    }

    /// Asks for the hours of the months shown and of the last 30 days, and
    /// for the events once the overview shows.
    fn history_picker_load(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now = self.history_now();
        let overview = self.prefs.get::<bool>("history.overview", false);
        let heat = self.history_heat();
        let Some(picker) = &mut self.perf.history.picker else {
            return;
        };
        let today = date_of(now);
        let shown = picker.month;
        let from = month_days(shown.0, shown.1).map(|(first, _)| midnight(first));
        let start = today.map(|d| midnight(d - time::Duration::days(OVERVIEW_DAYS as i64 - 1)));
        let (Some(from), Some(start)) = (from, start) else {
            return;
        };
        let from = from.min(start);
        let mut keys = vec!["cpu"];
        if let Some((_, needs)) = HEATS.iter().find(|(key, _)| *key == heat) {
            keys.extend(needs.iter().filter(|k| **k != "cpu"));
        }
        let keys = keys.into_iter().map(str::to_owned).collect::<Vec<_>>();
        let ask_key = (from, now, keys.clone());
        let ask_hours = picker.asked.as_ref() != Some(&ask_key);
        if ask_hours {
            picker.asked = Some(ask_key);
        }
        let ask_events = overview
            && picker
                .events_asked
                .is_none_or(|at| at.elapsed() >= Duration::from_secs(60));
        if ask_events {
            picker.events_asked = Some(Instant::now());
        }
        if ask_hours {
            self.request(
                crate::app_command::AppCommand::HistoryPoints {
                    from,
                    to: now,
                    bucket: HOUR,
                    origin: from,
                    keys,
                },
                Some(Answer::HistoryDays),
                crate::app_command::RequestMeta::default(),
                window,
                cx,
            );
        }
        if ask_events {
            self.request(
                crate::app_command::AppCommand::HistoryEvents {
                    from: start,
                    to: now,
                },
                Some(Answer::HistoryEvents),
                crate::app_command::RequestMeta::default(),
                window,
                cx,
            );
        }
    }

    /// The reading the map shows (a preference).
    fn history_heat(&self) -> &'static str {
        let saved = self.prefs.get::<String>("history.heat", "cpu".into());
        HEATS
            .iter()
            .map(|(key, _)| *key)
            .find(|key| *key == saved && (*key != "npu" || self.history_has_npu()))
            .unwrap_or("cpu")
    }

    /// Applies a common range at once.
    fn history_picker_preset(
        &mut self,
        preset: Preset,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let clock = self.history_clock();
        let now = self.history_now();
        match preset {
            Preset::Last(length) => {
                self.perf.history.set_range(Range::Last(length), clock);
                if let Some(id) = Range::Last(length).id() {
                    self.prefs.set("historyRange", id);
                }
            }
            Preset::Today => {
                self.perf.history.set_range(Range::Today, clock);
            }
            Preset::Yesterday => {
                let today = day_start(now);
                let start = date_of(today - HOUR).map_or(today - DAY, midnight);
                self.perf.history.set_fixed(start, today);
                self.perf.history.range_name = Some("history.picker.yesterday");
            }
            Preset::All => {
                self.perf.history.set_range(Range::All, clock);
                self.prefs.set("historyRange", "all");
            }
        }
        self.history_end_picker(window, cx);
        self.load_history(window, cx);
        cx.notify();
    }

    /// Applies the times in the boxes, or says what is wrong with them.
    pub(in crate::frontend) fn history_picker_apply(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(picker) = self.perf.history.picker.as_ref() else {
            return;
        };
        let text = |key: &str| {
            self.overlay
                .inputs
                .get(key)
                .map(|input| input.read(cx).value().to_string())
                .unwrap_or_default()
        };
        let now = self.history_now();
        let first = self.perf.history.first;
        let follow = picker.follow;
        let endpoint = |key, ts| {
            let value = text(key);
            if format_local(ts) == value {
                Some(ts)
            } else {
                parse_local(&value)
            }
        };
        let from = endpoint("historyFrom", picker.from);
        let to = if follow {
            Some(now)
        } else {
            endpoint("historyTo", picker.to)
        };
        let error = match (from, to) {
            (Some(a), Some(b)) if b <= a => Some(label("history.picker.error.order")),
            (Some(a), Some(b)) if first.is_none_or(|first| b < first) || a > now => {
                Some(match first {
                    Some(first) => tr!(
                        "history.picker.error.none",
                        first = moment_label(first, false)
                    ),
                    None => label("history.picker.error.empty"),
                })
            }
            (Some(_), Some(_)) => None,
            _ => Some(tr!(
                "history.picker.error.format",
                example = format_local(now)
            )),
        };
        if let Some(error) = error {
            if let Some(picker) = &mut self.perf.history.picker {
                picker.error = Some(error);
            }
            cx.notify();
            return;
        }
        let (Some(a), Some(b)) = (from, to) else {
            return;
        };
        let a = a.max(first.unwrap_or(a));
        let clock = self.history_clock();
        if follow {
            self.perf.history.set_range(Range::Since(a), clock);
        } else {
            self.perf.history.set_fixed(a, b.min(now));
        }
        self.history_end_picker(window, cx);
        self.load_history(window, cx);
        cx.notify();
    }

    /// The days and hours from the answer, worked out once per answer.
    fn history_picker_derive(&mut self) {
        let heat = self.history_heat();
        let now = self.history_now();
        let Some(answer) = self.held.history_days.get() else {
            return;
        };
        let Some(picker) = &mut self.perf.history.picker else {
            return;
        };
        let (from, to, keys) = match &picker.asked {
            Some(asked) => asked.clone(),
            None => {
                let Some(first) = answer.ts.first() else {
                    return;
                };
                (*first, now, vec![heat.to_owned()])
            }
        };
        let key = (
            answer.ts.first().copied().unwrap_or(0),
            answer.ts.len(),
            to,
            heat,
        );
        if picker.derived.as_ref().is_some_and(|(k, _)| *k == key) {
            return;
        }
        let points = Points::from_series(answer.clone(), from, to, HOUR, 0, keys);
        // Local midnights over the answer's window, for days of 23 or 25 hours too.
        let mut starts = Vec::new();
        if let (Some(mut day), Some(last)) = (date_of(points.from), date_of(now)) {
            while day <= last {
                starts.push(midnight(day));
                let Some(next) = day.next_day() else {
                    break;
                };
                day = next;
            }
        }
        let day_of = |ts: i64| {
            let i = starts.partition_point(|start| *start <= ts);
            i.checked_sub(1).map(|i| (i, starts[i]))
        };
        let mut days: HashMap<i64, (u32, f64)> = HashMap::new();
        let map_from = starts.len().saturating_sub(OVERVIEW_DAYS);
        let mut cells = Vec::new();
        for (day, &start) in starts[map_from..].iter().enumerate() {
            if let Some(end) = date_of(start).and_then(|d| d.next_day()).map(midnight) {
                cells.extend(day_hours(day, start, end, |ts| {
                    local(ts).map_or((0, 0), |t| (t.hour(), t.minute()))
                }));
            }
        }
        for (i, ts) in points.ts.iter().enumerate() {
            let Some((index, start)) = day_of(*ts) else {
                continue;
            };
            if let Some(cpu) = points.value("cpu", Part::Mean, i) {
                let entry = days.entry(start).or_default();
                entry.0 += 1;
                entry.1 += cpu;
            }
            if index < map_from {
                continue;
            }
            let value = match heat {
                "mem" => points
                    .value("memUsed", Part::Mean, i)
                    .zip(points.value("memTotal", Part::Mean, i))
                    .filter(|(_, total)| *total > 0.)
                    .map(|(used, total)| used / total * 100.),
                "gpu" => points.value("gpu", Part::Mean, i),
                "npu" => points.value("npu", Part::Mean, i),
                "temp" => points.value("cpuTemp", Part::Mean, i),
                "net" => points.value("netReceive", Part::Mean, i),
                _ => points.value("cpu", Part::Mean, i),
            };
            let pos = cells.partition_point(|c| c.to <= *ts);
            if let Some(cell) = cells.get_mut(pos).filter(|c| c.from <= *ts) {
                cell.value = value.or(cell.value);
            }
        }
        for entry in days.values_mut() {
            entry.1 /= f64::from(entry.0.max(1));
        }
        let starts = starts[map_from..].to_vec();
        picker.derived = Some((
            key,
            Derived {
                days,
                starts,
                cells,
            },
        ));
    }

    /// The custom range as a dialog (`historyRange`), opened from the range
    /// pill's "Custom…": the common ranges, a month of days with the exact
    /// ends, and folded under them the last 30 days with their events; Cancel
    /// and Apply in its footer.
    pub(in crate::frontend) fn history_range_dialog(
        &mut self,
        dialog: Dialog,
        modal: &Modal,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Dialog {
        let id = modal.id;
        if self.perf.history.picker.is_none() {
            return dialog;
        }
        self.history_picker_derive();
        let p = self.nav.palette;
        let overview = self.prefs.get::<bool>("history.overview", false);
        // The common ranges, the calendar and the events side by side where
        // the dialog has room; in a narrow window one under another, with
        // a narrower margin so that the calendar fits.
        let width = (f32::from(window.viewport_size().width) - 2. * DIALOG_MARGIN)
            .min(self.history_range_width());
        let side = PRESETS_W + MONTH_W + 28. + 2.;
        let stacked = width - 48. < side + if overview { 14. + EVENTS_MIN_W } else { 0. };
        let fit = MonthFit::of(width, stacked, window.scale_factor());
        let body = div()
            .pt(px(22.))
            .px(px(if stacked { STACKED_MARGIN } else { 24. }))
            .pb(px(12.))
            .flex()
            .flex_col()
            .gap(px(12.))
            .text_size(theme::font(13.))
            .line_height(relative(1.4))
            .child(self.dialog_title(modal.title.clone()));
        // The common ranges and the calendar, with the fold under them and,
        // open, the map of hours under that.
        let left = div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .when(!stacked, |d| d.w(px(side)).flex_shrink_0())
            .child(
                div()
                    .flex()
                    .when(stacked, |d| d.flex_col())
                    .border_1()
                    .border_color(p.stroke)
                    .rounded(px(6.))
                    .child(self.history_picker_presets(stacked, cx))
                    .child(self.history_picker_main(fit, window, cx)),
            )
            .child(self.history_picker_fold(overview, cx))
            .when(overview, |d| d.child(self.history_overview(cx)));
        let body = if overview {
            // The events in a column of their own, from the top to the bottom
            // of what is beside them: laid over its room rather than in it,
            // so that a long list scrolls inside instead of growing the dialog.
            // Under the rest, they keep a height of their own.
            body.child(
                div()
                    .flex()
                    .when(stacked, |d| d.flex_col())
                    .gap(px(14.))
                    .child(left)
                    .child(
                        div()
                            .relative()
                            .when(stacked, |d| d.h(px(EVENTS_STACKED_H)))
                            .when(!stacked, |d| d.flex_1())
                            .min_w_0()
                            .child(
                                div()
                                    .absolute()
                                    .inset_0()
                                    .flex()
                                    .px(px(12.))
                                    .pt(px(8.))
                                    .pb(px(10.))
                                    .border_1()
                                    .border_color(p.stroke)
                                    .rounded(px(6.))
                                    .child(self.history_events_list(window, cx)),
                            ),
                    ),
            )
        } else {
            body.child(left)
        };
        // The buttons one over the other where they do not fit side by side.
        dialog.child(self.dialog_body(id).child(body)).footer(
            self.measure(id, 1).child(
                self.dialog_footer()
                    .flex_wrap()
                    .child(
                        self.btn(
                            "history-picker-cancel",
                            label("common.cancel"),
                            None,
                            Tone::Plain,
                        )
                        .min_w(px(96.))
                        .on_click(
                            cx.listener(|this, _, window, cx| this.close_overlay(window, cx)),
                        ),
                    )
                    .child(
                        self.btn(
                            "history-picker-apply",
                            label("history.picker.apply"),
                            None,
                            Tone::Accent,
                        )
                        .min_w(px(96.))
                        .track_focus(&self.primary_focus(id, cx))
                        .on_click(
                            cx.listener(|this, _, window, cx| {
                                this.history_picker_apply(window, cx)
                            }),
                        ),
                    ),
            ),
        )
    }

    /// The dialog's width: wider with the 30 days open.
    pub(in crate::frontend) fn history_range_width(&self) -> f32 {
        if self.prefs.get::<bool>("history.overview", false) {
            PANEL_WIDE
        } else {
            PANEL_W
        }
    }

    /// The common ranges, the one in force marked: in a column beside the
    /// calendar, or across the dialog over it (`stacked`).
    fn history_picker_presets(&self, stacked: bool, cx: &mut Context<Self>) -> AnyElement {
        let p = self.nav.palette;
        let current = |preset: Preset| match (preset, self.perf.history.range) {
            (Preset::Last(a), Range::Last(b)) => a == b && self.perf.history.range_name.is_none(),
            (Preset::All, Range::All) => true,
            (Preset::Today, Range::Today) => true,
            (Preset::Yesterday, _) => {
                self.perf.history.range_name == Some("history.picker.yesterday")
            }
            _ => false,
        };
        div()
            .flex_shrink_0()
            .when(!stacked, |d| d.w(px(PRESETS_W)).border_r_1())
            .when(stacked, |d| d.border_b_1())
            .p(px(4.))
            .flex()
            .flex_col()
            .gap(px(1.))
            .border_color(p.stroke)
            .children(PRESETS.iter().map(|(key, preset)| {
                let preset = *preset;
                let on = current(preset);
                div()
                    .when(*key == "today", |d| {
                        d.mt(px(4.)).border_t_1().border_color(p.stroke).pt(px(4.))
                    })
                    .id(SharedString::from(format!("history-preset-{key}")))
                    .flex()
                    .items_center()
                    .h(px(26.))
                    .px(px(10.))
                    .relative()
                    .rounded(px(5.))
                    .text_size(theme::font(12.5))
                    .cursor_pointer()
                    // The range in use: the selection mark, as a drop-down's
                    // chosen option, the fill left to the pointer.
                    .when(on, |d| {
                        d.font_weight(FontWeight::SEMIBOLD).child(
                            widgets::selection_mark(p.accent)
                                // Level with the text, below the rule over "today".
                                .when(*key == "today", |mark| mark.top(px(4.))),
                        )
                    })
                    .hover(move |s| s.bg(p.hover_strong))
                    .child(label(&format!("history.picker.{key}")))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.history_picker_preset(preset, window, cx);
                    }))
            }))
            .into_any_element()
    }

    /// The month, the exact ends, following and Apply.
    fn history_picker_main(
        &mut self,
        fit: MonthFit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.nav.palette;
        let Some(picker) = &self.perf.history.picker else {
            return div().into_any_element();
        };
        let month = picker.month;
        let follow = picker.follow;
        let error = picker.error.clone();
        let field =
            |this: &Self, key: &str, name: &str, enabled: bool, window: &Window, cx: &App| {
                let input = this.overlay.inputs.get(key).cloned()?;
                Some(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(div().flex_shrink_0().text_color(p.muted).child(label(name)))
                        .child(div().flex_1().min_w_0().child(this.text_field(
                            &input,
                            widgets::input(&input),
                            format_local(0).into(),
                            enabled,
                            window,
                            cx,
                        ))),
                )
            };
        let follow_box = div()
            .id("history-picker-follow")
            .flex()
            .items_start()
            .gap(px(8.))
            .cursor_pointer()
            .text_color(p.muted)
            .child(self.check_box(follow, false))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(label("history.picker.follow")),
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                let now = this.history_now();
                if let Some(picker) = &mut this.perf.history.picker {
                    picker.follow = !follow;
                    if picker.follow {
                        picker.to = now;
                    }
                }
                this.history_picker_fill(window, cx);
                cx.notify();
            }));
        div()
            .flex_1()
            .min_w_0()
            .px(px(fit.pad))
            .pt(px(8.))
            .pb(px(12.))
            .flex()
            .flex_col()
            .gap(px(8.))
            .text_size(theme::font(12.5))
            .child(self.history_month(month, fit.cell, cx))
            .children(field(
                self,
                "historyFrom",
                "history.picker.start",
                true,
                window,
                cx,
            ))
            .children(field(
                self,
                "historyTo",
                "history.picker.end",
                !follow,
                window,
                cx,
            ))
            .child(follow_box)
            .when_some(error, |d, error| {
                d.child(
                    div()
                        .text_size(theme::font(12.))
                        .text_color(p.danger)
                        .child(error),
                )
            })
            .into_any_element()
    }

    /// The fold over the last 30 days and their events.
    fn history_picker_fold(&self, overview: bool, cx: &mut Context<Self>) -> AnyElement {
        let p = self.nav.palette;
        div()
            .id("history-picker-overview")
            .relative()
            .flex()
            .items_center()
            .gap(px(6.))
            .h(px(24.))
            .text_size(theme::font(12.5))
            .text_color(p.muted)
            .cursor_pointer()
            .hover(move |s| s.text_color(p.ink))
            .child(
                icon(
                    if overview {
                        "ChevronDown"
                    } else {
                        "ChevronRight"
                    },
                    p.muted,
                )
                .size(px(14.)),
            )
            .child(label("history.picker.overview"))
            .child(crate::frontend::layout::anchor_probe(
                "history-picker-overview",
                self.nav.anchors.clone(),
            ))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.prefs.set("history.overview", !overview);
                this.history_picker_load(window, cx);
                cx.notify();
            }))
            .into_any_element()
    }

    /// A month of days, each with how much of it was recorded and how busy
    /// the CPU was; the range marked. The arrows go a month either way. A
    /// day's column is `width` wide (`MonthFit`).
    fn history_month(
        &self,
        (year, month): (i32, u8),
        width: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.nav.palette;
        let Some(picker) = &self.perf.history.picker else {
            return div().into_any_element();
        };
        let Some((start, length)) = month_days(year, month) else {
            return div().into_any_element();
        };
        let now = self.history_now();
        let today = date_of(now);
        let first_day = self.perf.history.first.and_then(date_of);
        let derived = picker.derived.as_ref().map(|(_, d)| d);
        let (from, to) = (picker.from, picker.to);
        let start_day = date_of(from);
        let end_day = date_of(to - 1);
        let names = label("format.monthNames");
        let month_name = names
            .split_whitespace()
            .nth(usize::from(month) - 1)
            .map_or_else(|| month.to_string(), str::to_owned);
        let arrow = |id: &'static str, glyph: &'static str, by: i32| {
            div()
                .id(id)
                .size(px(22.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(5.))
                .cursor_pointer()
                .hover(move |s| s.bg(p.hover_strong))
                .child(icon(glyph, p.muted).size(px(14.)))
                .on_click(cx.listener(move |this, _, window, cx| {
                    if let Some(picker) = &mut this.perf.history.picker {
                        picker.month = shift_month(picker.month, by);
                    }
                    this.history_picker_load(window, cx);
                    cx.notify();
                }))
        };
        let head = div()
            .flex()
            .items_center()
            .h(px(22.))
            .mb(px(2.))
            .text_size(theme::font(12.5))
            .font_weight(FontWeight::SEMIBOLD)
            .child(arrow("history-month-previous", "ChevronLeft", -1))
            .child(div().flex_1().text_center().child(tr!(
                "history.picker.month",
                year = year,
                month = month_name
            )))
            .child(arrow("history-month-next", "ChevronRight", 1));
        let weekdays = label("history.picker.weekdays");
        let week = div()
            .flex()
            .children(weekdays.split_whitespace().map(|name| {
                div()
                    .w(px(width))
                    .h(px(20.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(theme::font(11.5))
                    .text_color(p.faint)
                    .child(name.to_owned())
            }));
        let lead = usize::from(start.weekday().number_days_from_monday());
        let mut cells: Vec<AnyElement> = (0..lead)
            .map(|_| div().w(px(width)).h(px(CELL_H)).into_any_element())
            .collect();
        // The last day that can be chosen in the last column: tests take
        // hold of it there, and of today.
        let right = self
            .options
            .test
            .then(|| {
                (1..=length).rev().find(|day| {
                    (lead + usize::from(*day) - 1) % 7 == 6
                        && time::Date::from_calendar_date(year, start.month(), *day).is_ok_and(
                            |date| {
                                today.is_some_and(|t| date <= t)
                                    && first_day.is_some_and(|f| date >= f)
                            },
                        )
                })
            })
            .flatten();
        for day in 1..=length {
            let Ok(date) = time::Date::from_calendar_date(year, start.month(), day) else {
                continue;
            };
            let at = midnight(date);
            let off = today.is_none_or(|t| date > t) || first_day.is_none_or(|f| date < f);
            let (hours, cpu) = derived
                .and_then(|d| d.days.get(&at).copied())
                .unwrap_or((0, 0.));
            let inside = start_day
                .zip(end_day)
                .is_some_and(|(a, b)| date >= a && date <= b);
            let is_start = start_day == Some(date);
            let is_end = end_day == Some(date);
            let ends = inside && (is_start || is_end);
            let is_today = today == Some(date);
            let next = date.next_day().map_or(at + DAY, midnight);
            let coverage = (hours as f32 * HOUR as f32 / (next - at).max(1) as f32).min(1.);
            let tint = 0.35 + 0.65 * (cpu as f32 / 30.).min(1.);
            let text_color = if ends {
                p.on_accent
            } else if off {
                p.faint
            } else {
                p.ink
            };
            let mut cell = div()
                .id(SharedString::from(format!("history-day-{at}")))
                .relative()
                .w(px(width))
                .h(px(CELL_H))
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(2.))
                .text_size(theme::font(12.))
                .text_color(text_color)
                .when(off, |d| d.opacity(0.55))
                .when(inside && !ends, |d| d.bg(p.accent.opacity(0.16)))
                .when(ends, |d| d.bg(p.accent))
                .when(ends && is_start && !is_end, |d| d.rounded_l(px(6.)))
                .when(ends && is_end && !is_start, |d| d.rounded_r(px(6.)))
                .when(ends && is_start && is_end, |d| d.rounded(px(6.)))
                .when(!inside, |d| d.rounded(px(6.)))
                .child(day.to_string())
                .child(
                    div()
                        .w(px(18f32.min(width - 4.)))
                        .h(px(3.))
                        .rounded(px(2.))
                        .bg(if ends {
                            p.on_accent.opacity(0.35)
                        } else {
                            p.stroke_strong
                        })
                        .overflow_hidden()
                        .child(div().h_full().w(relative(coverage)).bg(if ends {
                            p.on_accent
                        } else {
                            p.cpu.opacity(tint)
                        })),
                )
                .when(is_today, |d| {
                    d.child(
                        div()
                            .absolute()
                            .top(px(3.))
                            .right(px(5.))
                            .size(px(4.))
                            .rounded_full()
                            .bg(if ends { p.on_accent } else { p.accent }),
                    )
                });
            if !off {
                let tip = tr!(
                    "history.picker.dayTip",
                    date = month_day(at),
                    count = hours,
                    cpu = format!("{cpu:.0}%")
                );
                cell = cell
                    .cursor_pointer()
                    .when(!ends, |d| d.hover(move |s| s.bg(p.hover_strong)))
                    .tooltip(move |window, cx| widgets::tooltip(tip.clone(), window, cx))
                    .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                        // A double click shows that day at once.
                        if event.click_count() >= 2 {
                            this.history_picker_set(at, next, window, cx);
                            this.history_picker_apply(window, cx);
                            return;
                        }
                        let (from, picking) = this
                            .perf
                            .history
                            .picker
                            .as_ref()
                            .map_or((at, false), |p| (p.from, p.picking));
                        if picking && at >= from {
                            this.history_picker_set(from, next, window, cx);
                            if let Some(picker) = &mut this.perf.history.picker {
                                picker.picking = false;
                            }
                        } else {
                            this.history_picker_set(at, next, window, cx);
                            if let Some(picker) = &mut this.perf.history.picker {
                                picker.picking = true;
                            }
                        }
                    }));
            }
            if right == Some(day) {
                cell = cell.child(crate::frontend::layout::anchor_probe(
                    "history-day-right",
                    self.nav.anchors.clone(),
                ));
            }
            if self.options.test && is_today {
                cell = cell.child(crate::frontend::layout::anchor_probe(
                    "history-day-today",
                    self.nav.anchors.clone(),
                ));
            }
            cells.push(cell.into_any_element());
        }
        div()
            .w(px(7. * width))
            .flex()
            .flex_col()
            .child(head)
            .child(week)
            .child(div().flex().flex_wrap().children(cells))
            .into_any_element()
    }

    /// The last 30 days hour by hour, the reading they show chosen over them.
    fn history_overview(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.nav.palette;
        let heat = self.history_heat();
        let heats = HEATS
            .into_iter()
            .filter(|(key, _)| *key != "npu" || self.history_has_npu())
            .collect::<Vec<_>>();
        let select = self.select(
            "history-heat",
            label("history.picker.heatTitle"),
            heats
                .iter()
                .map(|(key, _)| label(&format!("history.picker.heat.{key}")))
                .collect(),
            heats.iter().position(|(key, _)| *key == heat),
            false,
            move |this, index, window, cx| {
                this.prefs.set("history.heat", heats[index].0);
                this.history_picker_load(window, cx);
                cx.notify();
            },
            cx,
        );
        let hint = self
            .perf
            .history
            .picker
            .as_ref()
            .and_then(|picker| {
                let (_, derived) = picker.derived.as_ref()?;
                let cell = picker.hover?;
                let hour = derived.cells.get(cell)?;
                let start = hour.from;
                let value = hour.value;
                let split = hour.top.fract() != 0. || hour.bottom.fract() != 0.;
                let hours = times_span(
                    with_offset(clock(start, false), start, split),
                    with_offset(clock(hour.to, false), hour.to, split),
                );
                Some(format!(
                    "{} · {}",
                    date_time(month_day(start), hours),
                    value.map_or_else(|| label("history.picker.noRecord"), |v| heat_text(heat, v))
                ))
            })
            .unwrap_or_else(|| label("history.picker.heatHint"));
        let map = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .gap(px(4.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .h(px(26.))
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(label("history.picker.heatTitle")),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(theme::font(11.5))
                            .text_color(p.faint)
                            .child(hint),
                    )
                    .child(select),
            )
            .child(self.history_map(heat, cx));
        map.into_any_element()
    }

    /// The map: a column a day, a row an hour, shaded by the reading; the
    /// range outlined. Dragging over hours, or a click on a day's label,
    /// picks them.
    fn history_map(&self, heat: &'static str, cx: &mut Context<Self>) -> AnyElement {
        let p = self.nav.palette;
        let Some(picker) = &self.perf.history.picker else {
            return div().into_any_element();
        };
        let bounds_cell = picker.map.clone();
        let derived = picker.derived.as_ref().map(|(_, d)| d);
        let starts = derived.map(|d| d.starts.clone()).unwrap_or_default();
        let cells = derived.map(|d| d.cells.clone()).unwrap_or_default();
        let (from, to) = picker
            .drag
            .and_then(|(a, b)| heat_range(&cells, a, b))
            .unwrap_or((picker.from, picker.to));
        let color = match heat {
            "gpu" => p.gpu,
            "npu" => p.npu,
            "mem" => p.memory,
            "temp" => p.temperature,
            "net" => p.network,
            _ => p.cpu,
        };
        let now = self.history_now();
        // Values shade from the lowest to the highest shown (a log scale for rates).
        let scale = move |v: f64| {
            if heat == "net" {
                (1. + v / 1024.).log10()
            } else {
                v
            }
        };
        let (low, high) = cells
            .iter()
            .filter_map(|c| c.value)
            .fold((f64::MAX, f64::MIN), |(lo, hi), v| {
                (lo.min(scale(v)), hi.max(scale(v)))
            });
        let low = if matches!(heat, "cpu" | "gpu" | "npu" | "mem" | "net") {
            0.
        } else {
            low
        };
        let span = (high - low).max(1e-6);
        let stroke = p.stroke;
        let accent = p.accent;
        let days = starts.len();
        let canvas = canvas(
            move |bounds, _, _| bounds_cell.set(bounds),
            move |bounds, _, window, _| {
                if days == 0 {
                    return;
                }
                let w = f32::from(bounds.size.width) / days as f32;
                let h = f32::from(bounds.size.height) / 24.;
                for cell in &cells {
                    if cell.from >= now {
                        continue;
                    }
                    let rect = Bounds::new(
                        point(
                            bounds.origin.x + px(cell.day as f32 * w + 0.5),
                            bounds.origin.y + px(cell.top * h + 0.5),
                        ),
                        size(
                            px((w - 1.).max(1.)),
                            px(((cell.bottom - cell.top) * h - 1.).max(1.)),
                        ),
                    );
                    let shade = match cell.value {
                        Some(v) => {
                            let f = ((scale(v) - low) / span).clamp(0., 1.) as f32;
                            color.opacity(0.1 + 0.9 * f)
                        }
                        None => stroke.opacity(0.35),
                    };
                    window.paint_quad(gpui_kit::fill(rect, shade));
                }
                // The range, outlined day by day.
                for column in cells.chunk_by(|a, b| a.day == b.day) {
                    let selected = &column[column.partition_point(|c| c.to <= from)
                        ..column.partition_point(|c| c.from < to)];
                    let (Some(first), Some(last)) = (selected.first(), selected.last()) else {
                        continue;
                    };
                    let y = |cell: &HeatHour, ts: i64| {
                        let progress = (ts.clamp(cell.from, cell.to) - cell.from) as f32
                            / (cell.to - cell.from) as f32;
                        (cell.top + (cell.bottom - cell.top) * progress) * h
                    };
                    let day = first.day;
                    let top = y(first, from);
                    let bottom = y(last, to);
                    let rect = Bounds::new(
                        point(
                            bounds.origin.x + px(day as f32 * w),
                            bounds.origin.y + px(top),
                        ),
                        size(px(w), px((bottom - top).max(2.))),
                    );
                    window.paint_quad(gpui_kit::outline(rect, accent, BorderStyle::Solid));
                }
            },
        )
        .size_full();
        let hours = div()
            .absolute()
            .left_0()
            .top_0()
            .w(px(MAP_GUTTER - 4.))
            .h(px(MAP_HEIGHT))
            .children([0, 6, 12, 18, 24].map(|hour| {
                div()
                    .absolute()
                    .right_0()
                    .top(px(hour as f32 / 24. * MAP_HEIGHT - 7.))
                    .text_size(theme::font(10.5))
                    .text_color(p.faint)
                    .child(format!("{hour:02}:00"))
            }));
        let labels = starts.iter().enumerate().filter_map(|(day, start)| {
            let last = day + 1 == starts.len();
            if !last && (starts.len() - 1 - day) % 7 != 0 {
                return None;
            }
            let text = if last {
                label("history.picker.today")
            } else {
                month_day(*start)
            };
            let start = *start;
            Some(
                div()
                    .id(("history-map-day", day))
                    .absolute()
                    .top(px(MAP_HEIGHT + 3.))
                    .left(relative((day as f32 + 0.5) / days.max(1) as f32))
                    .ml(px(-22.))
                    .w(px(44.))
                    .text_center()
                    .text_size(theme::font(10.5))
                    .text_color(if last { p.accent } else { p.faint })
                    .cursor_pointer()
                    .child(text)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        let end = date_of(start)
                            .and_then(|d| d.next_day())
                            .map_or(start + DAY, midnight);
                        this.history_picker_set(start, end, window, cx);
                    })),
            )
        });
        let at = |this: &Self, position: Point<Pixels>| -> Option<usize> {
            let picker = this.perf.history.picker.as_ref()?;
            let bounds = picker.map.get();
            let derived = &picker.derived.as_ref()?.1;
            let days = derived.starts.len();
            if days == 0 || !bounds.contains(&position) {
                return None;
            }
            let x = f32::from(position.x - bounds.origin.x) / f32::from(bounds.size.width);
            let y = f32::from(position.y - bounds.origin.y) / f32::from(bounds.size.height);
            let day = ((x * days as f32) as usize).min(days - 1);
            heat_hit(&derived.cells, day, y * 24.)
        };
        // Days run left to right in any interface, as the time axis does.
        let map = div()
            .relative()
            .h(px(MAP_HEIGHT + MAP_FOOT))
            .child(hours)
            .child(
                div()
                    .id("history-map")
                    .absolute()
                    .left(px(MAP_GUTTER))
                    .right_0()
                    .top_0()
                    .h(px(MAP_HEIGHT))
                    .cursor_pointer()
                    .child(canvas)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                            if let Some(cell) = at(this, event.position)
                                && let Some(picker) = &mut this.perf.history.picker
                            {
                                picker.drag = Some((cell, cell));
                                cx.notify();
                            }
                        }),
                    )
                    .on_mouse_move(cx.listener(move |this, event: &MouseMoveEvent, _, cx| {
                        let cell = at(this, event.position);
                        let Some(picker) = &mut this.perf.history.picker else {
                            return;
                        };
                        let mut changed = picker.hover != cell;
                        picker.hover = cell;
                        if let (Some((first, last)), Some(cell)) = (picker.drag, cell)
                            && last != cell
                        {
                            picker.drag = Some((first, cell));
                            changed = true;
                        }
                        if changed {
                            cx.notify();
                        }
                    }))
                    .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                        if !*hovered && let Some(picker) = &mut this.perf.history.picker {
                            picker.hover = None;
                            cx.notify();
                        }
                    }))
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(|this, _, window, cx| {
                            let Some(picker) = &mut this.perf.history.picker else {
                                return;
                            };
                            let Some((a, b)) = picker.drag.take() else {
                                return;
                            };
                            if let Some((from, to)) = picker
                                .derived
                                .as_ref()
                                .and_then(|(_, d)| heat_range(&d.cells, a, b))
                            {
                                this.history_picker_set(from, to, window, cx);
                            }
                        }),
                    ),
            )
            .child(
                div()
                    .absolute()
                    .left(px(MAP_GUTTER))
                    .right_0()
                    .top_0()
                    .h(px(MAP_HEIGHT + MAP_FOOT))
                    .children(labels),
            );
        physical(map).into_any_element()
    }

    /// The events on the days picked, newest first, by kind.
    fn history_events_list(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.nav.palette;
        let Some(picker) = &self.perf.history.picker else {
            return div().into_any_element();
        };
        let filter = picker.filter;
        let day = date_of(picker.from).map_or(picker.from, midnight);
        let end = picker.to.max(day + DAY);
        let answer = self.held.history_events.get();
        let shown = answer
            .map_or(&[][..], |answer| &answer.events)
            .iter()
            .filter(|event| {
                let (a, b) = event_span(event);
                b > day && a < end && (filter == "all" || event_kind(event) == filter)
            })
            .take(EVENTS_SHOWN)
            .collect::<Vec<_>>();
        let chips = div().flex().flex_wrap().gap(px(4.)).children(
            FILTERS
                .iter()
                .filter(|&&key| key != "npu" || self.history_has_npu() || filter == "npu")
                .map(|key| {
                    let on = filter == *key;
                    div()
                        .id(SharedString::from(format!("history-filter-{key}")))
                        .h(px(22.))
                        .px(px(8.))
                        .flex()
                        .items_center()
                        .rounded_full()
                        .border_1()
                        .border_color(if on {
                            gpui_kit::gpui::transparent_black()
                        } else {
                            p.stroke
                        })
                        .when(on, |d| d.bg(p.accent).text_color(p.on_accent))
                        .when(!on, |d| {
                            d.text_color(p.muted).hover(move |s| s.bg(p.hover_strong))
                        })
                        .text_size(theme::font(12.))
                        .cursor_pointer()
                        .child(label(&format!("history.picker.filter.{key}")))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(picker) = &mut this.perf.history.picker {
                                picker.filter = key;
                            }
                            cx.notify();
                        }))
                }),
        );
        let rows = shown.iter().enumerate().map(|(index, event)| {
            let kind = event_kind(event);
            let (from, to) = event_span(event);
            let (glyph, color, name) = match event {
                HistoryEvent::Gap { gap, .. } => {
                    let reason = GapReason::parse(gap.reason);
                    let glyph = match reason {
                        GapReason::Sleep => "MoonIcon",
                        GapReason::Shutdown => "PowerIcon",
                        GapReason::Off => "EyeOffIcon",
                        _ => "SquareDashedIcon",
                    };
                    (glyph, p.faint, label(reason.key()))
                }
                HistoryEvent::Resource { kind: resource, .. } => {
                    let (glyph, color) = match resource {
                        ResourceKind::Temp => ("ThermometerIcon", p.temperature),
                        ResourceKind::Mem => ("MemoryIcon", p.memory),
                        ResourceKind::Gpu => ("GpuIcon", p.gpu),
                        ResourceKind::Npu => ("CpuIcon", p.npu),
                        ResourceKind::Net => ("DownloadIcon", p.network),
                        ResourceKind::Disk => ("DiskIcon", p.io),
                        ResourceKind::Cpu => ("CpuIcon", p.cpu),
                    };
                    (glyph, color, label(&format!("history.picker.event.{kind}")))
                }
            };
            let mut detail = times_span(clock(from, false), clock(to, false));
            if !same_day(from, to - 1) {
                detail = range_label(from, to, false);
            }
            if let HistoryEvent::Resource { peak, top, .. } = event {
                if peak.is_finite() {
                    detail = tr!(
                        "history.picker.eventPeak",
                        time = detail,
                        peak = heat_text(event_heat(kind), *peak)
                    );
                }
                if let Some(top) = top {
                    detail = format!("{detail} · {}", top.name);
                }
            }
            div()
                .id(("history-event", index))
                .relative()
                .flex()
                .gap(px(8.))
                .px(px(8.))
                .py(px(6.))
                .rounded(px(6.))
                .cursor_pointer()
                .hover(move |s| s.bg(p.hover))
                .child(
                    div()
                        .flex_shrink_0()
                        .size(px(24.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(6.))
                        .bg(color.opacity(0.16))
                        .child(icon(glyph, color).size(px(14.))),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_size(theme::font(12.5))
                                        .child(name),
                                )
                                .child(
                                    div()
                                        .flex_shrink_0()
                                        .text_size(theme::font(11.5))
                                        .text_color(p.faint)
                                        .child(units::duration_label(to - from)),
                                ),
                        )
                        .child(
                            // Wrapped rather than cut: the busiest process ends it.
                            div()
                                .text_size(theme::font(11.5))
                                .text_color(p.muted)
                                .child(detail),
                        ),
                )
                .when(self.options.test && index == 0, |row| {
                    row.child(crate::frontend::layout::anchor_probe(
                        "history-event-first",
                        self.nav.anchors.clone(),
                    ))
                })
                .on_click(cx.listener(move |this, _, window, cx| {
                    let pad = (MINUTE * 10).max((to - from) * 3 / 2);
                    this.history_picker_set(from - pad, to + pad, window, cx);
                }))
        });
        let count = tr!(
            "history.picker.eventsCount",
            range = days_label(day, end),
            count = shown.len()
        );
        div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .h(px(26.))
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(label("history.picker.eventsTitle")),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(theme::font(11.5))
                            .text_color(p.faint)
                            .child(count),
                    ),
            )
            .child(chips)
            .child(
                div()
                    .id("history-events")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .children(rows)
                    .when(shown.is_empty(), |d| {
                        d.child(
                            div()
                                .pt(px(8.))
                                .text_size(theme::font(12.))
                                .text_color(p.faint)
                                .child(label(if answer.is_some() {
                                    "history.picker.noEvents"
                                } else {
                                    "history.picker.eventsLoading"
                                })),
                        )
                    }),
            )
            .into_any_element()
    }
}

/// Whole days as dates (one day, or the first and last), else the times.
fn days_label(from: i64, to: i64) -> String {
    let whole = date_of(from).map(midnight) == Some(from) && date_of(to).map(midnight) == Some(to);
    if !whole {
        return range_label(from, to, false);
    }
    match date_of(to - 1).map(midnight) {
        Some(last) if last > from => dates_span(month_day(from), month_day(last)),
        _ => month_day(from),
    }
}

/// What an event is filtered and named by: its resource, or `gap`.
fn event_kind(event: &HistoryEvent) -> &'static str {
    match event {
        HistoryEvent::Resource { kind, .. } => match kind {
            ResourceKind::Cpu => "cpu",
            ResourceKind::Temp => "temp",
            ResourceKind::Mem => "mem",
            ResourceKind::Gpu => "gpu",
            ResourceKind::Npu => "npu",
            ResourceKind::Net => "net",
            ResourceKind::Disk => "disk",
        },
        HistoryEvent::Gap { .. } => "gap",
    }
}

/// When an event began and ended.
fn event_span(event: &HistoryEvent) -> (i64, i64) {
    match event {
        HistoryEvent::Resource { from, to, .. } => (*from, *to),
        HistoryEvent::Gap { gap, .. } => (gap.from, gap.to),
    }
}

/// The map's reading for an event kind.
fn event_heat(kind: &str) -> &'static str {
    match kind {
        "temp" => "temp",
        "mem" => "mem",
        "gpu" => "gpu",
        "npu" => "npu",
        "net" | "disk" => "net",
        _ => "cpu",
    }
}

/// A value on the map or of an event, in its unit.
fn heat_text(heat: &str, value: f64) -> String {
    match heat {
        "temp" => format!("{value:.0}°C"),
        "net" => theme::bytes(value, true),
        _ => format!("{value:.0}%"),
    }
}

#[cfg(test)]
mod tests {
    use super::{
        CELL_W, DIALOG_MARGIN, HOUR, MAIN_PAD, MonthFit, STACKED_MARGIN, day_hours, format_local,
        heat_hit, heat_range, parse_local, parse_local_with, shift_month,
    };

    #[test]
    fn seven_days_fit_the_actual_panel_in_device_pixels() {
        let narrow = MonthFit::of(457. / 2.625, true, 2.625);
        assert!(7. * (narrow.cell * 2.625).round() <= 329.);
        let full = MonthFit::of(384. / 1.25 - 2. * DIALOG_MARGIN, true, 1.5625);
        assert_eq!(
            7. * (full.cell * 1.5625).round(),
            (7. * full.cell * 1.5625).round()
        );
    }

    #[test]
    fn a_month_narrows_only_where_its_whole_days_do_not_fit() {
        // The dialog in a window this wide, its columns one under another.
        let dialog = |viewport: f32| viewport - 2. * DIALOG_MARGIN;
        for scale in [1., 1.25, 1.5] {
            for viewport in [309., 384.] {
                let fit = MonthFit::of(dialog(viewport), true, scale);
                assert_eq!(fit.pad, MAIN_PAD);
                assert!((fit.cell - CELL_W).abs() <= 1. / scale);
            }
        }
        // The smallest window zoomed in to 125% and 150%, on displays at
        // 100% to 200%: seven equal columns of whole device pixels within
        // the panel.
        for display in [1., 1.25, 1.5, 1.75, 2.] {
            for zoom in [1.25, 1.5] {
                let (width, scale) = (dialog(309. / zoom), display * zoom);
                let fit = MonthFit::of(width, true, scale);
                let device = fit.cell * scale;
                assert!(fit.cell <= CELL_W && (device - device.round()).abs() < 1e-3);
                let snap = |v| gpui_kit::gpui::round_to_device_pixel(v, scale);
                assert!(
                    7. * device.round()
                        <= snap(width)
                            - 4. * snap(1.)
                            - 2. * (snap(STACKED_MARGIN) + snap(fit.pad))
                );
            }
        }
        // Side by side, the dialog is wide enough for whole days.
        let fit = MonthFit::of(400., false, 1.25);
        assert_eq!((fit.cell, fit.pad), (CELL_W, MAIN_PAD));
    }

    #[test]
    fn heatmap_hours_share_reading_paint_and_hit_boundaries() {
        for count in [23, 24, 25] {
            let start = 8 * HOUR;
            let end = start + count * HOUR;
            let cells = day_hours(0, start, end, |ts| {
                let i = (ts - start) / HOUR;
                (
                    (match count {
                        23 if i >= 2 => i + 1,
                        25 if i >= 2 => i - 1,
                        _ => i,
                    }) as u8,
                    0,
                )
            });
            assert_eq!(cells.len(), count as usize);
            for (i, cell) in cells.iter().enumerate() {
                let ts = cell.from + HOUR / 2;
                assert_eq!(cells.partition_point(|c| c.to <= ts), i);
                assert_eq!(heat_hit(&cells, 0, (cell.top + cell.bottom) / 2.), Some(i));
                assert_eq!(heat_range(&cells, i, i), Some((cell.from, cell.to)));
            }
            assert_eq!(cells.last().unwrap().top, 23.);
            assert_eq!(heat_range(&cells, cells.len() - 1, 0), Some((start, end)));
            if count == 23 {
                assert_eq!(heat_hit(&cells, 0, 2.5), None);
            }
            if count == 25 {
                assert_eq!(heat_hit(&cells, 0, 1.25), Some(1));
                assert_eq!(heat_hit(&cells, 0, 1.75), Some(2));
            }
        }
    }

    #[test]
    fn heatmap_begins_at_the_first_instant_when_midnight_skips_or_repeats() {
        let date = time::Date::from_calendar_date(2026, time::Month::March, 8).unwrap();
        let switch = date.midnight().assume_utc().unix_timestamp() * 1000;
        for (before, after, expected_hours, first_hour) in [(0, 1, 23, 1), (1, 0, 25, 0)] {
            let clock = |ts: i64| {
                let offset =
                    time::UtcOffset::from_hms(if ts < switch { before } else { after }, 0, 0)
                        .ok()?;
                Some(
                    time::OffsetDateTime::from_unix_timestamp(ts.div_euclid(1000))
                        .ok()?
                        .to_offset(offset),
                )
            };
            let start = super::moment_with(date.midnight(), clock);
            let end = super::moment_with(date.next_day().unwrap().midnight(), clock);
            assert_eq!(
                clock(start - 1).unwrap().date(),
                date.previous_day().unwrap()
            );
            assert_eq!(clock(start).unwrap().date(), date);
            assert_eq!(clock(start).unwrap().hour(), first_hour);
            let cells = day_hours(0, start, end, |ts| {
                let t = clock(ts).unwrap();
                (t.hour(), t.minute())
            });
            assert_eq!(cells.len(), expected_hours);
            assert_eq!(heat_range(&cells, 0, cells.len() - 1), Some((start, end)));
            if expected_hours == 23 {
                assert_eq!(heat_hit(&cells, 0, 0.5), None);
            } else {
                assert_eq!(heat_hit(&cells, 0, 0.75), Some(1));
            }
        }
    }

    #[test]
    fn months_shift_across_years() {
        assert_eq!(shift_month((2026, 1), -1), (2025, 12));
        assert_eq!(shift_month((2026, 12), 1), (2027, 1));
        assert_eq!(shift_month((2026, 11), 0), (2026, 11));
    }

    #[test]
    fn typed_times_read_back_as_written() {
        let ts = parse_local("2026/11/19 16:40").unwrap();
        assert_eq!(format_local(ts), "2026/11/19 16:40");
        assert_eq!(parse_local("2026-11-19 16:40"), Some(ts));
        assert!(parse_local("2026/11/19").is_some());
        assert_eq!(parse_local("2026/13/01 00:00"), None);
        assert_eq!(parse_local("2026/11/19 25:00"), None);
        assert_eq!(parse_local("tomorrow"), None);
        assert_eq!(parse_local("2026/11/19 24:01"), None);
        assert_eq!(parse_local("2026/11/19 24:00"), parse_local("2026/11/20"));
    }

    /// US Pacific time in 2026: an hour is skipped on 8 March at 2:00 and
    /// repeated on 1 November at 1:00.
    #[test]
    fn typed_times_are_what_the_clock_shows_on_days_when_it_changes() {
        const SPRING: i64 = 1_772_964_000_000;
        const AUTUMN: i64 = 1_793_523_600_000;
        let clock = |ts: i64| {
            let offset = if (SPRING..AUTUMN).contains(&ts) {
                -7
            } else {
                -8
            };
            Some(
                time::OffsetDateTime::from_unix_timestamp(ts.div_euclid(1000))
                    .ok()?
                    .to_offset(time::UtcOffset::from_hms(offset, 0, 0).ok()?),
            )
        };
        let typed = |text: &str| parse_local_with(text, clock).unwrap();
        let hour = |ts: i64| clock(ts).map(|t| (t.day(), t.hour(), t.minute())).unwrap();
        assert_eq!((hour(SPRING - 1), hour(SPRING)), ((8, 1, 59), (8, 3, 0)));
        assert_eq!((hour(AUTUMN - 1), hour(AUTUMN)), ((1, 1, 59), (1, 1, 0)));

        // Before and after the change on both days.
        for (text, shown) in [
            ("2026/03/08 00:00", (8, 0, 0)),
            ("2026/03/08 01:59", (8, 1, 59)),
            ("2026/03/08 03:00", (8, 3, 0)),
            ("2026/03/08 15:40", (8, 15, 40)),
            ("2026/03/08 24:00", (9, 0, 0)),
            ("2026/11/01 00:59", (1, 0, 59)),
            ("2026/11/01 02:00", (1, 2, 0)),
            ("2026/11/01 15:40", (1, 15, 40)),
            ("2026/11/01 24:00", (2, 0, 0)),
        ] {
            assert_eq!(hour(typed(text)), shown, "{text}");
        }
        assert_eq!(typed("2026/03/09") - typed("2026/03/08"), 23 * HOUR);
        assert_eq!(typed("2026/11/02") - typed("2026/11/01"), 25 * HOUR);
        // A time the clock skips is the moment it went forward.
        assert_eq!(typed("2026/03/08 02:00"), SPRING);
        assert_eq!(typed("2026/03/08 02:30"), SPRING);
        // Of a time it shows twice, the first is meant.
        assert_eq!(typed("2026/11/01 01:00"), AUTUMN - HOUR);
        assert_eq!(typed("2026/11/01 01:30"), AUTUMN - HOUR / 2);
    }
}

#[cfg(test)]
mod fuzz {
    use super::{date_of, day_start, format_local, month_days, parse_local, shift_month};

    /// What is typed into the picker's boxes, and any time a record holds.
    #[test]
    fn fuzz_history_times() {
        argus_fuzz::Fuzz::new(
            "host-history-times",
            [
                "2026/11/19 16:40",
                "9999/12/31 23:59",
                "0/1/1 0:0",
                "9999-12-31 24:00",
                "1601.01.01",
            ],
        )
        .words(&["9999", "12", "31", "24:00", "/", " ", "0", "4294967296"])
        .longest(64)
        .run(|input| {
            let text = String::from_utf8_lossy(input);
            if let Some(ts) = parse_local(&text) {
                std::hint::black_box(day_start(ts));
                let shown = format_local(ts);
                if ts % 60_000 == 0 && !shown.is_empty() {
                    assert_eq!(parse_local(&shown).map(format_local), Some(shown));
                }
                if let Some(date) = date_of(ts) {
                    let mut month = (date.year(), u8::from(date.month()));
                    for by in [1, 1, -1, -12, 14] {
                        month = shift_month(month, by);
                        std::hint::black_box(month_days(month.0, month.1));
                    }
                }
            }
            let mut s = argus_fuzz::Source::new(input);
            std::hint::black_box(format_local(s.i64()));
        });
    }
}
