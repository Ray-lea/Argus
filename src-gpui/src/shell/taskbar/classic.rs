//! Space borrowed from Explorer's classic task-button window: taken off the
//! buttons' end for a monitor by the tray, off their start for one at the
//! taskbar's start (the buttons moved along, keeping their end).

use super::Layout;
use super::geometry::{Geometry, Room, next_band, rect_of};
use super::offset::{Placed, counted, reach};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{
    GetParent, GetWindowInfo, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOZORDER, SetWindowPos, WINDOWINFO,
};

#[derive(Clone, Copy, PartialEq, Eq)]
struct Band {
    strip: HWND,
    tasks: HWND,
    axis: usize,
}

#[derive(Clone, Copy)]
struct Bounds {
    /// The strip's origin in screen pixels, and the buttons' start relative to it.
    origin: i32,
    start: i32,
    /// Where the buttons lie across the strip, relative to it.
    across: i32,
    size: [i32; 2],
    /// The strip's length from its origin.
    strip: i32,
}

impl Bounds {
    /// Where the buttons end, relative to the strip's origin.
    fn end(&self, axis: usize) -> i32 {
        self.start + self.size[axis]
    }

    /// Whether buttons laid out as `self`, asked shorter and read back as
    /// `after`, were kept longer than asked by a minimum of Explorer's own:
    /// shorter, though not as short as asked, in a strip as long as before.
    /// Otherwise Explorer laid them out anew meanwhile (as it does again and
    /// again while it starts, the tray filling in and the strip shortening
    /// as it does), or would not change them at all: asked once more before
    /// that is taken for its minimum, which leaves the monitor no room until
    /// the settings change.
    fn kept_shorter(&self, after: &Bounds, axis: usize) -> bool {
        after.strip == self.strip && after.size[axis] < self.size[axis]
    }
}

impl Band {
    fn bounds(self) -> Option<Bounds> {
        if unsafe { GetParent(self.tasks) }.ok()? != self.strip {
            return None;
        }
        let mut info = WINDOWINFO {
            cbSize: size_of::<WINDOWINFO>() as u32,
            ..Default::default()
        };
        unsafe { GetWindowInfo(self.strip, &mut info) }.ok()?;
        let strip = info.rcClient;
        let strip = [strip.left, strip.top, strip.right, strip.bottom];
        let buttons = rect_of(self.tasks)?;
        let axis = self.axis;
        Some(Bounds {
            origin: strip[axis],
            start: buttons[axis] - strip[axis],
            across: buttons[1 - axis] - strip[1 - axis],
            size: [buttons[2] - buttons[0], buttons[3] - buttons[1]],
            strip: strip[axis + 2] - strip[axis],
        })
    }

