//! History: what the machine and its busiest processes did. Lanes of readings
//! over a window that follows the newest readings or holds still, a navigator
//! over the whole range, and the processes of a moment or of a range.
//!
//! Points come in buckets aligned to absolute time (`series`): following the
//! clock, only the newest buckets are asked again, once a second up to six
//! hours on screen and once a minute beyond.
use super::*;

mod axes;
mod bar;
mod chooser;
mod lanes;
mod marks;
mod navigator;
mod picker;
mod readings;
mod series;
mod settings;
mod state;
mod table;
mod tip;
mod transition;

use crate::frontend::held::Heard;
use crate::frontend::motion;
// Not exported with the configuration (`transfer`): it names the programs run.
use argus_app::settings::transfer::HISTORY_KINDS;
use argus_core::watch::WatchState;
use readings::Reading;
use series::{FRAME, HOUR, MINUTE, Points, SECOND};
pub(in crate::frontend) use state::{HistoryState, Source};
use state::{Range, TableMode, Trends};

/// Commands from the page's menus and buttons.
#[derive(Clone, Debug)]
pub(in crate::frontend) enum Command {
    /// Shows a reading in the active lane.
    Show(String),
    /// A new lane, last, showing a reading.
    AddLane(String),
    /// Another reading for a lane.
    Reading(u64, String),
    /// A second reading on a lane's right axis, or none.
    Overlay(u64, Option<String>),
    RemoveLane(u64),
    /// A range by its preference id (`5m` … `30d`, `all`).
    Range(&'static str),
    Latest,
    Pause,
    ClearCursor,
    ZoomSelection,
    /// Shows or hides the band from lowest to highest.
    Band,
    /// The table lists a moment (false) or a range (true).
    Mode(bool),
    /// Shows or hides a table column.
    Column(&'static str),
    /// Shows or hides the table's trend column.
    Trend,
    /// The table's columns as they first were.
    ResetColumns,
    /// Lays a process's own curve over the lanes, or takes it off.
    Curve(Option<String>),
    /// Opens the history settings.
    Settings,
    /// Opens the range picker.
    Picker,
}

/// Old frames have no creation time: a matching PID and name cannot establish
/// identity, even if the live process is older than the frame. A process may
/// start inside the five-second frame, but never after it.
pub(super) fn recorded_target(
    row: &Value,
    frame: Option<i64>,
    live: &[argus_core::ProcessRow],
) -> Option<Value> {
    let created = row["createTime"].as_i64().filter(|time| *time > 0)?;
    let end = frame?.checked_add(argus_core::history::FRAME_MS)?;
    if created >= end {
        return None;
    }
    let pid = row["pid"].as_u64().and_then(|v| u32::try_from(v).ok())?;
    let name = text(row, "name");
    live.iter()
        .find(|process| {
            process.pid == pid && process.create_time.0 == created && process.name.as_ref() == name
        })
        .map(|process| {
            json!({"pid": process.pid, "createTime": created,
            "name": process.name.as_ref(), "historyFrame": frame})
        })
}

/// An observation's records (`WatchPoint`s) as `watch_points` answers them
/// at one-second buckets: each with readings as one sample. For fixtures,
/// whose observation is made up and never asked.
fn watch_fixture_points(points: &[argus_core::watch::WatchPoint]) -> Points {
    use argus_core::watch::SeriesQuery;
    let first = points.first().map_or(0, |p| p.ts);
    let last = points.last().map_or(first, |p| p.ts);
    let query = SeriesQuery {
        pid: 0,
        create_time: argus_core::ProcessBirthMs::KERNEL_BOOT,
        from: first,
        to: last,
        bucket: SECOND,
        origin: 0,
        keys: [
            "memory",
            "commit",
            "workingSet",
            "cpu",
            "gpu",
            "npu",
            "gpuMemory",
            "diskRead",
            "diskWrite",
            "ioRead",
            "ioWrite",
            "netReceived",
            "netSent",
            "threads",
            "handles",
        ]
        .map(str::to_owned)
        .to_vec(),
    };
    Points::from_series(
        query.recorded(points),
        first - series::DAY,
        last,
        SECOND,
        0,
        query.keys,
    )
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}
/// The time it is, to a fraction of a millisecond.
fn precise_now_ms() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs_f64()
        * 1000.
}
fn local(ts: i64) -> Option<time::OffsetDateTime> {
    time::OffsetDateTime::from_unix_timestamp(ts.div_euclid(1000))
        .ok()
        .and_then(crate::regional::local_time)
}
/// The local midnight starting the day of `ts`: buckets are counted from it, so
/// that six-hour buckets start at 0, 6, 12 and 18 o'clock.
fn local_midnight(ts: i64) -> i64 {
    local(ts)
        .map(|t| t.replace_time(time::Time::MIDNIGHT))
        .map(|t| t.unix_timestamp() * 1000)
        .unwrap_or(ts - ts.rem_euclid(series::DAY))
}
fn month_day(ts: i64) -> String {
    local(ts).map_or_else(|| label("format.missing"), month_day_of)
}
/// `month_day` of a local time.
fn month_day_of(t: time::OffsetDateTime) -> String {
    // The month as the locale names it: a number in Chinese, an abbreviation in English.
    let names = label("format.monthNames");
    let month = names
        .split_whitespace()
        .nth(usize::from(u8::from(t.month())) - 1)
        .map(String::from)
        .unwrap_or_else(|| u8::from(t.month()).to_string());
    tr!("format.monthDay", month = month, day = t.day())
}
fn clock(ts: i64, seconds: bool) -> String {
    local(ts).map_or_else(|| label("format.missing"), |t| clock_of(t, seconds))
}
/// `clock` of a local time.
fn clock_of(t: time::OffsetDateTime, seconds: bool) -> String {
    if seconds {
        format!("{:02}:{:02}:{:02}", t.hour(), t.minute(), t.second())
    } else {
        format!("{:02}:{:02}", t.hour(), t.minute())
    }
}
fn same_day(a: i64, b: i64) -> bool {
    local(a).map(|t| t.date()) == local(b).map(|t| t.date())
}
/// A time with its UTC offset, for a range across a change of the local
/// offset (daylight saving time), where an hour can repeat.
fn with_offset(text: String, ts: i64, needed: bool) -> String {
    match local(ts) {
        Some(time) if needed => offset_text(text, time.offset()),
        _ => text,
    }
}
/// A time followed by its UTC offset.
fn offset_text(text: String, offset: time::UtcOffset) -> String {
    tr!(
        "history.withOffset",
        time = text,
        offset = crate::regional::offset_label(offset)
    )
}
/// A date and a time of day, joined as the language writes them.
fn date_time(date: String, time: String) -> String {
    tr!("format.dateTime", date = date, time = time)
}
/// Two times of one day as a span, with the language's connector.
fn times_span(from: String, to: String) -> String {
    tr!("format.range.times", from = from, to = to)
}
/// A span whose ends carry their own dates (two moments or two days),
/// with the language's connector.
fn dates_span(from: String, to: String) -> String {
    tr!("format.range.dates", from = from, to = to)
}
/// A moment with its date: records span days, so even today's carry it.
fn moment_label(ts: i64, seconds: bool) -> String {
    date_time(month_day(ts), clock(ts, seconds))
}
/// A span of time between two moments, the date said once when they share it.
fn range_label(from: i64, to: i64, seconds: bool) -> String {
    span_label(from, to, seconds).0
}
/// `range_label`, and whether its ends carry their UTC offsets (`local_span`).
fn span_label(from: i64, to: i64, seconds: bool) -> (String, bool) {
    match (local(from), local(to)) {
        (Some(start), Some(end)) => local_span(start, end, seconds),
        _ => (label("format.missing"), false),
    }
}
/// A span between two local times, the date said once when they share it,
/// and whether its ends carry their UTC offsets. Across a change of the
/// offset (daylight saving time) an hour repeats, and the clock alone can
/// show the end before the start: there each end carries its own, as the
/// calendar's hours do (`picker`).
fn local_span(
    start: time::OffsetDateTime,
    end: time::OffsetDateTime,
    seconds: bool,
) -> (String, bool) {
    let moment = |t| date_time(month_day_of(t), clock_of(t, seconds));
    let one_day = start.date() == end.date();
    let (from, to) = (
        moment(start),
        if one_day {
            clock_of(end, seconds)
        } else {
            moment(end)
        },
    );
    let split = start.offset() != end.offset();
    let (from, to) = if split {
        (
            offset_text(from, start.offset()),
            offset_text(to, end.offset()),
        )
    } else {
        (from, to)
    };
    let text = if one_day {
        times_span(from, to)
    } else {
        dates_span(from, to)
    };
    (text, split)
}
/// A clock tick: the date at midnight or for whole days, else the time.
fn tick_label(ts: i64, step: i64) -> String {
    match local(ts) {
        Some(t) if step >= series::DAY || (t.hour() == 0 && t.minute() == 0 && t.second() == 0) => {
            month_day(ts)
        }
        _ => clock(ts, step < MINUTE),
    }
}
/// A navigator end: the date for long ranges, the time today, both otherwise.
fn edge_label(ts: i64, span: i64, now: i64) -> String {
    if span > 2 * series::DAY {
        month_day(ts)
    } else if same_day(ts, now) {
        clock(ts, span <= 15 * MINUTE)
    } else {
        moment_label(ts, false)
    }
}

/// Points in a process's curve laid over the lanes.
const CURVE_POINTS: usize = 160;
/// The widest window that glides with the clock: wider ones move less than
/// a pixel a second.
const FLOW_SPAN: i64 = 15 * MINUTE;

fn range_points(cache: &Answer) -> usize {
    if matches!(cache, Answer::HistoryCurve(_)) {
        CURVE_POINTS
    } else {
        table::TREND_POINTS
    }
}

impl HistoryState {
    fn frame_request(&mut self, ts: i64) -> Option<crate::app_command::AppCommand> {
        (self.frame_at.replace(ts) != Some(ts))
            .then_some(crate::app_command::AppCommand::HistoryFrame { ts })
    }

    fn range_request(
        &mut self,
        cache: &Answer,
        range: (i64, i64),
        trend: &'static str,
        moving: bool,
        in_flight: bool,
        now: Instant,
    ) -> Option<crate::app_command::AppCommand> {
        let (from, to) = range;
        let points = range_points(cache);
        let following = moving.then(|| self.follow_starts(to).0);
        let refresh = refresh_every(to - from).max(Duration::from_secs(10));
        if let Some(asked) = self.ranges_asked.get(cache) {
            let same_window = asked.following == following && (moving || asked.range == range);
            let due = now.duration_since(asked.at) >= refresh;
            // A slow periodic read still serves the following window. Only an actual
            // change of selection, zoom or trend should supersede it while it runs.
            if same_window && asked.trend == trend && (!moving || !due || in_flight) {
                return None;
            }
        }
        // Reuse only a completed live answer, with its original timestamp.
        // The marker for a pending read may already name a newer window.
        if moving
            && !in_flight
            && *cache == Answer::HistoryTrends
            && let Some((asked, _)) = &self.previous_trends
            && asked.following == following
            && asked.trend == trend
            && now.duration_since(asked.at) < refresh
        {
            self.ranges_asked.insert(cache.clone(), *asked);
            std::mem::swap(&mut self.trends, &mut self.previous_trends);
            return None;
        }
        self.ranges_asked.insert(
            cache.clone(),
            state::RangeAsked {
                range,
                trend,
                following,
                at: now,
            },
        );
        Some(crate::app_command::AppCommand::HistoryTable {
            from,
            to,
            trend: trend.to_owned(),
            points,
        })
    }

