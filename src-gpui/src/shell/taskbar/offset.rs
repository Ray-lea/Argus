//! How far the taskbar monitor keeps from where it sits
//! (`TaskbarOffsets`): its room loses the offset at the tray's end or at
//! the taskbar's start, and where the room ends first, the monitor stops at
//! the room's end, showing the readings that fit there and the mark counting
//! the rest (`reach`). The offset saved stays as it is, and the readings come
//! back once the room grows.
//!
//! What the settings page needs to know of it (`Reach`): the side whose
//! offset the monitor takes, how far it may go with every reading shown and
//! with one. Working that out takes a dozen more layouts, so the monitor
//! does it only while the page asks (`watch`), every time it is drawn.

use super::Layout;
use crate::settings::TaskbarPlace;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Where the monitor lies in its room, device pixels along the taskbar:
/// its layout, where it starts, the room's length without an offset and
/// the offset it lies at.
pub(super) struct Placed {
    pub layout: Layout,
    pub at: i32,
    pub length: i32,
    pub offset: i32,
}

/// The farthest a monitor goes toward `offset` pixels in a room `length`
/// long, and how it is laid out there (`fit`: the readings that fit a
/// length, none where none does). It lies at `offset` where what fits after
/// it says what it leaves out (`counted`: every reading shows, or the mark
/// counts the rest); else at the largest offset short of it where that
/// holds, found by halving, or without one where it never does. None where
/// no reading fits even without an offset.
pub(super) fn reach<L>(
    length: i32,
    offset: i32,
    mut fit: impl FnMut(i32) -> Option<L>,
    counted: impl Fn(&L) -> bool,
) -> Option<(L, i32)> {
    let offset = offset.clamp(0, length.max(0));
    let there = fit(length - offset);
    if offset == 0 {
        return there.map(|layout| (layout, 0));
    }
    if let Some(layout) = there.filter(&counted) {
        return Some((layout, offset));
    }
    let without = fit(length)?;
    if !counted(&without) {
        return Some((without, 0));
    }
    let mut fits = (without, 0);
    let mut short = offset;
    while short - fits.1 > 1 {
        let middle = fits.1 + (short - fits.1) / 2;
        match fit(length - middle).filter(&counted) {
            Some(layout) => fits = (layout, middle),
            None => short = middle,
        }
    }
    Some(fits)
}

/// Whether `layout` says what it leaves out: every reading shows, or the
/// mark counts the rest.
pub(super) fn counted(layout: &Layout) -> bool {
    layout.cut.is_empty() || layout.more.is_some()
}

/// Where the monitor lies, as the settings page offers its offset: pixels
/// at 100 % scale along the taskbar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reach {
    /// The side whose offset it takes: where it lies, the tray's where the
    /// taskbar's start has no room.
    pub side: TaskbarPlace,
    /// Down a vertical taskbar.
    pub vertical: bool,
    /// The offset it lies at: the side's, or less where the room ends
    /// first.
    pub offset: u16,
    /// The farthest offset with every reading shown; none where they do
    /// not all show even without one.
    pub whole: Option<u16>,
    /// The farthest offset with a reading shown.
    pub most: u16,
}

/// How far the monitor may go, device pixels along the taskbar: the length
/// of all its readings (`whole`, none where they were not laid out so), and
/// the farthest offset that leaves a reading shown and the rest counted
/// (`most`, `reach`).
pub(super) struct Lengths {
    pub whole: Option<i32>,
    pub most: i32,
}

impl Reach {
    /// The reach of a monitor `placed` on `side` at `scale`, as far as
    /// `lengths` say; `asked` is the side's offset as saved, kept as it is
    /// while the monitor lies there.
    pub(super) fn of(
        side: TaskbarPlace,
        vertical: bool,
        placed: &Placed,
        lengths: Lengths,
        asked: u16,
        scale: f32,
    ) -> Self {
        let logical = |pixels: i32| {
            (pixels.max(0) as f32 / scale)
                .floor()
                .min(f32::from(u16::MAX)) as u16
        };
        let whole = lengths
            .whole
            .filter(|whole| *whole <= placed.length)
            .map(|whole| logical(placed.length - whole));
        let most = logical(lengths.most).max(whole.unwrap_or(0));
        let offset = if placed.offset == (f32::from(asked) * scale).round() as i32 {
            asked
        } else {
            logical(placed.offset)
        };
        Self {
            side,
            vertical,
            offset,
            whole,
            most,
        }
    }
}

