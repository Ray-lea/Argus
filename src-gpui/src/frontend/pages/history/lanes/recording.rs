//! While nothing is recorded: a note over the time without records, saying
//! since when, with what turns recording on again.
use super::super::moment_label;
use super::super::series::GapReason;
use super::*;
use crate::frontend::widgets::Tone;

/// The note whole, and the room around it.
const WIDTH: f32 = 400.;
const HEIGHT: f32 = 130.;

impl Desktop {
    /// Whether recording is turned off. Unknown settings say nothing of it.
    pub(in crate::frontend::pages::history) fn history_recording_off(&self) -> bool {
        let settings = &self.held.settings;
        self.perf.history.source == Source::System && !settings.history && !settings.unread
    }

    /// The note over the lanes in the window `(from, to)`; none while it shows
    /// only time that was recorded. `first` is the first lane's plot and the
    /// lanes' area as laid out last, `width` the plot's width before that.
    pub(super) fn history_recording_note(
        &self,
        points: Option<&Points>,
        (from, to): (f64, f64),
        first: Option<(Bounds<Pixels>, Bounds<Pixels>)>,
        width: f32,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self.history_recording_off() {
            return None;
        }
        let p = self.nav.palette;
        // After the newest record there is, if it is known why none follow.
        let last = points.and_then(|points| {
            let i = points.ts.len().checked_sub(1)?;
            Some(points.ts[i] + points.span[i])
        });
        let gap = points.and_then(|points| points.gaps.last());
        let since = match gap.filter(|gap| last.is_none_or(|last| gap.to > last)) {
            Some(gap) if gap.reason == GapReason::Off => Some(gap.from),
            Some(_) => return None,
            None if self.perf.history.follow => last,
            None => return None,
        };
        if since.is_some_and(|since| since as f64 >= to) {
            return None;
        }
        // Over what was not recorded, where that is wide enough to read it;
        // in the first lane where it is tall enough, else over them all.
        let span = (to - from).max(1.);
        let start = since.map_or(0., |since| ((since as f64 - from) / span).clamp(0., 1.)) as f32;
        let place = match first {
            Some((plot, area)) => {
                let top = f32::from(plot.top() - area.top());
                Place::of(
                    (
                        f32::from(plot.left() - area.left()),
                        f32::from(plot.size.width),
                    ),
                    (top, top + f32::from(plot.size.height)),
                    f32::from(area.size.height),
                    start,
                )
            }
            // Not laid out yet.
            None => Place::of((GUTTER, width), (HEADER, HEADER + HEIGHT), HEIGHT, start),
        };
        let enable = || {
            self.btn_small(
                "history-recording-enable",
                label("history.recording.enable"),
                None,
                Tone::Accent,
            )
            .relative()
            .child(layout::anchor_probe(
                "history-recording-enable",
                self.nav.anchors.clone(),
            ))
            .on_click(cx.listener(|this, _, window, cx| {
                this.request(
                    crate::app_command::AppCommand::SetHistoryEnabled { enabled: true },
                    Some(Answer::Settings),
                    crate::app_command::RequestMeta::default(),
                    window,
                    cx,
                );
                cx.notify();
            }))
        };
        let title = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .font_weight(FontWeight::SEMIBOLD)
            .child(icon("PausedIcon", p.muted).size(px(16.)))
            .child(label("history.recording.off"));
        let note = div()
            .id("history-recording-note")
            .occlude()
            .rounded(px(8.))
            .border_1()
            .border_color(p.stroke_strong)
            .bg(widgets::solid(p.flyout))
            .text_size(theme::font(13.))
            .text_color(p.ink);
        let note = if place.whole {
            let detail = since.map_or_else(
                || label("history.recording.none"),
                |since| tr!("history.recording.since", time = moment_label(since, false)),
            );
            note.max_w(px(WIDTH - 16.))
                .px(px(16.))
                .py(px(12.))
                .flex()
                .flex_col()
                .items_center()
                .gap(px(6.))
                .child(title)
                .child(
                    div()
                        .text_size(theme::font(12.))
                        .text_color(p.muted)
                        .text_center()
                        .child(detail),
                )
                .child(
                    div()
                        .pt(px(4.))
                        .flex()
                        .flex_wrap()
                        .justify_center()
                        .gap(px(8.))
                        .child(enable())
                        .child(
                            self.btn_small(
                                "history-open-settings",
                                label("history.recording.settings"),
                                None,
                                Tone::Plain,
                            )
                            .relative()
                            .child(layout::anchor_probe(
                                "history-open-settings",
                                self.nav.anchors.clone(),
                            ))
                            .on_click(cx.listener(
                                |this, _, window, cx| {
                                    this.history_command(Command::Settings, window, cx)
                                },
                            )),
                        ),
                )
        } else {
            note.pl(px(10.))
                .pr(px(4.))
                .py(px(3.))
                .flex()
                .items_center()
                .gap(px(10.))
                .child(title)
                .child(enable())
        };
        let over = div()
            .absolute()
            .left_at(px(place.left))
            .w(px(place.width))
            .top(px(place.top))
            .h(px(place.height))
            .flex();
        let over = if place.whole {
            over.items_center().justify_center()
        } else {
            // Out of the curves' way, at the end without records.
            over.items_start().justify_end().p(px(6.))
        };
        Some(over.child(note).into_any_element())
    }
}

