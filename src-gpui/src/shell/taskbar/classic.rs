//! Space borrowed from Explorer's classic task-button window.

use super::offset::{Placed, counted, reach};
use super::{Geometry, Layout, Room, rect_of};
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
    size: [i32; 2],
    /// The strip's length from its origin.
    strip: i32,
}

impl Bounds {
    /// Where the buttons end, relative to the strip's origin.
    fn end(&self, axis: usize) -> i32 {
        self.start + self.size[axis]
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
}

/// Where the buttons end, relative to their strip: as Explorer lays them
/// out, and as the monitor last left them.
#[derive(Clone, Copy)]
struct Reservation {
    band: Band,
    natural: i32,
    applied: i32,
    /// The shortest length Explorer has let the buttons take.
    minimum: i32,
    /// The length the monitor last wanted the buttons to take; none before
    /// it narrowed them, and once it gave the space back.
    asked: Option<i32>,
}

impl Reservation {
    /// Whether buttons ending at `end` are still as the monitor narrowed
    /// them: where it left them, or nearer there than their own end. Explorer
    /// can lay the narrowed buttons out a few pixels off; taken for their own
    /// length, that would narrow them again on every refresh until none are
    /// left. Laid out anew, they end about where they did before.
    fn owns(&self, end: i32) -> bool {
        end == self.applied || (end - self.applied).abs() < (end - self.natural).abs()
    }
}

/// The button span before and after our last resize, in its parent's pixels.
#[derive(Default)]
pub(super) struct ClassicSpace {
    reservation: Option<Reservation>,
}

impl ClassicSpace {
    /// Narrows the task buttons for a monitor in `room`, `offset` from the
    /// room's end (where the room ends first, as near it as a reading still
    /// fits: `offset::reach`), and says where the monitor lies; none where
    /// no reading fits.
    pub(super) fn place(
        &mut self,
        (strip, tasks): (HWND, HWND),
        geometry: &Geometry,
        room: Room,
        offset: i32,
        mut fit: impl FnMut(i32) -> Option<Layout>,
    ) -> Option<Placed> {
        let axis = usize::from(geometry.vertical());
        let band = Band { strip, tasks, axis };
        if self
            .reservation
            .is_some_and(|saved| saved.band.tasks != tasks)
        {
            self.clear();
        }
        let mut bounds = band.bounds()?;
        let ends = bounds.end(axis);
        let previous = self
            .reservation
            .filter(|saved| saved.band == band && saved.owns(ends));
        let saved = self.reservation.insert(previous.unwrap_or(Reservation {
            band,
            natural: ends,
            applied: ends,
            minimum: 1,
            asked: None,
        }));
        saved.applied = ends;
        let origin = bounds.origin - geometry.bar[axis];
        let start = origin + bounds.start;
        let end = room.end.min(origin + saved.natural.min(bounds.strip));
        let gap = (4. * geometry.scale).round() as i32;

        // Normally one layout suffices. If Explorer imposes a minimum, fit the
        // readings once more within the space it actually granted.
        for _ in 0..2 {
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
            // Buttons at most a gap shorter than asked still clear the
            // monitor: asked again, Explorer would only lay them out so again.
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
            if !saved.owns(bounds.end(axis)) {
                return;
            }
            saved.applied = bounds.end(axis);
            let length = saved.natural.min(bounds.strip) - bounds.start;
            if length > bounds.size[axis] {
                let Some(restored) = saved.band.resize(bounds, length) else {
                    return;
                };
                if restored.start != bounds.start {
                    return;
                }
                saved.applied = restored.end(axis);
            }
            saved.natural = saved.applied;
        }
        saved.asked = None;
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
