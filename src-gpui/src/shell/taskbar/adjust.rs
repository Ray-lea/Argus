//! Moving the taskbar monitor along the taskbar by hand, from its panel's
//! "adjust" button: while the monitor is being moved (`Adjusting`), its
//! window covers the room it may lie in, drawn as a dashed band in the
//! accent with the monitor outlined in it (`compose`), and a drag along the
//! taskbar moves it, snapping to the room's edge and to the farthest offset
//! with every reading shown (`dragged`). The interface shows the offset in
//! a strip over the monitor (`Adjusted`) and keeps it once done; until then
//! the offset saved stays as it was.

use super::super::taskbar_draw::{Rgb, blend, fill, hex, rounded};
use super::offset::Reach;
use crate::settings::TaskbarPlace;

/// What the interface asks of the monitor being moved
/// (`Monitor::adjust`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Adjust {
    /// Begin: the monitor shows its room and follows a drag.
    Start,
    /// To an offset, pixels at 100 % scale (the strip's reset asks for 0).
    To(u16),
    /// By pixels farther from where it counts from (an arrow key), at most
    /// as far as a reading shows.
    By(i32),
    /// A test's drag: pressed on the monitor, moved this many pixels at
    /// 100 % scale along the taskbar (toward its end, right or down, above
    /// zero), and let go. Test instances receive no pointer of the system's.
    TestDrag(i32),
    /// End, keeping the offset the monitor was moved to until the settings
    /// bring it, or going back to the one saved.
    End { keep: bool },
}

/// The monitor being moved, as the interface shows it: where it may go and
/// lies (`Reach::offset`), how many readings it has no room for there,
/// whether it moved since it began, whether the pointer holds it, and the
/// taskbar it sits on (its top-level window), which a press on it makes the
/// foreground window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Adjusted {
    pub reach: Reach,
    pub cut: usize,
    pub moved: bool,
    pub held: bool,
    pub taskbar: isize,
}

/// The monitor being moved, on the monitor's thread.
#[derive(Default)]
pub(super) struct Adjusting {
    /// The side whose offset it changes: where it lay when it began, known
    /// once it was laid out.
    pub side: Option<TaskbarPlace>,
    /// The offset it lies at, pixels at 100 % scale.
    pub offset: u16,
    pub moved: bool,
    /// Where it may go, as last laid out.
    pub reach: Option<Reach>,
    /// The pointer pressed on the room: where along the taskbar, screen
    /// pixels, and the offset the monitor had then.
    pub grab: Option<(i32, u16)>,
}

/// Within how many pixels (at 100 % scale) a drag snaps to the room's edge
/// and to the farthest offset with every reading shown.
const SNAP: i32 = 6;

/// The offset `asked`, as a drag leaves it: within the room a reading shows
/// in, and on the room's edge or the farthest offset with every reading
/// shown when that near (`SNAP`).
pub(super) fn snapped(asked: i32, reach: &Reach) -> u16 {
    let asked = asked.clamp(0, i32::from(reach.most));
    if asked < SNAP {
        return 0;
    }
    match reach.whole.map(i32::from) {
        Some(whole) if (asked - whole).abs() < SNAP => whole as u16,
        _ => asked as u16,
    }
}

/// The offset a drag asks for: from `offset`, the pointer moved `moved`
/// device pixels along the taskbar at `scale` (toward its end above zero).
/// The tray's offset counts from the end, the start's from the start, the
/// start button's from its left edge (moving toward it narrows the gap).
pub(super) fn dragged(offset: u16, moved: i32, scale: f32, reach: &Reach) -> u16 {
    let along = (moved as f32 / scale.max(0.5)).round() as i32;
    let farther = match reach.side {
        TaskbarPlace::Tray | TaskbarPlace::StartButton => -along,
        TaskbarPlace::Start => along,
    };
    snapped(i32::from(offset) + farther, reach)
}

/// The offset `by` pixels farther than `offset`, at most as far as a
/// reading shows and never past the edge.
pub(super) fn nudged(offset: u16, by: i32, reach: &Reach) -> u16 {
    (i32::from(offset) + by).clamp(0, i32::from(reach.most)) as u16
}

/// The room a monitor `extent` pixels long, lying at `at` and `offset`
/// from where its offset counts from, may lie in: `length` long without
/// the offset (`Placed`), device pixels along the taskbar; where it starts,
/// and how long it is. At the tray's end it ends where the offset counts
/// from, else it starts there.
pub(super) fn band(at: i32, length: i32, offset: i32, at_end: bool, extent: i32) -> (i32, i32) {
    let start = if at_end {
        at + extent + offset - length
    } else {
        at - offset
    };
    (start, length.max(extent))
}

/// The room shown while the monitor is moved, and where in it the monitor
/// lies: device pixels, the monitor's corner from the room's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Band {
    pub size: [i32; 2],
    pub inner: [i32; 2],
}

/// The accent the room is drawn in (Windows' default, as the tray icon's),
/// with how strongly the room and the monitor in it are filled.
fn accent(light: bool) -> (Rgb, f32, f32) {
    if light {
        (hex(0x0067c0), 0.06, 0.1)
    } else {
        (hex(0x4cc2ff), 0.07, 0.12)
    }
}

