//! Space borrowed from Explorer's classic task-button window.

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
    /// Space from the start of the buttons to the end of their strip.
    capacity: i32,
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
            capacity: strip[axis + 2] - buttons[axis],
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

#[derive(Clone, Copy)]
struct Reservation {
    band: Band,
    start: i32,
    original: i32,
    applied: i32,
    minimum: i32,
}

/// The button span before and after our last resize, in its parent's pixels.
#[derive(Default)]
pub(super) struct ClassicSpace {
    reservation: Option<Reservation>,
}

impl ClassicSpace {
    pub(super) fn place(
        &mut self,
        (strip, tasks): (HWND, HWND),
        geometry: &Geometry,
        room: Room,
        mut fit: impl FnMut(i32) -> Option<Layout>,
    ) -> Option<(Layout, i32)> {
        let axis = usize::from(geometry.vertical());
        let band = Band { strip, tasks, axis };
        if self
            .reservation
            .is_some_and(|saved| saved.band.tasks != tasks)
        {
            self.clear();
        }
        let mut bounds = band.bounds()?;
        let current = bounds.size[axis];
        let previous = self.reservation.filter(|saved| {
            saved.band == band && saved.start == bounds.start && saved.applied == current
        });
        let saved = self.reservation.insert(previous.unwrap_or(Reservation {
            band,
            start: bounds.start,
            original: current,
            applied: current,
            minimum: 1,
        }));
        let start = bounds.origin + bounds.start - geometry.bar[axis];
        let end = room.end.min(start + saved.original.min(bounds.capacity));
        let gap = (4. * geometry.scale).round() as i32;

        // Normally one layout suffices. If Explorer imposes a minimum, fit the
        // readings once more within the space it actually granted.
        for _ in 0..2 {
            let available = end - room.start.max(start + saved.minimum + gap);
            let layout = fit(available)?;
            let at = end - [layout.width, layout.height][axis];
            let wanted = at - gap - start;
            bounds = band.resize(bounds, wanted)?;
            if bounds.start != saved.start {
                return None;
            }
            saved.applied = bounds.size[axis];
            if saved.applied <= wanted {
                return Some((layout, at));
            }
            saved.minimum = saved.applied;
        }
        None
    }

    /// Restore only a span we still own. Retain a discovered minimum while
    /// hidden so a timer tick cannot shrink and restore the same buttons again.
    pub(super) fn restore(&mut self) {
        let Some(mut saved) = self.reservation.take() else {
            return;
        };
        if saved.applied != saved.original {
            let Some(bounds) = saved.band.bounds() else {
                return;
            };
            if bounds.start != saved.start || bounds.size[saved.band.axis] != saved.applied {
                return;
            }
            let length = saved.original.min(bounds.capacity);
            if length > saved.applied {
                let Some(restored) = saved.band.resize(bounds, length) else {
                    return;
                };
                if restored.start != saved.start {
                    return;
                }
                saved.applied = restored.size[saved.band.axis];
            }
            saved.original = saved.applied;
        }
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