    /// A newer read can share the answer key of the one that just finished.
    /// Forget that request marker so the table immediately asks for its current values.
    fn retry_table_read(
        &mut self,
        pending: &crate::app_command::PendingCommand,
        cache: Option<&Answer>,
    ) -> bool {
        use crate::app_command::PendingCommand;
        match (pending, cache) {
            (PendingCommand::HistoryFrame { ts }, Some(Answer::HistoryFrame))
                if self.frame_at != Some(*ts) =>
            {
                self.frame_at = None;
                true
            }
            (
                PendingCommand::HistoryTable { from, to, trend },
                Some(
                    cache
                    @ (Answer::HistoryTable | Answer::HistoryTrends | Answer::HistoryCurve(_)),
                ),
            ) => {
                // The answer key fixes the point count (range_points).
                if self
                    .ranges_asked
                    .get(cache)
                    .is_some_and(|wanted| wanted.range == (*from, *to) && wanted.trend == trend)
                {
                    return false;
                }
                self.ranges_asked.remove(cache);
                true
            }
            _ => false,
        }
    }
}
/// How often the newest readings are asked for while following: at every
/// sample up to six hours on screen (at most four times a second), every
/// minute beyond. A pace of exactly one sample skipped every sample that came
/// a little early, and the curve then waited two seconds for its readings.
fn refresh_every(span: i64) -> Duration {
    if span > 6 * HOUR {
        Duration::from_secs(60)
    } else {
        Duration::from_millis(250)
    }
}

impl Desktop {
    /// The time it is: wall time, or the sample's in a fixture run.
    fn history_now(&self) -> i64 {
        if self.options.fixture.is_some() {
            self.snapshot
                .as_ref()
                .map(|s| s.timestamp)
                .unwrap_or_else(now_ms)
        } else {
            now_ms()
        }
    }

    /// What the window follows: the newest reading, while readings come in;
    /// else the present, less a second, in whole seconds. To the millisecond,
    /// the curves ended somewhere else in every draw, and each texture that
    /// landed was drawn again at once.
    fn history_clock(&self) -> i64 {
        let now = self.history_now();
        // An observed run that ended holds still at its last record's end.
        if let Some(run) = self.perf.history.run.filter(|run| !run.live) {
            return run.last;
        }
        match self.perf.history.points.as_deref().and_then(Points::newest) {
            Some(newest) if newest <= now + SECOND && now - newest < 10 * SECOND => newest,
            _ => (now - SECOND).div_euclid(SECOND) * SECOND,
        }
    }

    /// How far behind the present a gliding window ends: as far as the live
    /// charts' (two sampling intervals and a quarter of a second). A reading
    /// is on screen a sample, a query and a raster after it was taken; a
    /// window a second behind reached the newest one before the next was in,
    /// and the curve's end left the edge until it came.
    fn history_lag(&self) -> i64 {
        let config = motion::config();
        (self.interval as f64 * config["chartLagIntervals"].as_f64().unwrap_or(2.)
            + config["chartLagSlackMs"].as_f64().unwrap_or(250.))
        .round() as i64
    }

    /// Whether the range on screen spans a change of the local offset: times
    /// then carry their offset.
    fn history_offsets_differ(&self) -> bool {
        let (from, to) = self.perf.history.extent;
        local(from).map(|t| t.offset()) != local(to).map(|t| t.offset())
    }

    fn history_motion(&self, cx: &App) -> bool {
        !cx.reduce_motion()
    }

    /// Whether what a lane draws eases to what its readings change: its axes,
    /// its overlay and its newest bucket. Not while the page slides in, nor
    /// before the readings asked for then are drawn
    /// (`HistoryState::arriving`): easing there drew the curves' textures
    /// anew in every frame of the slide.
    fn history_lane_motion(&self, cx: &App) -> bool {
        self.history_motion(cx) && !self.perf.history.arriving && !self.page_entering(cx)
    }

    fn history_source_live(&self) -> bool {
        self.perf.history.source == Source::System
            || self.perf.history.run.is_some_and(|run| run.live)
    }

    /// An observation holds each raw reading for its recorded span. Include
    /// the last step in the texture so the moving edge can reveal it before
    /// the next record arrives. A late or missing record leaves a gap beyond it.
    fn history_curve_end(&self, points: &Points) -> i64 {
        if self.perf.history.run.is_some_and(|run| run.live)
            && let Some(i) = points.ts.len().checked_sub(1)
            && points.single(i)
        {
            return points.ts[i].saturating_add(points.span[i]);
        }
        self.history_clock()
    }

    /// Whether the window glides with the clock: while it follows a short
    /// window (the newest readings move across it a pixel at a time), with
    /// motion on. Longer windows move a second or a minute at a time.
    fn history_flowing(&self, cx: &App) -> bool {
        self.perf.history.follow
            && self.history_source_live()
            && self.perf.history.span() <= FLOW_SPAN
            && self.history_motion(cx)
            && self.charts.clock.borrow().mode != crate::frontend::motion::Mode::Off
            && self.options.fixture.is_none()
    }

    /// The chart card, drawn on its own: while the window glides, this region
    /// is drawn alone, the page around it replaying, each time its labels and
    /// marks move a step (a quarter of a device pixel, more when the window
    /// moves fast), and in the fluid and balanced chart modes the curves'
    /// textures move with the clock on every frame in between, nothing drawn
    /// (`history_glide`); eased zooms and lanes draw the region every frame.
    pub(in crate::frontend) fn history_chart_region(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let motion = self.history_motion(cx);
        let now = Instant::now();
        let flowing = self.history_flowing(cx);
        // The window ends behind the present while it glides, so that the
        // newest reading is in before the edge reaches it (`history_lag`); the
        // curves keep the texture drawn for the readings' own window and move it.
        // The state keeps whole milliseconds; the window drawn ends at the
        // exact time, as the frames that only move the textures place them.
        // While the page slides in, the curves stand still on it
        // (`history_glide`): they are drawn where they are to be when the
        // slide ends, and glide on from there. Drawn for the present, they
        // then jumped by all the window had moved during the slide.
        let data = self.history_clock();
        let slide = self.entrance_left(cx);
        let precise = flowing
            .then(|| precise_now_ms() + slide.as_secs_f64() * 1000. - self.history_lag() as f64);
        let clock = precise.map_or(data, |end| end.floor() as i64);
        self.perf.history.anchor(clock);
        self.perf.history.flow_windows = None;
        let (_, easing) = self.perf.history.shown(now, motion);
        // The points an answer replaced are drawn with it only while the
        // window eases from them.
        if !easing && self.perf.history.held_since().is_none() {
            self.perf.history.previous = None;
        }
        let glide_end = precise.filter(|_| !easing && self.perf.history.held_since().is_none());
        // The first glide would bake ticks into a full-colour texture just
        // before another switch discards it. Keep drawing the moving marks
        // with the zoom path until the range has settled.
        self.perf.history.separate_ticks_until = self
            .perf
            .history
            .separate_ticks_until
            .filter(|until| glide_end.is_some() && now < *until);
        if let Some(end) = glide_end {
            self.perf.history.show_flow(end, data);
        }
        let lanes_moving = self.perf.history.step_lanes(now, motion);
        let toast = self
            .perf
            .history
            .toast
            .as_ref()
            .is_some_and(|(_, until)| *until > now);
        if !toast {
            self.perf.history.toast = None;
        }
        // A pointer resting over the lanes keeps its place while the window
        // moves under it: the time under it is read again with every draw, so
        // that the cursor, the readings and the tip follow the curves there.
        // (Read before the lanes record their places anew.)
        if self.perf.history.drag.is_none()
            && let Some(hover) = self.perf.history.hover
            && let Some(at) = self.history_time_at(hover.position.x, false)
            && at != hover.at
        {
            self.perf.history.hover = Some(state::Hover { at, ..hover });
            self.history_ask_tip(window, cx);
        }
        self.perf.history.glides.clear();
        let chart = self.history_chart(self.perf.history.shown_now(), window, cx);
        let glides = std::mem::take(&mut self.perf.history.glides);
        self.perf.history.gliding = None;
        // Drawn with all that was asked for on arrival: what changes from
        // now on eases.
        self.perf.history.arriving &=
            self.awaits(&Answer::HistoryPoints) || self.awaits(&Answer::HistoryChannels);
        if easing
            || self.perf.history.separate_ticks_until.is_some()
            || lanes_moving
            || toast
            || self.perf.history.axes_moving
            || self.perf.history.reveal_moving
            || self.perf.history.lanes_order.moving(now)
        {
            window.request_isolated_animation_frame();
        } else if let Some(end) = glide_end {
            // Device pixels the window moves in a millisecond.
            let width = self.history_plot_width(window) * window.scale_factor();
            let speed = width.max(1.) / self.perf.history.span() as f32;
            let mode = self.charts.clock.borrow().mode;
            if matches!(mode, motion::Mode::Fluid | motion::Mode::Balanced) {
                // Labels and marks move a quarter of a device pixel at a time
                // (glyphs are drawn at quarter pixels), in larger steps as the
                // window moves faster: about thirty a second, a pixel at most.
                let pixels = (speed * 1000. / 30.).clamp(0.25, 1.);
                let step = Duration::from_secs_f32((pixels / speed / 1000.).clamp(0.001, 1.));
                self.perf.history.gliding = Some(state::Gliding {
                    plots: glides,
                    drawn: now + slide,
                    end,
                    step,
                });
                self.schedule_history_glide(window, cx);
            } else {
                let pixel = Duration::from_secs_f32((1. / speed / 1000.).clamp(0.016, 1.));
                self.history_flow_later(slide + pixel, window, cx);
            }
        }
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(chart)
            .into_any_element()
    }

    /// Moves the curves with the clock on the next frame while they glide,
    /// and asks for the frame after: as the live charts' tick, while the
    /// window is shown and no dialog covers the page.
    pub(in crate::frontend) fn schedule_history_glide(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let shown = self.nav.page == Page::History
            && self.overlay.modal.is_none()
            && self.perf.history.gliding.is_some()
            && self.host.get_window("main").is_some_and(|w| {
                w.is_visible().unwrap_or(false) && !w.is_minimized().unwrap_or(false)
            });
        if self.perf.history_glide_queued || !shown {
            return;
        }
        let mode = self.charts.clock.borrow().mode;
        if !matches!(mode, motion::Mode::Fluid | motion::Mode::Balanced) {
            self.perf.history.gliding = None;
            self.perf.history.last_glide_at = None;
            return;
        }
        let refresh = motion::frame_period(motion::Mode::Fluid, window.refresh_interval(cx));
        let every = (motion::frame_period(mode, Some(refresh)).as_secs_f64()
            / refresh.as_secs_f64())
        .round()
        .clamp(1., 16.) as u8;
        let vblanks = if every > 1 {
            self.perf.history.last_glide_at.map_or(1, |last| {
                let target = refresh * u32::from(every);
                let remaining = target.saturating_sub(last.elapsed());
                ((remaining.as_secs_f64() / refresh.as_secs_f64())
                    .round()
                    .clamp(1., f64::from(every))) as u8
            })
        } else {
            1
        };
        self.perf.history_glide_queued = true;
        let owner = cx.entity().downgrade();
        window.on_next_frame_after_vblanks(vblanks, move |window, cx| {
            let _ = owner.update(cx, |this, cx| {
                this.perf.history_glide_queued = false;
                this.history_glide(window, cx);
                this.schedule_history_glide(window, cx);
            });
        });
    }

