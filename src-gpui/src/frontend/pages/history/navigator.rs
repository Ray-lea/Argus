//! The navigator under the lanes: the range (a pill opening a drop-down of
//! the ranges), and
//! a track with the lead lane's reading over the whole range, the window
//! drawn on it as a box to drag, and the range's ends. Dragging only ever
//! pauses: the range is held as it was when the drag began, and returning to
//! the latest is up to the live button, End or a right click on the lanes.
use super::series::{Part, Points, STEP_CORNER, min_span};
use super::state::{Brush, Drag, Glide, PRESETS, Range};
use super::*;

/// How near a brush edge a press takes that edge.
const EDGE: f32 = 7.;

impl Desktop {
    fn history_range_name(&self) -> String {
        if let Some(name) = self.perf.history.range_name {
            return label(name);
        }
        match self.perf.history.range {
            Range::Last(length) => match PRESETS.iter().find(|(_, l)| *l == length) {
                Some((id, _)) => label(&format!("history.range.{id}")),
                None => units::duration_label(length),
            },
            Range::All => label("history.range.all"),
            Range::Today => label("history.picker.today"),
            Range::Since(_) | Range::Fixed(..) => label("history.range.custom"),
        }
    }

    pub(super) fn history_navigator(
        &mut self,
        drawn: Option<&Points>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.nav.palette;
        let geometry = self.perf.history.geometry.clone();
        let now = self.history_now();
        // The range as drawn: easing with the window on a range switch.
        let (start, stop) = self.perf.history.extent_shown();
        let (a, b) = (start.floor() as i64, stop.ceil() as i64);
        let length = (b - a).max(1);
        let follow = self.perf.history.follow;
        let pill = div()
            .relative()
            .flex_shrink_0()
            .child(
                div()
                    .id("history-range")
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .pl(px(12.))
                    .pr(px(8.))
                    .h(px(30.))
                    .rounded(px(15.))
                    .border_1()
                    .border_color(p.stroke_strong)
                    .bg(p.control)
                    .text_size(theme::font(13.))
                    .cursor_pointer()
                    .hover(move |s| s.bg(p.hover_strong))
                    .child(self.history_range_name())
                    .child(icon("ChevronDown", p.muted).size(px(14.)))
                    .on_click(
                        cx.listener(|this, _, window, cx| this.history_toggle_ranges(window, cx)),
                    ),
            )
            .child(layout::anchor_probe(RANGES, self.nav.anchors.clone()));
        // The track: the reading over the range, the window as a box.
        let reading = self
            .history_reading(&self.perf.history.lead_lane().reading)
            .cloned();
        let source = drawn
            .filter(|points| points.from <= a && points.to >= b)
            .or(self.perf.history.overview.as_deref());
        let mut strip = div()
            .id("history-track")
            .relative()
            .flex_1()
            .min_w_0()
            .h_full()
            .cursor_pointer()
            .child({
                let geometry = geometry.clone();
                canvas(
                    move |bounds, _, _| geometry.borrow_mut().track = bounds,
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0()
            });
        let fading = self.perf.history.fading;
        let generation = self.perf.history.drawn_generation();
        if let Some(reading) = &reading {
            let mut track = div()
                .absolute()
                .top(px(3.))
                .bottom(px(3.))
                .left_0()
                .right_0();
            match fading {
                // A range switch: the curve of the range before it, from the
                // points it showed, fades out under the new range's.
                Some(fade) => {
                    let (from, to) = fade.extent_from;
                    let was = (from.floor() as i64, to.ceil() as i64);
                    if let Some(old) = self
                        .perf
                        .history
                        .previous
                        .as_ref()
                        .filter(|points| points.from <= was.0 && points.to >= was.1)
                    {
                        let curve = self.history_navigator_curve(
                            format!("history-navigator-{}", generation.wrapping_sub(1)),
                            reading,
                            old,
                            was,
                            (start, stop),
                            (from, Some(to - from)),
                        );
                        track = track.child(
                            div()
                                .absolute()
                                .inset_0()
                                .opacity(1. - fade.alpha)
                                .child(curve),
                        );
                    }
                    let (ea, eb) = self.perf.history.extent;
                    let arriving = self
                        .perf
                        .history
                        .points
                        .as_ref()
                        .filter(|points| points.from <= ea && points.to >= eb)
                        .or(self.perf.history.overview.as_ref());
                    if let Some(points) = arriving {
                        let mut curve = self.history_navigator_curve(
                            format!("history-navigator-{generation}"),
                            reading,
                            points,
                            (ea, eb),
                            (start, stop),
                            state::FlowWindow::incoming(
                                (ea, eb),
                                self.history_flowing(cx).then(|| self.history_clock()),
                            ),
                        );
                        curve.prewarming = fade.alpha == 0.;
                        track = track
                            .child(div().absolute().inset_0().opacity(fade.alpha).child(curve));
                    }
                }
                None => {
                    if let Some(points) = source {
                        let curve = self.history_navigator_curve(
                            format!("history-navigator-{generation}"),
                            reading,
                            points,
                            (a, b),
                            (start, stop),
                            self.perf
                                .history
                                .flow_windows
                                .map_or((start, None), |(_, nav)| nav.raster()),
                        );
                        if let Some((_, nav)) = self.perf.history.flow_windows {
                            // The plot fills the box: its bounds are the box's.
                            let bounds = Rc::new(Cell::new(Bounds::default()));
                            self.perf.history.glides.push(Glide {
                                plot: curve.clone(),
                                bounds: bounds.clone(),
                                start: nav.start,
                            });
                            track = track.child(
                                canvas(move |laid, _, _| bounds.set(laid), |_, _, _, _| {})
                                    .absolute()
                                    .inset_0(),
                            );
                        }
                        track = track.child(curve);
                    }
                }
            }
            strip = strip.child(track);
        }
        let (va, vb) = self.perf.history.shown_now();
        let range = (stop - start).max(1.);
        let fa = ((va - start) / range).clamp(0., 1.) as f32;
        let fb = ((vb - start) / range).clamp(0., 1.) as f32;
        let shade = p.background.opacity(if p.dark { 0.55 } else { 0.45 });
        strip = strip
            .child(
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left_0()
                    .w(relative(fa))
                    .bg(shade),
            )
            .child(
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left(relative(fb))
                    .right_0()
                    .bg(shade),
            )
            .child(
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left(relative(fa))
                    .w(relative((fb - fa).max(0.)))
                    .min_w(px(4.))
                    .border(px(1.5))
                    .border_color(p.accent)
                    .rounded(px(5.))
                    .child(
                        div()
                            .absolute()
                            .left(px(-2.5))
                            .top(relative(0.5))
                            .mt(px(-5.))
                            .w(px(3.))
                            .h(px(10.))
                            .rounded(px(1.5))
                            .bg(p.accent),
                    )
                    .child(
                        div()
                            .absolute()
                            .right(px(-2.5))
                            .top(relative(0.5))
                            .mt(px(-5.))
                            .w(px(3.))
                            .h(px(10.))
                            .rounded(px(1.5))
                            .bg(p.accent),
                    ),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    if event.click_count >= 2 {
                        this.perf.history.reset_zoom();
                        this.perf.history.drag = None;
                        this.load_history(window, cx);
                        cx.notify();
                        return;
                    }
                    this.history_brush_down(event.position);
                    cx.stop_propagation();
                    cx.notify();
                }),
            );
        let left = edge_label(a, length, now);
        // An observed run that ended ends at its last record, not now.
        let ended = self.perf.history.run.is_some_and(|run| !run.live);
        let right = if follow && !ended {
            label("history.now")
        } else {
            edge_label(b, length, now)
        };
        let edge = |text: String| {
            div()
                .flex_shrink_0()
                .text_size(theme::font(11.))
                .text_color(p.faint)
                .font_features(theme::tabular())
                .whitespace_nowrap()
                .child(text)
        };
        let track = div()
            .flex_1()
            .min_w_0()
            .h(px(30.))
            .flex()
            .items_center()
            .gap(px(8.))
            .pl(px(10.))
            .pr(px(10.))
            .rounded(px(15.))
            .border_1()
            .border_color(p.stroke)
            .bg(p.chart_surface)
            .child(edge(left))
            .child(strip)
            .child(edge(right));
        div()
            .flex_none()
            .h(px(32.))
            .flex()
            .items_center()
            .gap(px(8.))
            .child(pill)
            .child(physical(track))
            // An observed run that ended has nothing newer to follow.
            .when(self.history_source_live(), |row| {
                row.child(self.history_live_button(window, cx))
            })
            .into_any_element()
    }

    /// At the newest end of the track: following, a quiet mark that a click
    /// pauses, else the way back. As wide in either state, so that the track
    /// keeps its width. With recording off it says so, and leads to what
    /// turns it on.
    fn history_live_button(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.nav.palette;
        let follow = self.perf.history.follow;
        let off = self.history_recording_off() && follow;
        let (text, tip) = match (off, follow) {
            (true, _) => ("history.recording.paused", "history.recording.off"),
            (_, true) => ("history.live.on", "history.live.onTitle"),
            _ => ("history.live.off", "history.live.offTitle"),
        };
        let width = [
            "history.live.on",
            "history.live.off",
            "history.recording.paused",
        ]
        .map(|key| f32::from(theme::text_width(&label(key), theme::font(13.), window, cx)))
        .into_iter()
        .fold(0., f32::max);
        let control = SharedString::from("history-live");
        let mark = if off {
            icon("PausedIcon", p.muted).size(px(14.)).into_any_element()
        } else if follow {
            div()
                .size(px(14.))
                .flex()
                .items_center()
                .justify_center()
                .child(div().size(px(8.)).rounded_full().bg(p.network))
                .into_any_element()
        } else {
            self.moving_icon(&control, "LatestIcon", Some(p.accent), Some(px(14.)))
                .into_any_element()
        };
        div()
            .id(control.clone())
            .relative()
            .flex_shrink_0()
            .w(px(width.ceil() + 14. + 6. + 24. + 2.))
            .h(px(30.))
            .flex()
            .items_center()
            .justify_center()
            .gap(px(6.))
            .rounded(px(15.))
            .border_1()
            .border_color(if follow {
                p.stroke
            } else {
                p.accent.opacity(0.6)
            })
            .text_size(theme::font(13.))
            .text_color(if off { p.muted } else { p.ink })
            .whitespace_nowrap()
            .cursor_pointer()
            .hover(move |s| s.bg(p.hover_strong))
            .child(mark)
            .child(label(text))
            .child(self.icon_probe(&control))
            .child(layout::anchor_probe(control, self.nav.anchors.clone()))
            .tooltip(move |window, cx| widgets::tooltip(label(tip), window, cx))
            .on_click(cx.listener(move |this, _, window, cx| {
                let command = match (off, follow) {
                    (true, _) => Command::Settings,
                    (_, true) => Command::Pause,
                    _ => Command::Latest,
                };
                this.history_command(command, window, cx);
            }))
            .into_any_element()
    }

    /// The navigator's curve: `reading` from `points` over the range `(a, b)`,
    /// shown over `shown` and drawn for the window from `drawn.0`, as long as
    /// `drawn.1` (none: the range shown).
    fn history_navigator_curve(
        &self,
        id: String,
        reading: &readings::Reading,
        points: &Points,
        (a, b): (i64, i64),
        (start, stop): (f64, f64),
        drawn: (f64, Option<f64>),
    ) -> charts::TimePlot {
        let key = reading.main_key();
        let end = self.history_curve_end(points);
        let top = points.highest(key, Part::Mean, a, b, end).unwrap_or(0.);
        let (low, high) = match reading.axis {
            readings::Axis::Percent => (0., series::nice_top(top, true).max(10.)),
            _ => {
                let (low, high) = reading.axis_range(points, a, b, end, false);
                (low.min(0.), high)
            }
        };
        charts::TimePlot {
            id: id.into(),
            series: Arc::new(vec![
                charts::Series::new(
                    String::new(),
                    points.line(key, Part::Mean, end, |v| v),
                    reading.color.opacity(0.75),
                    charts::MetricFormat::Percent,
                )
                .fill(0.35)
                .source(charts::hash_of(("history-navigator", &reading.id))),
            ]),
            start,
            end: stop,
            max: high,
            min: low,
            interactive: false,
            grid: false,
            fill: true,
            background_separate: false,
            large_chart_layer: false,
            dense_grid: false,
            curve_fade: None,
            smooth: false,
            ticks: None,
            hatch: None,
            geometry_start: drawn.0,
            measured_width: Rc::new(Cell::new(1.)),
            live_clock: None,
            image_surface: Default::default(),
            dash_phases: Default::default(),
            rescale: Default::default(),
            readout: Default::default(),
            captions: None,
            redraw_alone: true,
            prewarming: false,
            raster_span: drawn.1,
            corner: STEP_CORNER,
        }
    }

    /// A press on the track: an edge of the box resizes it, inside moves it,
    /// elsewhere centres it there and moves it from there on.
    fn history_brush_down(&mut self, at: Point<Pixels>) {
        let track = self.perf.history.geometry.borrow().track;
        let width = f32::from(track.size.width).max(1.);
        let x = f32::from(at.x - track.left());
        let extent = self.perf.history.extent;
        let length = (extent.1 - extent.0).max(1) as f64;
        let x_of = |t: f64| ((t - extent.0 as f64) / length) as f32 * width;
        let time_of = |x: f32| extent.0 + (f64::from(x / width) * length).round() as i64;
        let (va, vb) = self.perf.history.shown_now();
        let (x0, x1) = (x_of(va), x_of(vb));
        let mode = if (x - x0).abs() < EDGE {
            Brush::Start
        } else if (x - x1).abs() < EDGE {
            Brush::End
        } else if x > x0 && x < x1 {
            Brush::Move {
                grab: time_of(x) - va.round() as i64,
            }
        } else {
            let span = self.perf.history.span();
            let middle = time_of(x);
            let from = (middle - span / 2).clamp(extent.0, (extent.1 - span).max(extent.0));
            self.perf.history.set_window(from, from + span, state::SLOW);
            Brush::Move {
                grab: middle - from,
            }
        };
        self.perf.history.drag = Some(Drag::Brush { mode, extent });
    }

    /// The box follows the pointer over the range held since the press. The
    /// start edge alone keeps following (only the width changes); anything
    /// else pauses where the box is.
    pub(super) fn history_brush_move(
        &mut self,
        mode: Brush,
        extent: (i64, i64),
        at: Point<Pixels>,
    ) {
        let track = self.perf.history.geometry.borrow().track;
        let width = f32::from(track.size.width).max(1.);
        let length = (extent.1 - extent.0).max(1);
        let f = (f32::from(at.x - track.left()) / width).clamp(0., 1.);
        let t = extent.0 + (f64::from(f) * length as f64).round() as i64;
        let narrowest = min_span(length);
        let (a, b) = self.perf.history.view;
        let span = b - a;
        match mode {
            Brush::Start if self.perf.history.follow => {
                let length = self.perf.history.length();
                let span = if f == 0. {
                    length
                } else {
                    (b - t).clamp(narrowest.min(length), length)
                };
                self.perf.history.set_span(span, std::time::Duration::ZERO);
            }
            Brush::Start => {
                self.perf.history.extent = extent;
                self.perf
                    .history
                    .set_window(t.min(b - narrowest), b, std::time::Duration::ZERO);
            }
            Brush::End => {
                self.perf.history.extent = extent;
                self.perf
                    .history
                    .set_window(a, t.max(a + narrowest), std::time::Duration::ZERO);
            }
            Brush::Move { grab } => {
                self.perf.history.extent = extent;
                let from = (t - grab).clamp(extent.0, (extent.1 - span).max(extent.0));
                self.perf
                    .history
                    .set_window(from, from + span, std::time::Duration::ZERO);
            }
        }
    }
}