/// Draws the room `band` into `out` (premultiplied BGRA), with the
/// monitor's image `monitor` (premultiplied BGRA, `size` pixels) at its
/// place: the room filled faintly in the accent inside a dashed line, the
/// monitor filled a little more and outlined. Across the taskbar the room
/// keeps clear of its edges, the monitor less so. Every pixel keeps a trace
/// of alpha, so that the whole room answers the pointer.
pub(super) fn compose(
    out: &mut Vec<u8>,
    band: Band,
    vertical: bool,
    monitor: &[u8],
    size: [i32; 2],
    light: bool,
    scale: f32,
) {
    let [width, height] = band.size;
    if width <= 0 || height <= 0 {
        out.clear();
        return;
    }
    let (color, room_fill, monitor_fill) = accent(light);
    let mut pixels = vec![[0f32; 4]; (width * height) as usize];
    let inset = |rect: [f32; 4], by: f32| {
        let [left, top, right, bottom] = rect;
        if vertical {
            [left + by, top, right - by, bottom]
        } else {
            [left, top + by, right, bottom - by]
        }
    };
    let radius = 6. * scale;
    let room = inset([0., 0., width as f32, height as f32], (4. * scale).round());
    fill(&mut pixels, width, room, radius, color, room_fill);
    dashes(&mut pixels, width, room, radius, scale, color);
    let [x, y] = band.inner;
    let shown = [
        x as f32,
        y as f32,
        (x + size[0]) as f32,
        (y + size[1]) as f32,
    ];
    let shown = inset(shown, (2. * scale).round());
    fill(&mut pixels, width, shown, radius, color, monitor_fill);
    if monitor.len() == (size[0] * size[1] * 4) as usize {
        for row in 0..size[1] {
            let to_y = y + row;
            if !(0..height).contains(&to_y) {
                continue;
            }
            for column in 0..size[0] {
                let to_x = x + column;
                if !(0..width).contains(&to_x) {
                    continue;
                }
                let from = ((row * size[0] + column) * 4) as usize;
                let [b, g, r, a] = [0, 1, 2, 3].map(|i| f32::from(monitor[from + i]) / 255.);
                let pixel = &mut pixels[(to_y * width + to_x) as usize];
                for (channel, value) in [r, g, b, a].into_iter().enumerate() {
                    pixel[channel] = value + pixel[channel] * (1. - a);
                }
            }
        }
    }
    ring(&mut pixels, width, shown, radius, 1.5 * scale, color);
    out.clear();
    out.reserve(pixels.len() * 4);
    for &[r, g, b, a] in &pixels {
        let byte = |v: f32| (v.clamp(0., 1.) * 255. + 0.5) as u8;
        out.extend([byte(b), byte(g), byte(r), byte(a).max(1)]);
    }
}

/// How much of the pixel at (x, y) the line `thickness` wide just inside
/// the rounded `rect` covers.
fn edge(x: f32, y: f32, rect: [f32; 4], radius: f32, thickness: f32) -> f32 {
    let [left, top, right, bottom] = rect;
    let inner = [
        left + thickness,
        top + thickness,
        right - thickness,
        bottom - thickness,
    ];
    let outer = rounded(x, y, rect, radius);
    let within = rounded(x, y, inner, (radius - thickness).max(0.));
    (outer - within).clamp(0., 1.)
}

/// Outlines the rounded `rect` of premultiplied `pixels`, `width` wide.
fn ring(
    pixels: &mut [[f32; 4]],
    width: i32,
    rect: [f32; 4],
    radius: f32,
    thickness: f32,
    color: Rgb,
) {
    each_pixel(pixels, width, rect, |pixel, x, y| {
        blend(pixel, color, edge(x, y, rect, radius, thickness));
    });
}

/// A dashed line just inside the rounded `rect`: dashes along its straight
/// sides, its corners whole.
fn dashes(
    pixels: &mut [[f32; 4]],
    width: i32,
    rect: [f32; 4],
    radius: f32,
    scale: f32,
    color: Rgb,
) {
    let [left, top, right, bottom] = rect;
    let thickness = scale.round().max(1.);
    let (dash, period) = (4. * scale, 7. * scale);
    each_pixel(pixels, width, rect, |pixel, x, y| {
        let across_x = x >= left + radius && x <= right - radius;
        let across_y = y >= top + radius && y <= bottom - radius;
        let on = match (across_x, across_y) {
            (true, _) => (x - left - radius).rem_euclid(period) < dash,
            (false, true) => (y - top - radius).rem_euclid(period) < dash,
            (false, false) => true,
        };
        if on {
            blend(pixel, color, 0.9 * edge(x, y, rect, radius, thickness));
        }
    });
}