    /// One frame of the glide (every frame in the fluid mode, about 60 a
    /// second in the balanced one): the curves' textures move to the clock,
    /// nothing drawn. The card is drawn again once the window has moved a
    /// step since it was drawn (its labels, gaps and marks move then), or
    /// when a texture cannot move (the window drew since, or one is still on
    /// its way).
    fn history_glide(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.nav.page != Page::History || !self.history_flowing(cx) {
            self.perf.history.gliding = None;
            self.perf.history.last_glide_at = None;
            return;
        }
        // While the page slides in, the curves move with it as drawn: every
        // frame of the slide draws the window, and moving the textures would
        // draw the card again in each. They were drawn for the slide's end
        // (`history_chart_region`).
        if self.nav.page_enter_pending || self.page_entering(cx) {
            return;
        }
        if self.perf.history.gliding.is_none() {
            return;
        }
        let mode = self.charts.clock.borrow().mode;
        if !matches!(mode, motion::Mode::Fluid | motion::Mode::Balanced) {
            self.perf.history.gliding = None;
            self.perf.history.last_glide_at = None;
            return;
        }
        let refresh = motion::frame_period(motion::Mode::Fluid, window.refresh_interval(cx));
        let every = (motion::frame_period(mode, Some(refresh)).as_secs_f64()
            / refresh.as_secs_f64())
        .round()
        .clamp(1., 16.) as u32;
        if every > 1 {
            let now = Instant::now();
            let due = self.perf.history.last_glide_at.is_none_or(|last| {
                now.saturating_duration_since(last) + refresh / 2 >= refresh * every
            });
            if !due {
                return;
            }
            self.perf.history.last_glide_at = Some(now);
        } else {
            self.perf.history.last_glide_at = None;
        }
        let Some(gliding) = &mut self.perf.history.gliding else {
            return;
        };
        let moved = gliding.end_at(Instant::now()).is_some_and(|end| {
            gliding.plots.iter_mut().all(|glide| {
                glide.plot.start = glide.start.at(end);
                glide.plot.end = end;
                glide.plot.glide(glide.bounds.get(), end, window)
            })
        });
        if !moved {
            self.redraw_region_alone(regions::RegionKind::HistoryChart, window);
        }
    }

    /// The page's slide starts again after its first frame (`hold_entrance`)
    /// and so ends later than the card was drawn for: it is drawn again in
    /// the frame that follows, for the new end.
    pub(in crate::frontend) fn history_entrance_restarted(
        &self,
        window: &Window,
        cx: &Context<Self>,
    ) {
        if self.history_flowing(cx) && self.page_entering(cx) {
            self.redraw_region_alone(regions::RegionKind::HistoryChart, window);
        }
    }