/// Where the note goes, within the lanes' area.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Place {
    /// The note whole, else in one line.
    whole: bool,
    left: f32,
    width: f32,
    top: f32,
    height: f32,
}

impl Place {
    /// For the first lane's plot from `left`, `width` wide and from `top` to
    /// `bottom`, in an area `height` high, with no records after `start` of
    /// the window (0–1).
    fn of((left, width): (f32, f32), (top, bottom): (f32, f32), height: f32, start: f32) -> Self {
        let off = width * (1. - start);
        // The lanes scroll: what of the plot is seen.
        let (top, bottom) = (top.clamp(0., height), bottom.clamp(0., height));
        let whole = off >= WIDTH && height >= HEIGHT;
        let (left, width) = if whole {
            (left + width * start, off)
        } else {
            (left, width)
        };
        let (top, height) = if whole && bottom - top < HEIGHT {
            (0., height)
        } else {
            (top, bottom - top)
        };
        Self {
            whole,
            left,
            width,
            top,
            height,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{HEIGHT, Place, WIDTH};

    #[test]
    fn the_note_is_whole_only_where_nothing_was_recorded_for_long_enough() {
        // Half of a wide plot: whole, over that half, in the first lane.
        let half = Place::of((48., 1000.), (26., 226.), 400., 0.5);
        assert!(half.whole);
        assert_eq!((half.left, half.width), (548., 500.));
        assert_eq!((half.top, half.height), (26., 200.));
        // Just turned off: one line over the whole plot, at its end.
        let end = Place::of((48., 1000.), (26., 226.), 400., 0.9);
        assert!(!end.whole);
        assert_eq!((end.left, end.width), (48., 1000.));
        // Nothing recorded, in a plot too narrow.
        assert!(!Place::of((48., WIDTH - 1.), (26., 226.), 400., 0.).whole);
    }

    #[test]
    fn the_note_takes_all_lanes_where_the_first_is_low_or_scrolled_away() {
        let low = Place::of((48., 1000.), (20., 80.), 400., 0.);
        assert_eq!((low.whole, low.top, low.height), (true, 0., 400.));
        let gone = Place::of((48., 1000.), (-300., -100.), 400., 0.);
        assert_eq!((gone.whole, gone.top, gone.height), (true, 0., 400.));
        assert!(!Place::of((48., 1000.), (20., 80.), HEIGHT - 1., 0.).whole);
    }
}