/// Calls `paint` with each pixel of `rect` and its centre.
fn each_pixel(
    pixels: &mut [[f32; 4]],
    width: i32,
    rect: [f32; 4],
    mut paint: impl FnMut(&mut [f32; 4], f32, f32),
) {
    let height = pixels.len() as i32 / width.max(1);
    let [left, top, right, bottom] = rect;
    for y in (top.floor() as i32).max(0)..(bottom.ceil() as i32).min(height) {
        for x in (left.floor() as i32).max(0)..(right.ceil() as i32).min(width) {
            paint(
                &mut pixels[(y * width + x) as usize],
                x as f32 + 0.5,
                y as f32 + 0.5,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Band, Reach, band, compose, dragged, nudged, snapped};
    use crate::settings::TaskbarPlace;

    fn reach(side: TaskbarPlace, whole: Option<u16>, most: u16) -> Reach {
        Reach {
            side,
            vertical: false,
            offset: 0,
            whole,
            most,
        }
    }

    #[test]
    fn a_drag_stays_in_the_room_and_snaps_to_its_edge_and_to_where_every_reading_shows() {
        let tray = reach(TaskbarPlace::Tray, Some(200), 300);
        assert_eq!(snapped(-20, &tray), 0);
        assert_eq!(snapped(5, &tray), 0);
        assert_eq!(snapped(6, &tray), 6);
        assert_eq!(snapped(195, &tray), 200);
        assert_eq!(snapped(205, &tray), 200);
        assert_eq!(snapped(206, &tray), 206);
        assert_eq!(snapped(900, &tray), 300);
        // No offset shows every reading: only the edge snaps.
        assert_eq!(snapped(2, &reach(TaskbarPlace::Tray, None, 300)), 0);
        assert_eq!(snapped(198, &reach(TaskbarPlace::Tray, None, 300)), 198);
    }

    #[test]
    fn dragging_toward_the_tray_brings_the_monitor_nearer_it_and_toward_the_start_nearer_that() {
        let tray = reach(TaskbarPlace::Tray, Some(200), 300);
        let start = reach(TaskbarPlace::Start, Some(200), 300);
        // At 150 %, 60 pixels to the left are 40 at 100 %.
        assert_eq!(dragged(100, -60, 1.5, &tray), 140);
        assert_eq!(dragged(100, -60, 1.5, &start), 60);
        assert_eq!(dragged(100, 60, 1.5, &tray), 60);
        // Close to every reading shown: there; past it, on.
        assert_eq!(dragged(100, -97, 1., &tray), 200);
        assert_eq!(dragged(100, -150, 1., &tray), 250);
        // Beside the start button the gap counts from its left edge:
        // dragging toward it (right) narrows the gap, away widens it.
        let beside = reach(TaskbarPlace::StartButton, Some(200), 300);
        assert_eq!(dragged(100, 60, 1.5, &beside), 60);
        assert_eq!(dragged(100, -60, 1.5, &beside), 140);
        assert_eq!(dragged(100, 150, 1., &beside), 0);
    }

    #[test]
    fn a_nudge_stops_at_the_edge_and_where_one_reading_still_shows() {
        let tray = reach(TaskbarPlace::Tray, Some(200), 300);
        assert_eq!(nudged(3, -10, &tray), 0);
        assert_eq!(nudged(3, 1, &tray), 4);
        // Nudges do not snap.
        assert_eq!(nudged(198, 1, &tray), 199);
        assert_eq!(nudged(295, 10, &tray), 300);
    }

    #[test]
    fn the_band_covers_the_room_from_where_the_offset_counts() {
        // By the tray: the room ends 100 + 60 + 40 = 200 pixels on.
        assert_eq!(band(100, 500, 40, true, 60), (-300, 500));
        // At the start: it begins where the offset counts from.
        assert_eq!(band(140, 500, 40, false, 60), (100, 500));
        // A room shorter than the monitor (a reading cut) is as long as it.
        assert_eq!(band(140, 50, 0, false, 60), (140, 60));
    }

    #[test]
    fn the_monitor_is_drawn_where_it_lies_in_the_band_and_the_whole_band_answers_the_pointer() {
        // A monitor of 4 × 2 opaque white pixels, 10 pixels into a band of
        // 30 × 20.
        let monitor = vec![255u8; 4 * 2 * 4];
        let mut out = Vec::new();
        let band = Band {
            size: [30, 20],
            inner: [10, 9],
        };
        compose(&mut out, band, false, &monitor, [4, 2], false, 1.);
        assert_eq!(out.len(), 30 * 20 * 4);
        let pixel = |x: usize, y: usize| &out[(y * 30 + x) * 4..(y * 30 + x) * 4 + 4];
        assert_eq!(pixel(11, 9), [255, 255, 255, 255]);
        assert!(out.chunks(4).all(|pixel| pixel[3] >= 1));
        // The band shows: its fill tints the middle of the room.
        assert!(pixel(25, 10)[3] > 1);
        // Its line is dashed: along its top, some pixels are drawn
        // strongly and some only filled.
        let top = (6..24).map(|x| pixel(x, 4)[3]).collect::<Vec<_>>();
        let (least, most) = (top.iter().min().unwrap(), top.iter().max().unwrap());
        assert!(most - least > 100, "{top:?}");
    }
}