/// Where the monitor lies, while asked (`reach`); none while it shows
/// nowhere or before it worked that out.
static REACH: Mutex<Option<Reach>> = Mutex::new(None);
/// Until when the monitor works out its reach.
static WATCHED: Mutex<Option<Instant>> = Mutex::new(None);
/// How long one question keeps the reach worked out: longer than the page
/// goes without being drawn while it shows the live readings.
const WATCH: Duration = Duration::from_secs(5);

/// Where the monitor lies, and the monitor keeps working it out for a few
/// seconds more; whether it was working it out already. None while it shows
/// nowhere or has not worked it out yet.
pub(crate) fn watch() -> (Option<Reach>, bool) {
    let now = Instant::now();
    let watched = WATCHED
        .lock()
        .unwrap()
        .replace(now + WATCH)
        .is_some_and(|until| now < until);
    (*REACH.lock().unwrap(), watched)
}

/// Whether the monitor works out its reach now.
pub(super) fn watched(now: Instant) -> bool {
    WATCHED.lock().unwrap().is_some_and(|until| now < until)
}

/// Keeps the reach worked out, or none; whether it changed.
pub(super) fn note(reach: Option<Reach>) -> bool {
    let mut held = REACH.lock().unwrap();
    let changed = *held != reach;
    *held = reach;
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Readings 30 pixels each, as many as a length holds, and whether the
    /// mark (10 pixels) counts the rest after them: where it has no room,
    /// the first reading shows alone.
    fn readings(count: i32) -> impl FnMut(i32) -> Option<(i32, bool)> {
        move |length| {
            let all = (length / 30).min(count);
            let marked = ((length - 10) / 30).min(count - 1);
            match (all == count, marked > 0) {
                (true, _) => Some((count, false)),
                (false, true) => Some((marked, true)),
                (false, false) => Some((all, false)).filter(|(shown, _)| *shown > 0),
            }
        }
    }

    fn counted((shown, marked): &(i32, bool)) -> bool {
        *shown == 4 || *marked
    }

    #[test]
    fn an_offset_the_room_holds_is_kept_and_one_past_it_stops_at_the_room_end() {
        assert_eq!(reach(200, 50, readings(4), counted), Some(((4, false), 50)));
        // Room for two and the mark after the offset: they show.
        assert_eq!(
            reach(200, 130, readings(4), counted),
            Some(((2, true), 130))
        );
        // Room for one, not the mark: the farthest that leaves both.
        assert_eq!(
            reach(200, 165, readings(4), counted),
            Some(((1, true), 160))
        );
        assert_eq!(
            reach(200, 5000, readings(4), counted),
            Some(((1, true), 160))
        );
        // A room that never holds the mark: without an offset, as it fits.
        assert_eq!(reach(35, 20, readings(4), counted), Some(((1, false), 0)));
        // None even without: none.
        assert_eq!(reach(20, 0, readings(4), counted), None);
        assert_eq!(reach(20, 10, readings(4), counted), None);
        // A negative offset is none.
        assert_eq!(reach(200, -40, readings(4), counted), Some(((4, false), 0)));
    }

    #[test]
    fn the_reach_says_how_far_every_reading_and_one_still_show() {
        let placed = |length, offset| Placed {
            layout: Layout::default(),
            at: 0,
            length,
            offset,
        };
        let lengths = |whole| Lengths { whole, most: 540 };
        // At 150 %: 600 pixels of room, the readings 300 long, one and
        // the mark as far as 540 from the end.
        let reach = Reach::of(
            TaskbarPlace::Start,
            false,
            &placed(600, 36),
            lengths(Some(300)),
            24,
            1.5,
        );
        assert_eq!(
            reach,
            Reach {
                side: TaskbarPlace::Start,
                vertical: false,
                offset: 24,
                whole: Some(200),
                most: 360,
            }
        );
        // Stopped short of the offset asked: where it lies.
        let short = Reach::of(
            TaskbarPlace::Tray,
            false,
            &placed(600, 540),
            lengths(Some(300)),
            400,
            1.5,
        );
        assert_eq!((short.offset, short.whole), (360, Some(200)));
        // Readings longer than the room never all show.
        let long = Reach::of(
            TaskbarPlace::Tray,
            true,
            &placed(200, 0),
            Lengths {
                whole: Some(300),
                most: 140,
            },
            0,
            1.,
        );
        assert_eq!((long.whole, long.most), (None, 140));
    }
}