/// The ranges the pill's drop-down offers, and "Custom…" opening the dialog
/// for any other.
const QUICK: [&str; 5] = ["5m", "3h", "1d", "3d", "custom"];
/// The observation's: one run's records, all of it the longest.
const WATCH_QUICK: [&str; 5] = ["5m", "1h", "3h", "1d", "all"];
/// The pill's anchor, and its drop-down's `OpenSelect::id`.
pub(super) const RANGES: &str = "history-range";

impl Desktop {
    /// The drop-down's ranges for the page's source.
    fn history_quick(&self) -> &'static [&'static str] {
        if self.perf.history.source == super::state::Source::Watch {
            &WATCH_QUICK
        } else {
            &QUICK
        }
    }

    /// The range in force among the drop-down's, else "Custom…" (another
    /// length, all of it, today, yesterday or ends of its own).
    fn history_quick_current(&self) -> usize {
        let id = self
            .perf
            .history
            .range
            .id()
            .filter(|_| self.perf.history.range_name.is_none());
        let quick = self.history_quick();
        quick
            .iter()
            .position(|q| Some(*q) == id)
            .unwrap_or(quick.len() - 1)
    }

    /// Whether the pill's drop-down is open.
    pub(super) fn history_ranges_open(&self) -> bool {
        self.overlay
            .select
            .as_ref()
            .is_some_and(|open| open.id == RANGES)
    }

    /// The drop-down's option the keys are on, while it is open.
    pub(super) fn history_ranges_active(&self) -> Option<usize> {
        self.overlay
            .select
            .as_ref()
            .filter(|open| open.id == RANGES)
            .map(|open| open.active)
    }

    /// Opens the ranges as the interface's drop-down list, under the pill (over
    /// it where there is no room) and as narrow as the pill or the longest
    /// range; or closes them. "Custom…" opens the dialog again while a custom
    /// range is in force.
    fn history_toggle_ranges(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.history_ranges_open() {
            self.close_select();
        } else {
            let quick = self.history_quick();
            let options = quick
                .iter()
                .map(|id| match *id {
                    "custom" => label("history.range.customMenu"),
                    id => label(&format!("history.range.{id}")),
                })
                .collect();
            self.open_select(
                RANGES,
                options,
                Some(self.history_quick_current()),
                Some(quick.len() - 1),
                Rc::new(Self::history_choose_range),
                window,
            );
            self.history_read_ahead(&QUICK, window, cx);
        }
        window.refresh();
        cx.notify();
    }

    /// The longest shortcut can require decoding several days even at a
    /// coarse plot resolution. Prepare just its curves once the page settles.
    /// Leaving the page cancels the timer. Never prefetch process trends.
    pub(super) fn history_prepare_long_range(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.nav.page != Page::History || self.perf.history.prepare_range.is_some() {
            return;
        }
        let generation = self.perf.history.generation;
        self.perf.history.prepare_range = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(450))
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                if this.nav.page == Page::History
                    && this.hidden_since.is_none()
                    && this.perf.history.needs_long_preview(generation)
                    && !crate::memory_pressure::reduced(
                        crate::memory_pressure::available_memory(),
                        false,
                    )
                {
                    this.history_read_ahead(&["3d"], window, cx);
                }
            });
        }));
    }

    /// Read only the ranges that are neither kept nor already on their way.
    fn history_read_ahead(&mut self, ranges: &[&str], window: &mut Window, cx: &mut Context<Self>) {
        if self.options.fixture.is_some()
            || self.perf.history.source != super::state::Source::System
        {
            return;
        }
        let width = self.history_plot_width(window);
        let now = self.history_now();
        let origin = local_midnight(now);
        for &id in ranges {
            let Some(&(_, span)) = PRESETS.iter().find(|(preset, _)| *preset == id) else {
                continue;
            };
            let keys = self.history_keys(span);
            let bucket = series::bucket_for(span, width);
            let from = now - span;
            let covers =
                |points: &Points| points.answers(bucket, origin, &keys) && points.from <= from;
            if self.perf.history.points.as_deref().is_some_and(covers)
                || self.perf.history.stash.iter().any(|p| covers(p))
                || self.awaits(&Answer::HistoryAhead(id.to_string()))
            {
                continue;
            }
            let margin = span / 4 + bucket;
            self.request(
                crate::app_command::AppCommand::HistoryPoints {
                    from: from - margin,
                    to: now + bucket,
                    bucket,
                    origin,
                    keys: keys.clone(),
                },
                Some(Answer::HistoryAhead(id.to_string())),
                crate::app_command::RequestMeta {
                    history_part: crate::app_command::HistoryPart::Points,
                    history_incremental: false,
                    ..Default::default()
                },
                window,
                cx,
            );
        }
    }

    fn history_choose_range(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        match self.history_quick().get(index) {
            Some(&"custom") => self.history_command(Command::Picker, window, cx),
            Some(id) => self.history_command(Command::Range(id), window, cx),
            None => {}
        }
    }
}