    fn resize(self, bounds: Bounds, length: i32) -> Option<Bounds> {
        let mut size = bounds.size;
        if size[self.axis] == length {
            return Some(bounds);
        }
        size[self.axis] = length;
        unsafe {
            let _ = SetWindowPos(
                self.tasks,
                None,
                0,
                0,
                size[0],
                size[1],
                SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
        // Explorer can accept only part of the requested change.
        self.bounds()
    }

    /// Lays the buttons from `start` to `end` along their strip, relative
    /// to it.
    fn span(self, bounds: Bounds, start: i32, end: i32) -> Option<Bounds> {
        let axis = self.axis;
        if bounds.start == start && bounds.end(axis) == end {
            return Some(bounds);
        }
        let mut size = bounds.size;
        size[axis] = end - start;
        let mut at = [bounds.across; 2];
        at[axis] = start;
        unsafe {
            let _ = SetWindowPos(
                self.tasks,
                None,
                at[0],
                at[1],
                size[0],
                size[1],
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
        self.bounds()
    }
}

/// Where the buttons' narrowed edge lies, relative to their strip: as
/// Explorer lays them out, and as the monitor last left it. By the tray
/// that is their end; at the taskbar's start, their start.
#[derive(Clone, Copy)]
struct Reservation {
    band: Band,
    /// Narrowed at their end (by the tray), else at their start.
    at_end: bool,
    natural: i32,
    applied: i32,
    /// Narrowed at their start: the farthest their end has reached since.
    /// Moved, the buttons end there again, so that another program
    /// shortening them at their end for a window of its own (as
    /// TrafficMonitor does by the tray whenever their length changes) takes
    /// its share once per move, not once more on every one.
    far: i32,
    /// The shortest length Explorer has let the buttons take.
    minimum: i32,
    /// The length (by the tray) or the start (at the taskbar's start) the
    /// monitor last wanted the buttons to take; none before it narrowed
    /// them, and once it gave the space back.
    asked: Option<i32>,
    /// By the tray: how much shorter than asked another program left the
    /// buttons, as last seen (`narrow_end`). Given back with the monitor's
    /// own share: a program that takes its share off whatever length it
    /// finds (TrafficMonitor) would take it once more each time the monitor
    /// goes, its own share counted in the buttons' length as the monitor
    /// found them, and the monitor, coming back, would lie that much further
    /// from the tray (#708).
    others: i32,
}

impl Reservation {
    /// Whether buttons whose narrowed edge lies at `edge` are still as the
    /// monitor narrowed them: where it left them, or nearer there than
    /// their own edge. Explorer can lay the narrowed buttons out a few
    /// pixels off; taken for their own length, that would narrow them again
    /// on every refresh until none are left. Laid out anew, they lie about
    /// where they did before.
    fn owns(&self, edge: i32) -> bool {
        edge == self.applied || (edge - self.applied).abs() < (edge - self.natural).abs()
    }

    /// The edge of `bounds` the monitor narrows.
    fn edge(&self, bounds: &Bounds) -> i32 {
        if self.at_end {
            bounds.end(self.band.axis)
        } else {
            bounds.start
        }
    }
}

/// The button span before and after our last resize, in its parent's pixels.
#[derive(Default)]
pub(super) struct ClassicSpace {
    reservation: Option<Reservation>,
}

impl ClassicSpace {
    /// Narrows the task buttons for a monitor in `room`, `offset` from the
    /// end of the room it lies at (where the room ends first, as near it as
    /// a reading still fits: `offset::reach`), and says where the monitor
    /// lies; none where no reading fits. By the tray (`Room::at_end`) the
    /// buttons give up their end; at the taskbar's start, their start.
    pub(super) fn place(
        &mut self,
        (strip, tasks): (HWND, HWND),
        geometry: &Geometry,
        room: Room,
        offset: i32,
        fit: impl FnMut(i32) -> Option<Layout>,
    ) -> Option<Placed> {
        let axis = usize::from(geometry.vertical());
        let band = Band { strip, tasks, axis };
        // Other buttons, or narrowed at their other edge: given back first.
        if self
            .reservation
            .is_some_and(|saved| saved.band.tasks != tasks || saved.at_end != room.at_end)
        {
            self.clear();
        }
        let gap = (4. * geometry.scale).round() as i32;
        if room.at_end {
            self.narrow_end(band, geometry, room, offset, gap, fit)
        } else {
            self.narrow_start(band, geometry, room, offset, gap, fit)
        }
    }

    /// The buttons' own place, kept or taken anew: the reservation saved,
    /// where they still lie as the monitor left them.
    fn reserve(&mut self, band: Band, bounds: &Bounds, at_end: bool) -> &mut Reservation {
        let fresh = Reservation {
            band,
            at_end,
            natural: 0,
            applied: 0,
            far: bounds.end(band.axis),
            minimum: 1,
            asked: None,
            others: 0,
        };
        let edge = fresh.edge(bounds);
        let previous = self
            .reservation
            .filter(|saved| saved.band == band && saved.at_end == at_end && saved.owns(edge));
        let saved = self.reservation.insert(previous.unwrap_or(Reservation {
            natural: edge,
            ..fresh
        }));
        saved.applied = edge;
        saved
    }

    fn narrow_end(
        &mut self,
        band: Band,
        geometry: &Geometry,
        room: Room,
        offset: i32,
        gap: i32,
        mut fit: impl FnMut(i32) -> Option<Layout>,
    ) -> Option<Placed> {
        let axis = band.axis;
        let mut bounds = band.bounds()?;
        let saved = self.reserve(band, &bounds, true);
        let mut retried = false;

        // Normally one layout suffices. If Explorer imposes a minimum, fit the
        // readings once more within the space it actually granted; if it laid
        // the buttons out anew meanwhile, ask once more first.
        for _ in 0..3 {
            let origin = bounds.origin - geometry.bar[axis];
            let start = origin + bounds.start;
            let end = room.end.min(origin + saved.natural.min(bounds.strip));
            let length = end - room.start.max(start + saved.minimum + gap);
            let (layout, offset) = reach(length, offset, &mut fit, counted)?;
            let at = end - offset - [layout.width, layout.height][axis];
            let wanted = at - gap - start;
            // Shorter still though the monitor wants no more length than
            // before: another program narrowed them for a window of its own
            // beside them, as TrafficMonitor does whenever their length
            // changes (#176). Left so: lengthened back, they would be
            // narrowed again at once, and flicker between the two.
            let claimed = bounds.size[axis] < wanted - gap
                && saved.asked.is_some_and(|asked| wanted <= asked);
            saved.asked = Some(wanted);
            saved.others = if claimed {
                wanted - bounds.size[axis]
            } else {
                0
            };
            // Buttons at most a gap shorter than asked still clear the
            // monitor: asked again, Explorer would only lay them out so again.
            let before = bounds;
            if !claimed && !(wanted - gap..=wanted).contains(&bounds.size[axis]) {
                let held = bounds.start;
                bounds = band.resize(bounds, wanted)?;
                if bounds.start != held {
                    return None;
                }
                saved.applied = bounds.end(axis);
            }
            if bounds.size[axis] <= wanted {
                return Some(Placed {
                    layout,
                    at,
                    length,
                    offset,
                });
            }
            if !retried && !before.kept_shorter(&bounds, axis) {
                retried = true;
                continue;
            }
            saved.minimum = bounds.size[axis];
        }
        None
    }

    /// As `narrow_end`, mirrored: the monitor lies a gap after where the
    /// buttons start as Explorer lays them out, and they start a gap after
    /// it, keeping their end.
    fn narrow_start(
        &mut self,
        band: Band,
        geometry: &Geometry,
        room: Room,
        offset: i32,
        gap: i32,
        mut fit: impl FnMut(i32) -> Option<Layout>,
    ) -> Option<Placed> {
        let axis = band.axis;
        let mut bounds = band.bounds()?;
        let ends = bounds.end(axis);
        let saved = self.reserve(band, &bounds, false);
        saved.far = saved.far.max(ends);
        let mut retried = false;

        for _ in 0..3 {
            let far = saved.far.min(bounds.strip);
            let origin = bounds.origin - geometry.bar[axis];
            let start = room.start.max(origin + saved.natural + gap);
            let end = room.end.min(origin + far);
            let length = end - saved.minimum - gap - start;
            let (layout, offset) = reach(length, offset, &mut fit, counted)?;
            let at = start + offset;
            // Where the buttons are to start, relative to their strip.
            let wanted = at + [layout.width, layout.height][axis] + gap - origin;
            // Starting further on still though the monitor wants them to
            // start no sooner than before: another program narrowed them
            // for a window of its own beside it, as TrafficMonitor does on
            // its left side whenever their length changes. Left so.
            let claimed =
                bounds.start > wanted + gap && saved.asked.is_some_and(|asked| wanted >= asked);
            saved.asked = Some(wanted);
            // Buttons starting at most a gap later than asked still clear
            // the monitor. Reaching past their strip, they hide their last
            // buttons: Explorer shortens the strip under them as the tray
            // fills in while it starts, and may leave them so.
            let moved = !claimed
                && (!(wanted..=wanted + gap).contains(&bounds.start) || bounds.end(axis) > far);
            let before = bounds;
            if moved {
                bounds = band.span(bounds, wanted, far)?;
                saved.applied = bounds.start;
            }
            // Moved, past where they ended: Explorer kept them longer.
            if bounds.start >= wanted && (!moved || bounds.end(axis) <= far) {
                return Some(Placed {
                    layout,
                    at,
                    length,
                    offset,
                });
            }
            if !retried && !before.kept_shorter(&bounds, axis) {
                retried = true;
                continue;
            }
            saved.minimum = bounds.size[axis];
        }
        None
    }

    /// Restore only a span we still own. Retain a discovered minimum while
    /// hidden so a timer tick cannot shrink and restore the same buttons again.
    pub(super) fn restore(&mut self) {
        let Some(mut saved) = self.reservation.take() else {
            return;
        };
        if saved.applied != saved.natural {
            let axis = saved.band.axis;
            let Some(bounds) = saved.band.bounds() else {
                return;
            };
            let edge = saved.edge(&bounds);
            if !saved.owns(edge) {
                return;
            }
            saved.applied = edge;
            if saved.at_end {
                // Another program's share too (`others`), as far as the
                // strip and its next band leave the buttons room.
                let room = next_band(saved.band.strip, saved.band.tasks, axis)
                    .map_or(bounds.strip, |next| {
                        (next[axis] - bounds.origin).min(bounds.strip)
                    });
                let own = saved.natural.min(bounds.strip);
                let end = own.max((saved.natural + saved.others).min(room));
                let length = end - bounds.start;
                if length > bounds.size[axis] {
                    let Some(restored) = saved.band.resize(bounds, length) else {
                        return;
                    };
                    if restored.start != bounds.start {
                        return;
                    }
                    saved.applied = restored.end(axis);
                }
            } else if edge > saved.natural {
                // Their end as it is, so that another program's shortening
                // stays theirs, but no further than where they reached
                // before the monitor moved them: Explorer can keep them
                // longer than asked (`minimum`).
                let end = bounds.end(axis).min(saved.far.min(bounds.strip));
                let Some(restored) = saved.band.span(bounds, saved.natural, end) else {
                    return;
                };
                saved.applied = restored.start;
            }
            saved.natural = saved.applied;
        }
        saved.asked = None;
        saved.others = 0;
        self.reservation = Some(saved);
    }

    pub(super) fn clear(&mut self) {
        self.restore();
        self.reservation = None;
    }

    pub(super) fn settings_changed(&mut self) {
        if let Some(saved) = &mut self.reservation {
            saved.minimum = 1;
        }
    }
}
