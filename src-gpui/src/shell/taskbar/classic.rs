//! Space borrowed from Explorer's classic task-button window.

use super::{Geometry, Layout, Room, rect_of};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{
    GetParent, GetWindowInfo, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SetWindowPos,
    WINDOWINFO,
};

#[derive(Clone, Copy, PartialEq, Eq)]
struct Band {
    strip: HWND,
    tasks: HWND,
    axis: usize,
}

#[derive(Clone, Copy)]
struct Bounds {
    /// The strip's origin in screen pixels, and its client length along the axis.
    origin: i32,
    strip_length: i32,
    /// The buttons' top-left in the strip's client pixels, and their size.
    pos: [i32; 2],
    size: [i32; 2],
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
            strip_length: strip[axis + 2] - strip[axis],
            pos: [buttons[0] - strip[0], buttons[1] - strip[1]],
            size: [buttons[2] - buttons[0], buttons[3] - buttons[1]],
        })
    }

    fn set(self, bounds: Bounds, start: i32, length: i32) -> Option<Bounds> {
        let mut pos = bounds.pos;
        let mut size = bounds.size;
        let same_pos = pos[self.axis] == start;
        let same_size = size[self.axis] == length;
        if same_pos && same_size {
            return Some(bounds);
        }
        pos[self.axis] = start;
        size[self.axis] = length;
        let mut flags = SWP_NOZORDER | SWP_NOACTIVATE;
        if same_pos {
            flags |= SWP_NOMOVE;
        }
        if same_size {
            flags |= SWP_NOSIZE;
        }
        unsafe {
            let _ = SetWindowPos(self.tasks, None, pos[0], pos[1], size[0], size[1], flags);
        }
        // Explorer can accept only part of the requested change.
        self.bounds()
    }
}

#[derive(Clone, Copy)]
struct Reservation {
    band: Band,
    original_start: i32,
    original_length: i32,
    applied_start: i32,
    applied_length: i32,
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
        let current_start = bounds.pos[axis];
        let current_length = bounds.size[axis];
        let previous = self.reservation.filter(|saved| {
            saved.band == band
                && saved.applied_start == current_start
                && saved.applied_length == current_length
        });
        let saved = self.reservation.insert(previous.unwrap_or(Reservation {
            band,
            original_start: current_start,
            original_length: current_length,
            applied_start: current_start,
            applied_length: current_length,
            minimum: 1,
        }));
        let band_start = bounds.origin + saved.original_start - geometry.bar[axis];
        let capacity = (bounds.strip_length - saved.original_start).max(0);
        let band_end = band_start + saved.original_length.min(capacity);
        let zone_start = room.start.max(band_start);
        let zone_end = room.end.min(band_end);
        let gap = (4. * geometry.scale).round() as i32;

        // Normally one layout suffices. If Explorer imposes a minimum, fit the
        // readings once more within the space it actually granted.
        for _ in 0..2 {
            let available = if room.at_end {
                zone_end - room.start.max(band_start + saved.minimum + gap)
            } else {
                zone_end.min(band_end - saved.minimum - gap) - zone_start
            };
            let layout = fit(available)?;
            let length = [layout.width, layout.height][axis];
            let (at, wanted_start, wanted_length) = if room.at_end {
                let at = zone_end - length;
                (at, saved.original_start, at - gap - band_start)
            } else {
                let at = zone_start;
                let tasks_start = at + length + gap;
                (
                    at,
                    saved.original_start + (tasks_start - band_start),
                    band_end - tasks_start,
                )
            };
            bounds = band.set(bounds, wanted_start, wanted_length)?;
            if bounds.pos[axis] != wanted_start {
                if !room.at_end && bounds.pos[axis] == saved.original_start {
                    saved.applied_start = bounds.pos[axis];
                    saved.applied_length = bounds.size[axis];
                }
                return None;
            }
            saved.applied_start = bounds.pos[axis];
            saved.applied_length = bounds.size[axis];
            if saved.applied_length <= wanted_length {
                return Some((layout, at));
            }
            saved.minimum = saved.applied_length;
        }
        None
    }

    /// Restore only a span we still own. Retain a discovered minimum while
    /// hidden so a timer tick cannot shrink and restore the same buttons again.
    pub(super) fn restore(&mut self) {
        let Some(mut saved) = self.reservation.take() else {
            return;
        };
        if saved.applied_start != saved.original_start
            || saved.applied_length != saved.original_length
        {
            let Some(bounds) = saved.band.bounds() else {
                return;
            };
            if bounds.pos[saved.band.axis] != saved.applied_start
                || bounds.size[saved.band.axis] != saved.applied_length
            {
                return;
            }
            let max_length = (bounds.strip_length - saved.original_start).max(0);
            let length = saved.original_length.min(max_length);
            if saved.original_start != saved.applied_start || length > saved.applied_length {
                let Some(restored) = saved.band.set(bounds, saved.original_start, length) else {
                    return;
                };
                if restored.pos[saved.band.axis] != saved.original_start {
                    return;
                }
                saved.applied_start = restored.pos[saved.band.axis];
                saved.applied_length = restored.size[saved.band.axis];
            }
            saved.original_start = saved.applied_start;
            saved.original_length = saved.applied_length;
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