    /// Draws the chart again once the window has moved a device pixel.
    fn history_flow_later(&mut self, delay: Duration, window: &mut Window, cx: &mut Context<Self>) {
        if self.perf.history_pixel_timer.is_some() {
            return;
        }
        self.perf.history_pixel_timer = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(delay).await;
            let _ = this.update_in(cx, |this, window, _| {
                this.perf.history_pixel_timer = None;
                if this.nav.page == Page::History {
                    this.redraw_region_alone(regions::RegionKind::HistoryChart, window);
                }
            });
        }));
    }

    /// Whether the window follows the newest readings (the live button says so).
    pub(in crate::frontend) fn history_follows(&self) -> bool {
        self.perf.history.follow
    }

    /// Whether the history page currently draws its process table search box.
    pub(in crate::frontend) fn history_has_search(&self) -> bool {
        self.perf.history.source == Source::System
    }

    /// Whether a history input stored in `overlay.inputs` is currently drawn.
    pub(in crate::frontend) fn history_input_drawn(&self, key: &str) -> bool {
        match key {
            "historyFrom" | "historyTo" => {
                self.overlay.modal.is_some() && self.perf.history.picker.is_some()
            }
            "historySearch" => self.nav.page == Page::History && self.history_has_search(),
            "historyReadingSearch" => {
                self.nav.page == Page::History && self.perf.history.chooser.is_some()
            }
            _ => false,
        }
    }

    /// Apply the same range transition for the preset menu and a preference.
    pub(in crate::frontend) fn history_range_preference(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.history_restore();
        let live = self.history_table_live() && self.perf.history.selection.is_none();
        let clock = self.history_clock();
        self.perf.history.set_range(Range::parse(id), clock);
        self.load_history(window, cx);
        if !live || !self.history_redraw_live_chart(window, cx) {
            cx.notify();
        }
    }

    /// Redraw the reading tabs and chart together. The live table can
    /// replay until its snapshot or its separate trend answer changes.
    fn history_redraw_live_chart(&self, window: &Window, cx: &mut Context<Self>) -> bool {
        use regions::RegionKind;
        if self.nav.page != Page::History
            || self.perf.history.source != Source::System
            || self.nav.page_enter_pending
            || self.page_entering(cx)
            || self.overlay.modal.is_some()
            || self.overlay.popup.is_some()
            || !self.has_region(RegionKind::Page)
            || !self.has_region(RegionKind::HistoryChart)
            || !self.history_table_live()
            || self.perf.history.selection.is_some()
        {
            return false;
        }
        if self.history_live_rows_current() {
            self.redraw_region(RegionKind::Page, window);
            self.refresh_region(RegionKind::HistoryChart, cx);
        } else {
            // A cached trend can change the rows in the same turn as the
            // range. Use the same page refresh as a newly received table.
            self.refresh_region(RegionKind::Page, cx);
        }
        window.request_view_redraw(cx.entity_id());
        true
    }

    /// Whether the table lists the running processes: in moment mode, while
    /// the window follows the newest readings and no moment is pinned.
    fn history_table_live(&self) -> bool {
        self.perf.history.mode == TableMode::Moment
            && self.perf.history.follow
            && self.perf.history.pin.is_none()
    }

    /// The network unit the readings use.
    fn history_bits(&self) -> bool {
        self.prefs.get::<String>("netUnit", "bytes".into()) == "bits"
    }

    /// Lanes, range and choices from the preferences, once.
    fn history_restore(&mut self) {
        if self.perf.history.restored {
            return;
        }
        self.perf.history.restored = true;
        let source = self.perf.history.source;
        let saved = self.prefs.get::<String>(&source.pref("range"), "5m".into());
        let clock = self.history_clock();
        self.perf.history.set_range(Range::parse(&saved), clock);
        self.perf.history.settle();
        self.perf
            .history
            .restore_lanes(&self.prefs.get::<Value>(&source.pref("lanes"), Value::Null));
        self.perf.history.band = self.prefs.get::<bool>(&source.pref("band"), true);
        self.perf.history.split = self
            .prefs
            .get::<f64>(&source.pref("split"), 0.6)
            .clamp(0.34, 0.82) as f32;
        self.perf.history.folded = self
            .prefs
            .get::<Vec<String>>("history.foldedSections", Vec::new())
            .into_iter()
            .collect();
        self.history_catalogue();
    }

    /// Notes what the running programs are (`state::Kinds`) for the table's
    /// categories, keeping the names when that changed: with every sample, as
    /// a program may open its first window at any time.
    pub(in crate::frontend) fn history_learn_kinds(&mut self) {
        if !self.perf.history.kinds.loaded {
            self.perf.history.kinds =
                state::Kinds::from_saved(&self.prefs.get::<Value>(HISTORY_KINDS, Value::Null));
        }
        // Per name: whether one instance is an app, whether all are ones
        // Task Manager lists as Windows' (`model::SectionKind::of`), and
        // what they tell of the program for the marks after the name.
        let mut by_name: HashMap<&str, (bool, bool, state::Told)> = HashMap::new();
        for process in self.snapshot.as_ref().map_or(&[][..], |s| &s.processes) {
            let name = process.name.as_ref();
            if name.is_empty() {
                continue;
            }
            let entry = by_name
                .entry(name)
                .or_insert((false, true, state::Told::default()));
            entry.0 |= process.in_apps();
            entry.1 &= process.windows_core;
            entry.2.add(process);
        }
        let mut changed = false;
        for (name, (app, windows, told)) in by_name {
            changed |= self.perf.history.kinds.note(name, app, windows);
            changed |= self.perf.history.kinds.note_marks(name, told);
        }
        if changed {
            self.prefs
                .set(HISTORY_KINDS, self.perf.history.kinds.saved());
        }
    }

    /// While a lane is dragged near the top or the bottom of lanes that
    /// scroll, they scroll that way a little with each move.
    fn history_scroll_lanes_toward(&self, at: Point<Pixels>) {
        let handle = &self.perf.history.lanes_scroll;
        let max = handle.max_offset().y;
        if max <= px(0.) {
            return;
        }
        let bounds = handle.bounds();
        let edge = px(28.);
        let step = if at.y < bounds.top() + edge {
            px(12.)
        } else if at.y > bounds.bottom() - edge {
            px(-12.)
        } else {
            return;
        };
        let offset = handle.offset();
        handle.set_offset(point(offset.x, (offset.y + step).clamp(-max, px(0.))));
    }

    /// Forgets the names learned (history cleared); the running programs are
    /// learned again from the next sample.
    pub(in crate::frontend) fn history_forget_kinds(&mut self) {
        self.perf.history.kinds.clear();
        self.perf.history.kinds.loaded = true;
        self.prefs.set(HISTORY_KINDS, Value::Null);
    }

    /// The readings there are, from what was recorded.
    fn history_catalogue(&mut self) {
        self.perf.history.readings = match self.perf.history.source {
            Source::System => {
                let hardware = self.snapshot.as_ref().map(|s| &s.hardware);
                self.perf.history.catalogue_npus = hardware
                    .into_iter()
                    .flat_map(|hw| &hw.npus)
                    .map(|n| n.id.clone())
                    .collect();
                self.perf.history.catalogue_gpus = hardware
                    .into_iter()
                    .flat_map(|hw| &hw.gpus)
                    .map(|gpu| gpu.info.clone())
                    .collect();
                readings::catalogue(&self.perf.history.channels, &self.nav.palette, hardware)
            }
            Source::Watch => readings::watch_catalogue(&self.nav.palette),
        };
        self.perf.history.catalogue_key = (self.nav.palette.dark, argus_core::i18n::revision());
    }

    // Adapters can arrive, leave or change order without changing any channel.
    fn history_gpus_changed(&self) -> bool {
        let previous = &self.perf.history.catalogue_gpus;
        let current = self.snapshot.as_ref().map_or(&[][..], |s| &s.hardware.gpus);
        self.perf.history.source == Source::System
            && (previous.len() != current.len()
                || self.perf.history.catalogue_npus.iter().ne(self
                    .snapshot
                    .iter()
                    .flat_map(|s| &s.hardware.npus)
                    .map(|n| &n.id))
                || previous
                    .iter()
                    .zip(current)
                    .any(|(info, gpu)| !Arc::ptr_eq(info, &gpu.info)))
    }

    fn history_reading(&self, id: &str) -> Option<&Reading> {
        self.perf.history.readings.iter().find(|r| r.id == id)
    }

    fn history_has_npu(&self) -> bool {
        self.snapshot
            .as_ref()
            .is_some_and(|s| !s.hardware.npus.is_empty())
            || self
                .perf
                .history
                .channels
                .iter()
                .any(|c| c.key == "npu" || c.key.starts_with("npu."))
    }

    /// The readings over the chart as tabs; the rest are in the chooser.
    fn history_tab_ids(&self) -> Vec<String> {
        match self.perf.history.source {
            Source::System => readings::tab_ids(&self.perf.history.readings),
            Source::Watch => readings::WATCH_TABS
                .into_iter()
                .filter(|&key| key != "npu" || self.history_has_npu())
                .map(str::to_owned)
                .collect(),
        }
    }

    /// Asks for points as the page's source reads them: the system's history,
    /// or the observed run's records, which answer in the same shape.
    #[allow(clippy::too_many_arguments)]
    fn history_request_points(
        &mut self,
        from: i64,
        to: i64,
        bucket: i64,
        origin: i64,
        keys: Vec<String>,
        history_part: crate::app_command::HistoryPart,
        history_incremental: bool,
        cache: Answer,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let command = match self.perf.history.source {
            Source::System => crate::app_command::AppCommand::HistoryPoints {
                from,
                to,
                bucket,
                origin,
                keys,
            },
            Source::Watch => {
                let Some(run) = self.perf.history.run else {
                    return;
                };
                crate::app_command::AppCommand::WatchPoints {
                    pid: run.pid,
                    create_time: run.created,
                    from,
                    to,
                    bucket,
                    origin,
                    keys,
                }
            }
        };
        self.request(
            command,
            Some(cache),
            crate::app_command::RequestMeta {
                history_part,
                history_incremental,
                ..Default::default()
            },
            window,
            cx,
        );
    }

    /// Shows the system's history or the observation: each keeps a state of
    /// its own (window, lanes, readings), the other one waits. Whether the
    /// page changed.
    pub(in crate::frontend) fn set_history_page(&mut self, page: Source) -> bool {
        if self.perf.history.source == page {
            return false;
        }
        std::mem::swap(&mut self.perf.history, &mut self.perf.history_parked);
        self.perf.history.hover = None;
        self.perf.history.drag = None;
        self.perf.history.glides.clear();
        self.perf.history.gliding = None;
        true
    }

    /// The observation's lanes for the test controls (`inspectLayout.watch`).
    pub(in crate::frontend) fn watch_lanes_inspect(&self) -> Value {
        let state = if self.perf.history.source == Source::Watch {
            &self.perf.history
        } else {
            &self.perf.history_parked
        };
        json!(
            state
                .live_lanes()
                .map(
                    |lane| json!({"id": lane.id, "reading": lane.reading, "overlay": lane.overlay})
                )
                .collect::<Vec<_>>()
        )
    }

    /// The observation's state, shown or waiting.
    fn watch_state_mut(&mut self) -> &mut HistoryState {
        if self.perf.history.source == Source::Watch {
            &mut self.perf.history
        } else {
            &mut self.perf.history_parked
        }
    }

    /// Takes up the run the observation's answer names (`processWatch`): the
    /// one its points are of, when it ran, and whether it still runs. Another
    /// run starts over at its newest readings.
    pub(in crate::frontend) fn watch_sync_run(&mut self) {
        let now = self.history_now();
        let run = self
            .held
            .process_watch
            .get()
            .filter(|watch| watch.pid > 0)
            .map(|watch| {
                let listed = watch
                    .runs
                    .iter()
                    .find(|run| run.pid == watch.pid && run.create_time == watch.create_time);
                let state = listed.map_or(watch.state, |run| run.state);
                let live = matches!(state, WatchState::Recording | WatchState::Gap)
                    && watch.live_runs != 0;
                // A run with no record yet starts now.
                let first = listed
                    .map(|run| run.first_ts)
                    .filter(|ts| *ts > 0)
                    .unwrap_or(now);
                let last = listed
                    .map(|run| run.last_ts)
                    .filter(|ts| *ts > 0)
                    .unwrap_or(first);
                state::WatchRun {
                    pid: watch.pid,
                    created: watch.create_time.raw(),
                    first,
                    last,
                    live,
                }
            });
        self.watch_state_mut().set_run(run);
    }

    fn history_save_lanes(&mut self) {
        let saved = self.perf.history.saved_lanes();
        let key = self.perf.history.source.pref("lanes");
        if self.prefs.get::<Value>(&key, Value::Null) != saved {
            self.prefs.set(&key, saved);
        }
    }

    /// The plot's width: measured, else the page less the gutters.
    fn history_plot_width(&self, window: &Window) -> f32 {
        if let Some((_, width)) = self.perf.history.geometry.borrow().plot_x() {
            return width;
        }
        let navigation = self.chart_nav_width(window);
        (f32::from(window.viewport_size().width) - navigation - 24. - 2. * lanes::GUTTER - 40.)
            .max(120.)
    }

    /// The channels a points query needs: the lanes', their overlays' and the tabs'.
    fn history_keys(&self) -> Vec<String> {
        let mut ids: Vec<&str> = Vec::new();
        for lane in self.perf.history.live_lanes() {
            ids.push(&lane.reading);
            if let Some(overlay) = &lane.overlay {
                ids.push(overlay);
            }
        }
        let tabs = self.history_tab_ids();
        ids.extend(tabs.iter().map(String::as_str));
        let mut keys = ids
            .into_iter()
            .filter_map(|id| self.history_reading(id))
            .flat_map(readings::query_keys)
            .collect::<Vec<_>>();
        keys.sort();
        keys.dedup();
        keys
    }

    /// Asks for what the page shows and is not at hand: the channels, the
    /// window's points (only the newest while following), the navigator's
    /// overview and the table's processes.
    pub(in crate::frontend) fn load_history(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.load_watch(window, cx);
        self.history_restore();
        if self.options.fixture.is_some() {
            self.history_fixture();
            self.perf.history.release_hold();
            return;
        }
        if self.perf.history.source == Source::Watch {
            // The observation's records: the run's points and overview only.
            let clock = self.history_clock();
            self.perf.history.anchor(clock);
            self.history_ask_points(window, cx);
            self.history_ask_overview(window, cx);
            self.history_wait_for_points(window, cx);
            return;
        }
        let clock = self.history_clock();
        self.perf.history.anchor(clock);
        let now = self.history_now();
        let asked = Instant::now();
        if self
            .perf
            .history
            .channels_asked
            .is_none_or(|at| asked.duration_since(at) >= Duration::from_secs(60))
        {
            self.perf.history.channels_asked = Some(asked);
            let from = self.perf.history.extent.0;
            self.request(
                crate::app_command::AppCommand::HistoryChannels {
                    from: from.min(now - series::DAY),
                    to: now + MINUTE,
                },
                Some(Answer::HistoryChannels),
                crate::app_command::RequestMeta::default(),
                window,
                cx,
            );
        }
        // The earliest record, for the range "All" and the table's foot; again
        // once a minute, as pruning moves it.
        if self
            .perf
            .history
            .range_asked
            .is_none_or(|at| asked.duration_since(at) >= Duration::from_secs(60))
        {
            self.perf.history.range_asked = Some(asked);
            self.request(
                crate::app_command::AppCommand::HistoryRange,
                Some(Answer::HistoryRange),
                crate::app_command::RequestMeta::default(),
                window,
                cx,
            );
        }
        self.history_ask_points(window, cx);
        self.history_ask_overview(window, cx);
        self.history_ask_table(window, cx);
        self.history_wait_for_points(window, cx);
        self.history_prepare_long_range(window, cx);
    }

    /// A window waiting for its points eases without them once `HOLD` has
    /// passed (a slow read of long-unread days).
    fn history_wait_for_points(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(since) = self.perf.history.held_since() else {
            return;
        };
        if self
            .perf
            .history
            .hold_wait
            .as_ref()
            .is_some_and(|(waiting, _)| *waiting == since)
        {
            return;
        }
        let wait = transition::HOLD.saturating_sub(since.elapsed());
        let task = cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(wait).await;
            let _ = this.update_in(cx, |this, window, cx| {
                if this.perf.history.held_since() == Some(since) && this.perf.history.release_hold()
                {
                    this.history_redraw(window, cx);
                }
            });
        });
        self.perf.history.hold_wait = Some((since, task));
    }

    /// The pointer reached the page's tab: the page's readings are asked for
    /// now, so that it enters with its curves rather than drawing them in
    /// after its slide.
    pub(in crate::frontend) fn history_prefetch(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.nav.page != Page::History && self.options.fixture.is_none() {
            self.load_history(window, cx);
        }
    }

    /// The page comes into view: a following window ends at the present at
    /// once (`HistoryState::settle`), the lanes show their first readings
    /// without easing to them (`HistoryState::arriving`), and no pointer or
    /// drag is left over from when the page was last shown.
    pub(in crate::frontend) fn history_enter(&mut self) {
        self.history_restore();
        let clock = self.history_clock();
        self.perf.history.anchor(clock);
        self.perf.history.settle();
        self.perf.history.arriving = true;
        self.perf.history.hover = None;
        self.perf.history.drag = None;
    }

    /// A sample arrived: while following, the newest readings are asked for.
    pub(in crate::frontend) fn history_sampled(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.nav.page == Page::History && self.history_gpus_changed() {
            self.history_redraw(window, cx);
        }
        if self.nav.page == Page::History
            && self.perf.history.follow
            && self.options.fixture.is_none()
        {
            self.load_history(window, cx);
        }
    }

    fn history_ask_points(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.perf.history.source == Source::Watch && self.perf.history.run.is_none() {
            return;
        }
        let width = self.history_plot_width(window);
        let (a, b) = self.perf.history.view;
        let span = (b - a).max(SECOND);
        let bucket = series::bucket_for(span, width);
        let now = self.history_now();
        let origin = local_midnight(now);
        let keys = self.history_keys();
        let follow = self.perf.history.follow;
        let covers = |points: &Points| {
            points.matches(bucket, origin, &keys) && points.from <= a && (follow || points.to >= b)
        };
        // Points kept for this window (a range switched away from, or read
        // ahead by the range's drop-down) are taken up at once; what is newer
        // than them is asked for below.
        if !self.perf.history.points.as_deref().is_some_and(covers)
            && let Some(at) = self.perf.history.stash.iter().position(|p| covers(p))
        {
            let kept = self.perf.history.stash.remove(at);
            if let Some(old) = self.perf.history.points.replace(kept) {
                self.perf.history.set_aside(old);
            }
            self.perf.history.points_asked = None;
            self.perf.history.release_hold();
        }
        // One query at a time: asked again as soon as the one on its way
        // lands (`history_complete`), not a sample later.
        if self.awaits(&Answer::HistoryPoints) {
            self.perf.history.points_again = true;
            return;
        }
        let fresh = self.perf.history.points.as_deref().is_some_and(covers);
        if fresh {
            if !follow
                || self
                    .perf
                    .history
                    .points_asked
                    .is_some_and(|at| at.elapsed() < refresh_every(span))
            {
                return;
            }
            let from =
                self.history_incremental_from(self.perf.history.points.as_ref().unwrap(), a, now);
            self.perf.history.points_asked = Some(Instant::now());
            self.history_request_points(
                from,
                now + bucket,
                bucket,
                origin,
                keys,
                crate::app_command::HistoryPart::Points,
                true,
                Answer::HistoryPoints,
                window,
                cx,
            );
            return;
        }
        // The range's drop-down read this window ahead: taken up when it lands.
        let ahead = self.pending.values().any(|pending| {
            matches!(pending.cache, Some(Answer::HistoryAhead(_)))
                && matches!(
                    &pending.command,
                    crate::app_command::PendingCommand::HistoryPoints {
                        from,
                        bucket: pending_bucket,
                        origin: pending_origin,
                        keys: pending_keys,
                        ..
                    } if *pending_bucket == bucket
                        && *pending_origin == origin
                        && *from <= a
                        && pending_keys == &keys
                )
        });
        if follow && ahead {
            return;
        }
        let margin = span / 4 + bucket;
        let from = a - margin;
        let to = if follow { now + bucket } else { b + margin };
        self.perf.history.points_asked = Some(Instant::now());
        self.history_request_points(
            from,
            to,
            bucket,
            origin,
            keys,
            crate::app_command::HistoryPart::Points,
            false,
            Answer::HistoryPoints,
            window,
            cx,
        );
    }

    fn history_incremental_from(&self, points: &Points, visible_from: i64, now: i64) -> i64 {
        let mut start = points.settled;
        if self.perf.history.source == Source::Watch
            && visible_from < now - argus_core::history::RECENT_MS
        {
            // The previous answer's oldest live readings have just expired.
            // Replace them with the disk records as well as adding the new tail.
            let old_cut = points.to - points.bucket - argus_core::history::RECENT_MS;
            start = start.min(old_cut.max(visible_from));
        }
        start - (start - points.origin).rem_euclid(points.bucket) - points.bucket
    }

    /// The navigator draws the active lane's reading over the whole range: from
    /// the window's points when they cover it, else from an overview of its own.
    fn history_ask_overview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.perf.history.source == Source::Watch && self.perf.history.run.is_none() {
            return;
        }
        let (a, b) = self.perf.history.extent;
        let covered = self
            .perf
            .history
            .points
            .as_ref()
            .is_some_and(|points| points.from <= a && points.to >= b);
        // The window's points on their way cover the range too: they draw it,
        // and the same days are not read twice at once.
        let coming = self.pending.values().any(|pending| {
            pending.cache == Some(Answer::HistoryPoints)
                && matches!(
                    &pending.command,
                    crate::app_command::PendingCommand::HistoryPoints { from, to, .. }
                        | crate::app_command::PendingCommand::WatchPoints { from, to, .. }
                        if *from <= a && *to >= b
                )
        });
        if covered || coming {
            return;
        }
        let width = f32::from(self.perf.history.geometry.borrow().track.size.width).max(300.);
        let bucket = series::bucket_for(b - a, width * 1.3);
        let now = self.history_now();
        let origin = local_midnight(now);
        let keys = self
            .history_reading(&self.perf.history.active_lane().reading.clone())
            .map(readings::query_keys)
            .unwrap_or_else(|| vec!["cpu".into()]);
        let fresh = self.perf.history.overview.as_ref().is_some_and(|points| {
            points.matches(bucket, origin, &keys) && points.from <= a + bucket
        });
        if fresh
            && (!self.perf.history.follow
                || self.perf.history.overview_asked.is_some_and(|at| {
                    at.elapsed() < refresh_every(b - a).max(Duration::from_secs(5))
                }))
        {
            return;
        }
        let incremental = fresh && self.perf.history.follow;
        let from = if incremental {
            self.history_incremental_from(self.perf.history.overview.as_ref().unwrap(), a, now)
        } else {
            a - bucket
        };
        self.perf.history.overview_asked = Some(Instant::now());
        self.history_request_points(
            from,
            now + bucket,
            bucket,
            origin,
            keys,
            crate::app_command::HistoryPart::Overview,
            incremental,
            Answer::HistoryOverview,
            window,
            cx,
        );
    }

    /// The moment the table lists: the pinned one, else the newest frame shown.
    fn history_moment(&self) -> i64 {
        let points = self.perf.history.points.as_ref();
        if let Some(pin) = self.perf.history.pin {
            return points
                .and_then(|p| p.index_at(pin).map(|i| p.frame[i]))
                .filter(|frame| *frame > 0)
                .unwrap_or(pin);
        }
        let end = if self.perf.history.follow {
            self.history_clock()
        } else {
            self.perf.history.view.1
        };
        points
            .and_then(|p| {
                (0..p.ts.len())
                    .rev()
                    .find(|i| p.frame[*i] > 0 && p.frame[*i] <= end)
                    .map(|i| p.frame[i])
            })
            .unwrap_or(end - FRAME)
    }

    /// The range the table lists in range mode: the selection, else the window.
    fn history_table_range(&self) -> (i64, i64) {
        self.perf
            .history
            .selection
            .unwrap_or(self.perf.history.view)
    }

    /// The table's trend follows the topmost lane.
    fn history_trend_key(&self) -> &'static str {
        self.perf
            .history
            .live_lanes()
            .next()
            .and_then(|lane| self.history_reading(&lane.reading))
            .map_or("cpu", |reading| reading.trend)
    }

    fn history_ask_table(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // The observation lists its runs, not processes.
        if self.perf.history.source == Source::Watch {
            return;
        }
        match self.perf.history.mode {
            // The running processes need no query: the table reads the sample.
            TableMode::Moment if self.history_table_live() => {}
            TableMode::Moment => {
                let moment = self.history_moment();
                if let Some(command) = self.perf.history.frame_request(moment) {
                    self.request(
                        command,
                        Some(Answer::HistoryFrame),
                        crate::app_command::RequestMeta::default(),
                        window,
                        cx,
                    );
                }
            }
            TableMode::Range => {
                let range = self.history_table_range();
                let trend = self.history_trend_key();
                let moving = self.perf.history.follow && self.perf.history.selection.is_none();
                self.history_ask_range(Answer::HistoryTable, range, trend, moving, window, cx);
            }
        }
        // In moment mode the trend column still shows the window.
        if self.perf.history.mode == TableMode::Moment && self.history_trend_shown() {
            let trend = self.history_trend_key();
            let follow = self.perf.history.follow;
            let view = self.perf.history.view;
            self.history_ask_range(Answer::HistoryTrends, view, trend, follow, window, cx);
        }
        // The process laid over the lanes: its readings for each lane's key.
        if self.perf.history.curve.is_some() {
            let mut keys = self
                .perf
                .history
                .live_lanes()
                .filter_map(|lane| self.history_reading(&lane.reading)?.process_curve())
                .collect::<Vec<_>>();
            keys.sort();
            keys.dedup();
            let follow = self.perf.history.follow;
            let view = self.perf.history.view;
            for key in keys {
                let cache = Answer::HistoryCurve(key.to_owned());
                self.history_ask_range(cache, view, key, follow, window, cx);
            }
        }
    }

    /// Whether the table shows its trend column (`history.trend`, on unless turned off).
    pub(super) fn history_trend_shown(&self) -> bool {
        self.prefs.get::<bool>("history.trend", true)
    }

    /// Asks for each process's aggregates over `range` once per range and trend,
    /// and again every ten seconds (a minute beyond six hours) while it moves.
    fn history_ask_range(
        &mut self,
        cache: Answer,
        range: (i64, i64),
        trend: &'static str,
        moving: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.options.fixture.is_some() {
            return;
        }
        let in_flight = moving && self.awaits(&cache);
        if let Some(command) =
            self.perf
                .history
                .range_request(&cache, range, trend, moving, in_flight, Instant::now())
        {
            self.request(
                command,
                Some(cache),
                crate::app_command::RequestMeta::default(),
                window,
                cx,
            );
        }
    }

    /// A fixture run reads the page's data from its fixture, and again after
    /// the test controls replace it (`data`).
    fn history_fixture(&mut self) {
        if self.perf.history.source == Source::Watch {
            // The observation's own records, as `watch_points` answers them.
            self.watch_sync_run();
            self.history_restore();
            let watch = &self.held.process_watch;
            if self.perf.history.fixture_watch != *watch {
                // Told that nothing is observed, the points are those of no
                // records; there are none before that is told.
                self.perf.history.points = match watch {
                    Heard::NotYet => None,
                    Heard::Nothing => Some(Rc::new(watch_fixture_points(&[]))),
                    Heard::Told(watch) => Some(Rc::new(watch_fixture_points(&watch.points))),
                };
                self.perf.history.fixture_watch = watch.clone();
            }
            let clock = self.history_clock();
            self.perf.history.anchor(clock);
            return;
        }
        // What the fixture gives is shared as given: newer points are told
        // by their being others, and the frame and the table keep the
        // table's rows for as long as they are the same.
        let given = &self.held.history_given;
        let made = match (&self.perf.history.fixture_points, &given.points) {
            (Some(made), Some(given)) => Rc::ptr_eq(made, given),
            (None, None) => true,
            _ => false,
        };
        if !made {
            self.perf.history.points = given.points.as_deref().map(|given| {
                // The readings the series holds are those asked for.
                let keys = given.series.series.keys().cloned().collect();
                Rc::new(Points::from_series(
                    given.series.clone(),
                    given.from,
                    given.to,
                    FRAME,
                    given.origin,
                    keys,
                ))
            });
            self.perf.history.fixture_points = given.points.clone();
        }
        self.perf.history.frame = given.frame.clone();
        self.perf.history.table = given.table.as_ref().map(|given| given.table.clone());
        self.perf.history.first = given.range.get().map(|(first, _)| *first);
        if let Some(channels) = given.channels.as_deref().map(readings::channels)
            && channels.len() != self.perf.history.channels.len()
        {
            self.perf.history.channels = channels;
            self.history_catalogue();
            self.history_restore_default_overlay();
        }
        let clock = self.history_clock();
        self.perf.history.anchor(clock);
    }

    /// Takes in an answer to one of the page's queries; whether it was one.
    pub(in crate::frontend) fn history_complete(
        &mut self,
        pending: &crate::app_command::PendingCommand,
        cache: Option<&Answer>,
        meta: &crate::app_command::RequestMeta,
        result: &Result<crate::app_command::AppReply, crate::app_command::HostActionError>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        use crate::app_command::{AppReply, HistoryPart, PendingCommand};
        if !matches!(
            pending,
            PendingCommand::HistoryPoints { .. }
                | PendingCommand::WatchPoints { .. }
                | PendingCommand::HistoryFrame { .. }
                | PendingCommand::HistoryTable { .. }
                | PendingCommand::Unit("history_channels" | "history_events")
        ) && !(matches!(pending, PendingCommand::Unit("history_range"))
            && cache == Some(&Answer::HistoryRange))
        {
            return false;
        }
        // An answer for the page not shown now (asked before a switch between
        // the system's history and the observation), or for a run no longer
        // drawn: that page asks again when shown.
        let source = if matches!(pending, PendingCommand::WatchPoints { .. }) {
            Source::Watch
        } else {
            Source::System
        };
        let other_run = match pending {
            PendingCommand::WatchPoints {
                pid, create_time, ..
            } => self.perf.history.run.map(|r| (r.pid, r.created)) != Some((*pid, *create_time)),
            _ => false,
        };
        if source != self.perf.history.source || other_run {
            let parked = &mut self.perf.history_parked;
            if cache == Some(&Answer::HistoryTip) {
                parked.tip_for = None;
                return true;
            }
            parked.channels_asked = None;
            parked.range_asked = None;
            parked.points_asked = None;
            parked.overview_asked = None;
            parked.frame_at = None;
            if let Some(key) = cache {
                parked.ranges_asked.remove(key);
            }
            if std::mem::take(&mut self.perf.history.points_again) {
                self.perf.history.points_asked = None;
                self.history_ask_points(window, cx);
            }
            return true;
        }
        // The range picker's hours and events: kept for it as they come.
        if let Some(key @ (Answer::HistoryDays | Answer::HistoryEvents)) = cache {
            if let Ok(reply) = result {
                self.held.keep(key, reply);
            }
            self.history_redraw(window, cx);
            return true;
        }
        if cache == Some(&Answer::HistoryTip) {
            if self.nav.page != Page::History || self.perf.history.hover.is_none() {
                self.perf.history.tip_for = None;
                return true;
            }
            let point = meta.history_tip.unwrap_or((0, 0));
            if self.perf.history.tip_for == Some(point)
                && meta.generation == Some(self.perf.history.tip_generation)
            {
                if let Ok(reply) = result {
                    let answer = match reply {
                        AppReply::HistoryFrame(Some(frame)) => {
                            tip::TipAnswer::Frame(Rc::new(frame.clone()))
                        }
                        AppReply::HistoryTable(table) => {
                            tip::TipAnswer::Table(Rc::new(table.clone()))
                        }
                        _ => tip::TipAnswer::Nothing,
                    };
                    self.perf.history.tip = Some((point, answer));
                    self.redraw_region_alone(regions::RegionKind::HistoryChart, window);
                }
            } else {
                // The pointer moved to a different time or lane while this was read.
                self.perf.history.tip_for = None;
                self.history_ask_tip(window, cx);
            }
            return true;
        }
        // Keep a preview only while the page is still open.
        if matches!(cache, Some(Answer::HistoryAhead(_))) {
            if self.nav.page != Page::History {
                return true;
            }
            if let (
                Ok(AppReply::Series(series)),
                PendingCommand::HistoryPoints {
                    from,
                    to,
                    bucket,
                    origin,
                    keys,
                }
                | PendingCommand::WatchPoints {
                    from,
                    to,
                    bucket,
                    origin,
                    keys,
                    ..
                },
            ) = (result, pending)
            {
                self.perf.history.stash_points(Rc::new(Points::from_series(
                    series.clone(),
                    *from,
                    *to,
                    *bucket,
                    *origin,
                    keys.clone(),
                )));
                // Don't refresh the current view just because a different
                // range finished loading in the background.
                if series::bucket_for(self.perf.history.span(), self.history_plot_width(window))
                    != *bucket
                {
                    return true;
                }
                let before = self.perf.history.points.clone();
                self.history_ask_points(window, cx);
                if let Some(points) = self.perf.history.points.as_ref()
                    && before.as_ref().is_none_or(|old| !Rc::ptr_eq(old, points))
                {
                    self.history_redraw(window, cx);
                }
            }
            return true;
        }
        if self.perf.history.retry_table_read(pending, cache) {
            if self.nav.page == Page::History {
                self.history_ask_table(window, cx);
            }
            return true;
        }
        let Ok(answer) = result else {
            // Kept as it was; asked again on the next poll.
            return true;
        };
        match (pending, answer) {
            (
                PendingCommand::HistoryPoints {
                    from,
                    to,
                    bucket,
                    origin,
                    keys,
                }
                | PendingCommand::WatchPoints {
                    from,
                    to,
                    bucket,
                    origin,
                    keys,
                    ..
                },
                AppReply::Series(series),
            ) => {
                let points =
                    Points::from_series(series.clone(), *from, *to, *bucket, *origin, keys.clone());
                let overview = meta.history_part == HistoryPart::Overview;
                let incremental = meta.history_incremental;
                if !overview
                    && !incremental
                    && let Some(old) = self.perf.history.points.take()
                {
                    self.perf.history.set_aside(old);
                }
                let slot = if overview {
                    &mut self.perf.history.overview
                } else {
                    &mut self.perf.history.points
                };
                if incremental {
                    if let Some(existing) = slot
                        && existing.matches(points.bucket, points.origin, &points.keys)
                    {
                        Rc::make_mut(existing).merge(points);
                    }
                } else {
                    *slot = Some(Rc::new(points));
                }
                // A window following the clock for hours keeps a bounded list.
                let keep = self.perf.history.extent.0 - self.perf.history.span();
                if let Some(points) = &mut self.perf.history.points {
                    Rc::make_mut(points).trim(keep);
                }
                if !overview {
                    // A new range's window eases there now, with its points.
                    self.perf.history.release_hold();
                    let clock = self.history_clock();
                    self.perf.history.anchor(clock);
                    // A newer frame may be what the table lists now.
                    self.history_ask_table(window, cx);
                    if std::mem::take(&mut self.perf.history.points_again) {
                        self.perf.history.points_asked = None;
                        self.history_ask_points(window, cx);
                    }
                }
            }
            (PendingCommand::Unit("history_channels"), AppReply::HistoryChannels(channels)) => {
                let channels = readings::channels(channels);
                if channels.len() != self.perf.history.channels.len()
                    || channels
                        .iter()
                        .zip(&self.perf.history.channels)
                        .any(|(a, b)| a.key != b.key || a.label != b.label)
                {
                    self.perf.history.channels = channels;
                    self.history_catalogue();
                    self.history_restore_default_overlay();
                    // The tabs' readings may have changed what to ask for.
                    self.history_ask_points(window, cx);
                }
            }
            (PendingCommand::HistoryFrame { .. }, AppReply::HistoryFrame(frame)) => {
                self.perf.history.frame = frame.clone().map(Rc::new).into();
            }
            (
                PendingCommand::HistoryTable {
                    from, to, trend, ..
                },
                AppReply::HistoryTable(table),
            ) => {
                let table = Rc::new(table.clone());
                match cache {
                    Some(Answer::HistoryTrends) => self
                        .perf
                        .history
                        .keep_trends(table, self.nav.page == Page::History),
                    Some(Answer::HistoryCurve(_)) => {
                        if let Some(key) = ["cpu", "mem", "disk", "net", "gpu", "npu"]
                            .into_iter()
                            .find(|k| *k == trend.as_str())
                        {
                            // The answer holds no window of its own: kept with the one asked.
                            let (from, to) = (*from, *to);
                            self.perf
                                .history
                                .curves
                                .insert(key, Trends { from, to, table });
                        }
                    }
                    _ => self.perf.history.table = Some(table),
                }
            }
            (PendingCommand::Unit("history_range"), AppReply::HistoryRange(range)) => {
                self.perf.history.first = range.map(|(first, _)| first);
            }
            _ => {}
        }
        if !matches!(pending, PendingCommand::HistoryPoints { .. })
            || !self.history_redraw_live_chart(window, cx)
        {
            self.history_redraw(window, cx);
        }
        true
    }

    /// Draws the page again, not the window around it: what the page's data,
    /// the pointer and the page's own controls change shows only there. The
    /// live button in the page bar changes with commands, which draw everything.
    /// Not for answers that come while another page is shown (a prefetch), and
    /// not while the page enters: it draws once its slide is over, as the list
    /// pages do. Drawing the whole page mid-entrance held the slide still for
    /// as long as that took.
    fn history_redraw(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.nav.page != Page::History {
            return;
        }
        if self.nav.page_enter_pending || self.page_entering(cx) {
            self.after_entrance(cx);
            return;
        }
        if self.has_region(regions::RegionKind::Page) {
            self.refresh_region(regions::RegionKind::Page, cx);
            window.request_view_redraw(cx.entity_id());
        } else {
            cx.notify();
        }
    }

    /// With no lanes saved, the first lane lays CPU temperature over CPU once
    /// it is recorded.
    fn history_restore_default_overlay(&mut self) {
        let saved = self.prefs.get::<Value>("history.lanes", Value::Null);
        if !saved.is_null() || self.perf.history.source != Source::System {
            return;
        }
        let recorded = self
            .history_reading("cpuTemp")
            .is_some_and(|reading| reading.recorded);
        if recorded
            && self.perf.history.lanes.len() == 1
            && self.perf.history.lanes[0].reading == "cpu"
            && self.perf.history.lanes[0].overlay.is_none()
        {
            self.perf.history.lanes[0].overlay = Some("cpuTemp".into());
        }
    }

    /// A lane added: the chart grows to give each lane room, up to 80 % of the
    /// page (it can be dragged smaller again).
    fn history_make_room(&mut self) {
        let content = f32::from(self.perf.history.geometry.borrow().content.size.height);
        if content <= 0. {
            return;
        }
        let lanes = self.perf.history.live_lanes().count() as f32;
        let wanted = lanes::comfortable_height(lanes) / content;
        if wanted > self.perf.history.split {
            self.perf.history.split = wanted.min(0.8);
            self.prefs.set(
                &self.perf.history.source.pref("split"),
                f64::from(self.perf.history.split),
            );
        }
    }

    /// Shows a short note over the lanes for a moment.
    fn history_toast(&mut self, key: &str) {
        self.perf.history.toast = Some((label(key), Instant::now() + Duration::from_millis(1500)));
    }

    pub(in crate::frontend) fn history_command(
        &mut self,
        command: Command,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let clock = self.history_clock();
        let motion = self.history_motion(cx);
        // What the user changes eases, whatever is still being read.
        self.perf.history.arriving = false;
        match command {
            Command::Show(id) => self.perf.history.show(&id),
            Command::AddLane(id) => {
                let index = self.perf.history.lanes.len();
                self.perf.history.insert_lane(id, index, motion);
                self.history_make_room();
            }
            Command::Reading(lane, id) => self.perf.history.set_reading(lane, &id),
            Command::Overlay(lane, id) => self.perf.history.set_overlay(lane, id),
            Command::RemoveLane(lane) => self.perf.history.remove_lane(lane, motion),
            Command::Range(id) => {
                self.prefs.set(&self.perf.history.source.pref("range"), id);
                self.history_save_lanes();
                self.history_range_preference(id, window, cx);
                return;
            }
            Command::Latest => {
                self.perf.history.go_latest(clock);
                self.history_toast("history.toast.latest");
            }
            Command::Pause => {
                self.perf.history.pause();
                self.history_toast("history.toast.paused");
            }
            Command::ClearCursor => {
                self.perf.history.clear_cursor();
            }
            Command::ZoomSelection => self.perf.history.zoom_selection(),
            Command::Band => {
                self.perf.history.band = !self.perf.history.band;
                self.prefs.set(
                    &self.perf.history.source.pref("band"),
                    self.perf.history.band,
                );
            }
            Command::Mode(range) => {
                self.perf.history.mode = if range {
                    TableMode::Range
                } else {
                    TableMode::Moment
                };
            }
            Command::Column(key) => self.history_toggle_column(key),
            Command::Trend => {
                let shown = self.history_trend_shown();
                self.prefs.set("history.trend", !shown);
            }
            Command::ResetColumns => {
                let mode = if self.perf.history.mode == TableMode::Range {
                    "range"
                } else {
                    "moment"
                };
                self.prefs
                    .set(&format!("history.columns.{mode}"), Value::Null);
                self.prefs.set("history.trend", true);
            }
            Command::Curve(name) => {
                self.perf.history.curve = name;
                self.perf.history.curves.clear();
                self.perf
                    .history
                    .ranges_asked
                    .retain(|cache, _| !matches!(cache, Answer::HistoryCurve(_)));
            }
            Command::Settings => {
                self.locate_setting("data", "history", window, cx);
                cx.notify();
                return;
            }
            Command::Picker => {
                self.history_open_picker(window, cx);
                return;
            }
        }
        self.history_save_lanes();
        self.load_history(window, cx);
        cx.notify();
    }

    /// Keyboard on the history page: Left and Right move the cursor (Shift ten
    /// at a time), Home goes to the earliest point, End back to the latest, +
    /// and − zoom, 0 shows the whole range, Esc clears the cursor and
    /// selection. Up and Down select the process row above or below, Enter
    /// opens it as a double-click does.
    pub(in crate::frontend) fn history_key(
        &mut self,
        key: &str,
        shift: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        // The range's drop-down takes the arrows, Enter, Space and Esc while
        // open, as a combo box holding the focus does.
        if self.history_ranges_open() {
            return self.select_key(key, window, cx);
        }
        // The reading chooser keeps typing in its search box: Up and Down
        // move through the readings, Enter chooses, Esc closes it.
        if self.perf.history.chooser.is_some() {
            match key {
                "escape" => self.history_close_chooser(window, cx),
                "up" | "down" => self.history_chooser_step(if key == "up" { -1 } else { 1 }, cx),
                "enter" => self.history_chooser_enter(window, cx),
                _ => return false,
            }
            return true;
        }
        // Typing in the table's search box keeps its keys.
        if self.history_searching(window, cx) {
            return false;
        }
        match key {
            "up" | "down" => {
                return self.history_table_step(if key == "up" { -1 } else { 1 }, window, cx);
            }
            // Not where a focused button has claimed it for its own click.
            "enter" if !window.default_prevented() => {
                return self.history_table_enter(window, cx);
            }
            "enter" => return false,
            _ => {}
        }
        let clock = self.history_clock();
        match key {
            "escape" => {
                if !self.perf.history.clear_cursor() {
                    return false;
                }
            }
            "left" | "right" => {
                self.history_step(if key == "left" { -1 } else { 1 }, shift, window)
            }
            "pageup" | "pagedown" => {
                self.history_step(if key == "pageup" { -1 } else { 1 }, true, window)
            }
            "home" => {
                let points = self.perf.history.points.as_ref();
                let first = points.and_then(|p| {
                    (0..p.ts.len())
                        .find(|i| p.ts[*i] >= self.perf.history.view.0)
                        .map(|i| p.ts[i])
                });
                if let Some(first) = first {
                    self.perf.history.pin = Some(first);
                    self.perf.history.selection = None;
                    self.perf.history.mode = TableMode::Moment;
                }
            }
            "end" => {
                self.perf.history.go_latest(clock);
                self.history_toast("history.toast.latest");
            }
            "+" | "=" => {
                let at = self
                    .perf
                    .history
                    .pin
                    .unwrap_or((self.perf.history.view.0 + self.perf.history.view.1) / 2);
                self.perf.history.zoom(0.7, at, state::SLOW);
            }
            "-" => {
                let at = self
                    .perf
                    .history
                    .pin
                    .unwrap_or((self.perf.history.view.0 + self.perf.history.view.1) / 2);
                self.perf.history.zoom(1.4, at, state::SLOW);
            }
            "0" => self.perf.history.reset_zoom(),
            _ => return false,
        }
        self.history_save_lanes();
        self.load_history(window, cx);
        cx.notify();
        true
    }

    /// Moves the cursor a point (or ten) along the lanes. Buckets wider than a
    /// frame select the bucket instead, as a click does.
    fn history_step(&mut self, direction: i64, far: bool, window: &Window) {
        let Some(points) = self.perf.history.points.as_ref().filter(|p| !p.is_empty()) else {
            return;
        };
        let count = if far { 10 } else { 1 } as i64;
        let width = self.history_plot_width(window);
        let bucket = series::bucket_for(self.perf.history.span(), width);
        let end = self.history_clock();
        let current = self
            .perf
            .history
            .pin
            .or(self.perf.history.selection.map(|(a, _)| a))
            .and_then(|at| points.index_at(at))
            .unwrap_or(points.ts.len() - 1) as i64;
        let index = (current + direction * count).clamp(0, points.ts.len() as i64 - 1) as usize;
        let at = points.ts[index];
        if bucket <= FRAME {
            self.perf.history.pin = Some(at);
            self.perf.history.selection = None;
            self.perf.history.mode = TableMode::Moment;
        } else {
            self.perf.history.selection = Some((at, at + points.span[index]));
            self.perf.history.pin = None;
            self.perf.history.mode = TableMode::Range;
        }
        // Off screen: the window moves to it.
        let shown = points.x_time(index, end);
        let (a, b) = self.perf.history.view;
        if shown < a || shown > b {
            let span = b - a;
            self.perf.history.pan(shown - span / 2 - a, state::FAST);
        }
    }

    /// The history page's controls in the page bar: subpage switcher, and when
    /// on system history, following or jumping back to latest.
    pub(in crate::frontend) fn history_controls(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.nav.palette;
        let pages = self.segments(
            "history-page",
            Source::ALL
                .into_iter()
                .map(|page| {
                    let title = match page {
                        Source::System => label("history.page.system"),
                        Source::Watch => label("history.watch.title"),
                    };
                    (
                        title,
                        None,
                        FrontendAction::HistoryPage(page),
                        self.perf.history.source == page,
                    )
                })
                .collect(),
            cx,
        );
        let mut row = div().flex().items_center().gap(px(8.));
        // An observed run that ended has nothing newer to follow.
        if self.history_source_live() {
            let follow = self.perf.history.follow;
            let live = if follow {
                // Following: a quiet mark rather than a button; a click pauses.
                div()
                    .id("history-live")
                    .flex()
                    .items_center()
                    .gap(px(7.))
                    .px(px(12.))
                    .h(px(32.))
                    .rounded(px(4.))
                    .border_1()
                    .border_color(p.stroke)
                    .text_size(theme::font(13.))
                    .cursor_pointer()
                    .hover(move |s| s.bg(p.hover))
                    .child(div().size(px(8.)).rounded_full().bg(p.network))
                    .child(label("history.live.on"))
                    .tooltip(|window, cx| {
                        widgets::tooltip(label("history.live.onTitle"), window, cx)
                    })
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.history_command(Command::Pause, window, cx)
                    }))
                    .map(|d| self.pressable(d, label("history.live.on")))
                    .into_any_element()
            } else {
                self.btn(
                    "history-live",
                    label("history.live.off"),
                    Some("LatestIcon"),
                    widgets::Tone::Plain,
                )
                .tooltip(|window, cx| widgets::tooltip(label("history.live.offTitle"), window, cx))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.history_command(Command::Latest, window, cx)
                }))
                .into_any_element()
            };
            row = row.child(live);
        }
        row.child(pages).into_any_element()
    }

    /// The history page's entries in the page bar's "More" menu: how the lanes
    /// draw (on system history), and the history settings.
    pub(in crate::frontend) fn history_more_items(&self) -> Vec<MenuItem> {
        let mut items = Vec::new();
        {
            items.push(
                MenuItem::new(
                    label("history.menu.band"),
                    FrontendAction::History(Command::Band),
                )
                .checked(self.perf.history.band),
            );
        }
        items.push(
            MenuItem::new(
                label("history.menu.settings"),
                FrontendAction::History(Command::Settings),
            )
            .icon("HistoryIcon"),
        );
        items
    }

    /// The page's state for the test controls (`inspectLayout.history`).
    pub(in crate::frontend) fn history_inspect(&self, window: &Window, cx: &App) -> Value {
        let h = &self.perf.history;
        let (groups, instances) = self.history_table_rows();
        json!({
            "page": h.source.as_str(),
            "follow": h.follow,
            "picker": h.picker.is_some(),
            "pickerState": h.picker.as_ref().map(|picker| {
                picker.inspect(self.prefs.get::<bool>("history.overview", false))
            }),
            "chooser": self.history_chooser_state(cx),
            "ranges": self.history_ranges_active(),
            "axesMoving": h.axes_moving,
            "held": h.held_since().is_some(),
            "range": format!("{:?}", h.range),
            "view": [h.view.0, h.view.1],
            "extent": [h.extent.0, h.extent.1],
            "pin": h.pin,
            "selection": h.selection.map(|(a, b)| [a, b]),
            "tableSelected": h.selected,
            "tableGroups": groups,
            "tableInstances": instances,
            "heldOrder": self.history_order_held(),
            "tableFocused": h.table_focus.as_ref().is_some_and(|focus| focus.is_focused(window)),
            "mode": if h.mode == TableMode::Range { "range" } else { "moment" },
            "lanes": h.live_lanes().map(|l| json!({"id": l.id, "reading": l.reading, "overlay": l.overlay, "weight": l.weight})).collect::<Vec<_>>(),
            "active": h.active,
            "points": h.points.as_ref().map(|p| json!({"count": p.ts.len(), "bucket": p.bucket, "keys": p.keys})),
            "frameAt": h.frame_at,
            "hover": h.hover.map(|hover| hover.at),
            "tableScrollY": f32::from(h.table_scroll.0.borrow().base_handle.offset().y).abs(),
            "tableScrollMax": f32::from(h.table_scroll.0.borrow().base_handle.max_offset().y),
        })
    }

    pub(in crate::frontend) fn history_view(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        // No observation yet, or one that cannot be read: what to do instead.
        if self.perf.history.source == Source::Watch && self.held.process_watch.get().is_none() {
            return self.watch_view(window, cx);
        }
        self.history_restore();
        if self.perf.history.catalogue_key != (self.nav.palette.dark, argus_core::i18n::revision())
            || self.history_gpus_changed()
        {
            self.history_catalogue();
        }
        // The chart region draws the window as it moves; the page reads it
        // as the newest readings leave it.
        let clock = self.history_clock();
        self.perf.history.anchor(clock);
        let p = self.nav.palette;
        let page = window
            .use_keyed_state("history-scroll", cx, |_, _| ScrollHandle::new())
            .read(cx)
            .clone();
        // The page's room, as laid out last: the chart takes its share of it.
        // (A probe filling the scroller would count its padding as overflow.)
        let room = page.bounds();
        if room.size.height > px(0.) {
            self.perf.history.geometry.borrow_mut().content = room;
        }
        let bar = self.history_bar(window, cx);
        let chart = self.region(
            regions::RegionKind::HistoryChart,
            StyleRefinement::default()
                .w_full()
                .h(px(self.history_chart_height(window)))
                .flex_shrink_0(),
            cx,
        );
        let table = match self.perf.history.source {
            Source::System => self.region(
                regions::RegionKind::HistoryTable,
                StyleRefinement::default()
                    .flex_1()
                    .min_h(px(self.history_table_min_height()))
                    .w_full(),
                cx,
            ),
            Source::Watch => self.watch_panel(window, cx),
        };
        let dragging = self.perf.history.drag.is_some();
        div()
            .id("history-content")
            .track_scroll(&page)
            .map(|content| scrollbar::follows_focus(content, &page, Axis::Vertical))
            .size_full()
            .min_h_0()
            .overflow_y_scroll()
            .pl(px(12.))
            .pr(px(12. + scrollbar::SIZE))
            .pb(px(12.))
            .flex()
            .flex_col()
            .gap(px(10.))
            .line_height(relative(1.4))
            .child(bar)
            .child(chart)
            .child(self.history_splitter(cx))
            .child(table)
            .child(scrollbar::scrollbar("history-scrollbar", &page, p.dark))
            .when(dragging, |d| d.child(self.history_drag_capture(cx)))
            .children(self.history_chooser(window, cx))
            .into_any_element()
    }

    /// Follows the pointer while something on the page is dragged, wherever it
    /// goes, and ends the drag on release (the window's listeners, in the
    /// capture phase, as the splitters do).
    fn history_drag_capture(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let desktop = cx.entity().downgrade();
        canvas(
            |_, _, _| {},
            move |_, _, window, _| {
                let moving = desktop.clone();
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                    if phase == DispatchPhase::Capture {
                        let _ = moving.update(cx, |this, cx| {
                            this.history_drag_move(event.position, window, cx)
                        });
                    }
                });
                let ending = desktop.clone();
                window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                    if phase == DispatchPhase::Capture && event.button == MouseButton::Left {
                        let _ = ending.update(cx, |this, cx| {
                            this.history_drag_end(event.position, window, cx)
                        });
                    }
                });
            },
        )
        .absolute()
        .size_0()
    }

    /// The bar between the chart and the table: dragged, it shares the height between them.
    fn history_splitter(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.nav.palette;
        let active = matches!(self.perf.history.drag, Some(state::Drag::Split { .. }));
        div()
            .id("history-splitter")
            .flex_shrink_0()
            .h(px(8.))
            .my(px(-5.))
            .flex()
            .items_center()
            .justify_center()
            .cursor_row_resize()
            .child(div().w(px(36.)).h(px(3.)).rounded_full().bg(if active {
                p.accent
            } else {
                p.stroke_strong
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, _, cx| {
                    let height = f32::from(this.perf.history.geometry.borrow().content.size.height);
                    this.perf.history.drag = Some(state::Drag::Split {
                        y: f32::from(event.position.y),
                        split: this.perf.history.split,
                        height,
                    });
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
            .into_any_element()
    }

    fn history_drag_move(
        &mut self,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(drag) = self.perf.history.drag.clone() else {
            return;
        };
        match drag {
            state::Drag::Split { y, split, height } => {
                let dy = f32::from(at.y) - y;
                self.perf.history.split = (split + dy / height.max(1.)).clamp(0.34, 0.82);
            }
            state::Drag::Divider {
                index,
                y,
                weights,
                height,
            } => {
                let dy = f32::from(at.y) - y;
                self.perf.history.resize(index, weights, dy, height);
            }
            state::Drag::Select {
                start, moved, x, ..
            } => {
                let at_time = self.history_time_at(at.x, true);
                let moved = moved || (f32::from(at.x) - x).abs() > 4.;
                self.perf.history.drag = Some(state::Drag::Select { start, moved, x });
                if moved && let Some(at_time) = at_time {
                    self.perf.history.selection = Some((start.min(at_time), start.max(at_time)));
                    self.perf.history.hover = None;
                }
            }
            state::Drag::Brush { mode, extent } => self.history_brush_move(mode, extent, at),
            state::Drag::Reading {
                id, start, moved, ..
            } => {
                let moved = moved || (at - start).magnitude() > 6.;
                let target = moved
                    .then(|| self.history_drop_target(at, false, &id))
                    .flatten();
                self.perf.history.drag = Some(state::Drag::Reading {
                    id,
                    start,
                    at,
                    moved,
                    target,
                });
            }
            state::Drag::Lane {
                id, start, moved, ..
            } => {
                // The lane follows the pointer over the others, which make
                // room and glide to their places (`reorder`).
                let began = !moved && (at - start).magnitude() > 6.;
                let order = &self.perf.history.lanes_order;
                if began {
                    let lanes = self
                        .perf
                        .history
                        .live_lanes()
                        .map(|lane| lane.id.to_string())
                        .collect();
                    order.take(
                        state::LANES,
                        "",
                        &id.to_string(),
                        crate::frontend::reorder::Flow::Stack { gap: lanes::GAP_Y },
                        lanes,
                        at,
                    );
                }
                let moved = moved || began;
                if moved {
                    order.follow(at, self.history_motion(cx), Instant::now());
                    self.history_scroll_lanes_toward(at);
                }
                self.perf.history.drag = Some(state::Drag::Lane { id, start, moved });
            }
        }
        let _ = window;
        cx.notify();
    }

    fn history_drag_end(&mut self, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(drag) = self.perf.history.drag.take() else {
            return;
        };
        let motion = self.history_motion(cx);
        match drag {
            state::Drag::Split { .. } => {
                self.prefs.set(
                    &self.perf.history.source.pref("split"),
                    f64::from(self.perf.history.split),
                );
            }
            state::Drag::Divider { .. } => self.history_save_lanes(),
            state::Drag::Select { start, moved, .. } => {
                if moved {
                    if let Some((a, b)) = self.perf.history.selection
                        && b > a
                    {
                        self.perf.history.pin = None;
                        self.perf.history.mode = TableMode::Range;
                    }
                } else {
                    self.history_click(start, window);
                }
            }
            state::Drag::Brush { .. } => {}
            state::Drag::Reading {
                id, moved, target, ..
            } => {
                if !moved {
                    // A click on a tab: shown in the active lane.
                    self.perf.history.show(&id);
                } else if let Some(target) = target {
                    match target {
                        state::Drop::Overlay(lane) => self.perf.history.set_overlay(lane, Some(id)),
                        state::Drop::Insert(index) => {
                            self.perf.history.insert_lane(id, index, motion);
                            self.history_make_room();
                        }
                    }
                }
            }
            state::Drag::Lane { .. } => {
                // Let go, the lane glides from under the pointer into its place.
                if let Some(lift) = self
                    .perf
                    .history
                    .lanes_order
                    .release(motion, Instant::now())
                    && let Some(order) = lift.moved()
                {
                    let order = order
                        .iter()
                        .filter_map(|key| key.parse::<u64>().ok())
                        .collect::<Vec<_>>();
                    self.perf.history.arrange_lanes(&order);
                }
            }
        }
        let _ = at;
        self.history_save_lanes();
        self.load_history(window, cx);
        cx.notify();
    }

    /// A click on the lanes at `at`: pins the point there, or selects its bucket
    /// when points stand for more than a frame.
    fn history_click(&mut self, at: i64, window: &Window) {
        self.perf.history.pin_lane = self.perf.history.hover.map(|hover| hover.lane);
        // The window holds still at what was clicked.
        if self.perf.history.follow {
            self.perf.history.pause();
            self.history_toast("history.toast.paused");
        }
        let Some(points) = self.perf.history.points.as_ref() else {
            return;
        };
        let Some(index) = points.index_at(at) else {
            return;
        };
        let width = self.history_plot_width(window);
        let bucket = series::bucket_for(self.perf.history.span(), width);
        if bucket <= FRAME {
            self.perf.history.pin = Some(points.ts[index]);
            self.perf.history.selection = None;
            self.perf.history.mode = TableMode::Moment;
        } else {
            self.perf.history.selection =
                Some((points.ts[index], points.ts[index] + points.span[index]));
            self.perf.history.pin = None;
            self.perf.history.mode = TableMode::Range;
        }
    }

    /// The time under `x`: the window drawn now, mapped onto the plots' width.
    fn history_time_at(&self, x: Pixels, clamp: bool) -> Option<i64> {
        let (left, width) = self.perf.history.geometry.borrow().plot_x()?;
        let mut f = (f32::from(x) - left) / width;
        if clamp {
            f = f.clamp(0., 1.);
        } else if !(0. ..=1.).contains(&f) {
            return None;
        }
        let (a, b) = self.perf.history.shown_now();
        Some((a + (b - a) * f64::from(f)).round() as i64)
    }

    /// Where a dragged reading (or lane) would land with the pointer at `at`.
    fn history_drop_target(
        &self,
        at: Point<Pixels>,
        lane: bool,
        reading: &str,
    ) -> Option<state::Drop> {
        let geometry = self.perf.history.geometry.borrow();
        let area = geometry.area;
        if at.x < area.left()
            || at.x > area.right()
            || at.y < area.top() - px(20.)
            || at.y > area.bottom() + px(30.)
        {
            return None;
        }
        let lanes = &geometry.lanes;
        let count = lanes.len();
        for (index, (id, bounds, plot)) in lanes.iter().enumerate() {
            let gap = px(lanes::GAP_Y / 2.);
            if at.y < bounds.top() - gap || at.y > bounds.bottom() + gap {
                continue;
            }
            let half = if at.y < bounds.top() + bounds.size.height / 2. {
                index
            } else {
                index + 1
            };
            if lane {
                return Some(state::Drop::Insert(half));
            }
            let in_plot = plot.contains(&at);
            let owner = self.perf.history.lanes.iter().find(|l| l.id == *id);
            if in_plot
                && let Some(owner) = owner
                && owner.reading != reading
            {
                return Some(state::Drop::Overlay(*id));
            }
            if in_plot && owner.is_some_and(|owner| owner.reading == reading) {
                return None;
            }
            return Some(state::Drop::Insert(half));
        }
        let below = lanes
            .last()
            .is_some_and(|(_, bounds, _)| at.y > bounds.bottom());
        Some(state::Drop::Insert(if below { count } else { 0 }))
    }

    fn history_toggle_column(&mut self, key: &'static str) {
        let mode = if self.perf.history.mode == TableMode::Range {
            "range"
        } else {
            "moment"
        };
        let pref = format!("history.columns.{mode}");
        let mut shown = table::shown_columns(
            &self.prefs.get::<Value>(&pref, Value::Null),
            self.perf.history.mode,
        );
        if let Some(index) = shown.iter().position(|k| *k == key) {
            if shown.len() > 1 {
                shown.remove(index);
            }
        } else {
            shown.push(key);
        }
        self.prefs.set(&pref, json!(shown));
    }
}
