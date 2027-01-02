//! Where the tray's flyouts open: beside the icon, a gap away from the
//! taskbar, inside the work area of the icon's display; or beside a window
//! on the desktop (the desktop monitor's).
use serde::{Deserialize, Serialize};

/// The tray icon and its display, in physical pixels (left, top, right,
/// bottom), and the display's scale.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Anchor {
    pub icon: [i32; 4],
    pub work: [i32; 4],
    pub monitor: [i32; 4],
    pub scale: f32,
    /// The hidden icons flyout holding the icon, when it is there rather
    /// than on the taskbar.
    #[serde(default)]
    pub overflow: Option<Overflow>,
    /// A window on the desktop the flyout opens beside, rather than over
    /// the taskbar: the desktop monitor's, `icon` then being the part of it
    /// the flyout lines up with.
    #[serde(default)]
    pub aside: Option<[i32; 4]>,
}

/// The shell's flyout of hidden tray icons: a flyout of Argus opened from
/// it sits beside it rather than over it, and leaves it active, since it
/// closes when another window takes the foreground.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Overflow {
    pub rect: [i32; 4],
    /// Its window, `HWND` as a number.
    pub window: isize,
}

/// The side of the display the taskbar is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    Bottom,
    Top,
    Left,
    Right,
}

impl Anchor {
    /// The display edge nearest the icon: the taskbar's, wherever it is and
    /// whether or not it hides itself.
    pub fn edge(&self) -> Edge {
        let [left, top, right, bottom] = self.monitor;
        let beside = self.beside();
        let x = (beside[0] + beside[2]) / 2;
        let y = (beside[1] + beside[3]) / 2;
        [
            (bottom - y, Edge::Bottom),
            (y - top, Edge::Top),
            (x - left, Edge::Left),
            (right - x, Edge::Right),
        ]
        .into_iter()
        .min_by_key(|(distance, _)| *distance)
        .map_or(Edge::Bottom, |(_, edge)| edge)
    }

    /// A taskbar monitor moves with the taskbar when it hides. Position the
    /// adjustment strip beside its revealed position, not over the readings
    /// when the pointer brings the taskbar back.
    pub fn revealed_taskbar(mut self) -> Self {
        let [left, top, right, bottom] = self.monitor;
        let (axis, delta) = match self.edge() {
            Edge::Bottom => (1, (bottom - self.icon[3]).min(0)),
            Edge::Top => (1, (top - self.icon[1]).max(0)),
            Edge::Left => (0, (left - self.icon[0]).max(0)),
            Edge::Right => (0, (right - self.icon[2]).min(0)),
        };
        self.icon[axis] += delta;
        self.icon[axis + 2] += delta;
        self
    }

    /// What a flyout opens beside: the icon, or the hidden icons flyout
    /// holding it, which it leaves uncovered.
    fn beside(&self) -> [i32; 4] {
        self.overflow.map_or(self.icon, |overflow| overflow.rect)
    }

    /// The tallest a flyout fits in the work area, `gap` pixels inside it
    /// above and below: `place` keeps one no taller wholly inside.
    pub fn tallest(&self, gap: i32) -> i32 {
        let [_, top, _, bottom] = self.work;
        (bottom - top - 2 * gap).max(0)
    }

    /// The top-left corner of a flyout `width` × `height` pixels: `gap`
    /// pixels off the taskbar (or the hidden icons flyout, when the icon is
    /// in it), centred on the icon along the taskbar, and at least `gap`
    /// inside the work area.
    pub fn place(&self, width: i32, height: i32, gap: i32) -> (i32, i32) {
        let [left, top, right, bottom] = self.work;
        let [icon_left, icon_top, icon_right, icon_bottom] = self.beside();
        let centre_x = (icon_left + icon_right) / 2 - width / 2;
        let centre_y = (icon_top + icon_bottom) / 2 - height / 2;
        let (x, y) = match (self.aside, self.edge()) {
            (Some(window), _) => self.by_window(window, width, height, gap),
            (None, Edge::Bottom) => (centre_x, bottom.min(icon_top) - gap - height),
            (None, Edge::Top) => (centre_x, top.max(icon_bottom) + gap),
            (None, Edge::Left) => (left.max(icon_right) + gap, centre_y),
            (None, Edge::Right) => (right.min(icon_left) - gap - width, centre_y),
        };
        let fit = |value: i32, low: i32, high: i32, length: i32| {
            value.min(high - gap - length).max(low + gap)
        };
        (fit(x, left, right, width), fit(y, top, bottom, height))
    }

    /// Beside a window on the desktop (`aside`), `gap` pixels off it: under
    /// a strip (at least twice as wide as tall), or over it without room
    /// under it, centred on the part; on a panel's right, or its left
    /// without room on the right, level with the part's top.
    fn by_window(&self, window: [i32; 4], width: i32, height: i32, gap: i32) -> (i32, i32) {
        let [_, _, right, bottom] = self.work;
        let [window_left, window_top, window_right, window_bottom] = window;
        let [part_left, part_top, part_right, _] = self.icon;
        if window_right - window_left >= 2 * (window_bottom - window_top) {
            let x = (part_left + part_right) / 2 - width / 2;
            let under = window_bottom + gap;
            let y = if under + height <= bottom - gap {
                under
            } else {
                window_top - gap - height
            };
            (x, y)
        } else {
            let after = window_right + gap;
            let x = if after + width <= right - gap {
                after
            } else {
                window_left - gap - width
            };
            (x, part_top)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Anchor, Edge, Overflow};

    const MONITOR: [i32; 4] = [0, 0, 1920, 1080];

    fn anchor(icon: [i32; 4], work: [i32; 4]) -> Anchor {
        Anchor {
            icon,
            work,
            monitor: MONITOR,
            scale: 1.,
            overflow: None,
            aside: None,
        }
    }

    #[test]
    fn a_flyout_sits_over_the_taskbar_beside_the_icon() {
        // Bottom taskbar, icon left of the clock.
        let a = anchor([1700, 1040, 1724, 1072], [0, 0, 1920, 1032]);
        assert_eq!(a.edge(), Edge::Bottom);
        assert_eq!(a.place(200, 300, 12), (1612, 720));
        // Too near the right edge to centre: kept 12 px inside.
        let near = anchor([1860, 1040, 1884, 1072], [0, 0, 1920, 1032]);
        assert_eq!(near.place(360, 500, 12), (1548, 520));
        // In the hidden icons flyout above the taskbar: over the flyout,
        // centred on it, leaving it uncovered.
        let a = Anchor {
            overflow: Some(Overflow {
                rect: [1600, 876, 1756, 1032],
                window: 1,
            }),
            ..anchor([1700, 980, 1724, 1004], [0, 0, 1920, 1032])
        };
        assert_eq!(a.edge(), Edge::Bottom);
        assert_eq!(a.place(200, 300, 12), (1578, 564));
    }

    #[test]
    fn every_taskbar_edge_and_a_hidden_taskbar() {
        let a = anchor([1700, 8, 1724, 40], [0, 48, 1920, 1080]);
        assert_eq!(a.edge(), Edge::Top);
        assert_eq!(a.place(200, 300, 12), (1612, 60));
        let a = anchor([8, 900, 40, 924], [48, 0, 1920, 1080]);
        assert_eq!(a.edge(), Edge::Left);
        assert_eq!(a.place(200, 300, 12), (60, 762));
        let a = anchor([1880, 900, 1912, 924], [0, 0, 1872, 1080]);
        assert_eq!(a.edge(), Edge::Right);
        assert_eq!(a.place(200, 300, 12), (1660, 762));
        // An auto-hidden taskbar leaves the whole display as work area.
        let a = anchor([1700, 1040, 1724, 1072], MONITOR);
        assert_eq!(a.edge(), Edge::Bottom);
        assert_eq!(a.place(200, 300, 12), (1612, 728));
    }

    #[test]
    fn adjustment_strip_clears_the_revealed_auto_hidden_taskbar() {
        for (hidden, revealed) in [
            ([600, 1078, 1000, 1126], [600, 1032, 1000, 1080]),
            ([600, -46, 1000, 2], [600, 0, 1000, 48]),
            ([-46, 400, 2, 800], [0, 400, 48, 800]),
            ([1918, 400, 1966, 800], [1872, 400, 1920, 800]),
        ] {
            let a = anchor(hidden, MONITOR).revealed_taskbar();
            assert_eq!(a.icon, revealed);
            assert_eq!(
                a.place(200, 300, 12),
                anchor(revealed, MONITOR).place(200, 300, 12)
            );
            assert_eq!(a.revealed_taskbar(), a);
        }

        let a = anchor([600, 1040, 1000, 1072], [0, 0, 1920, 1032]);
        assert_eq!(a.revealed_taskbar(), a);
    }

    #[test]
    fn a_flyout_larger_than_the_room_keeps_its_top_left_inside() {
        let a = anchor([1700, 1040, 1724, 1072], [0, 0, 1920, 1032]);
        assert_eq!(a.place(400, 2000, 12), (1508, 12));
    }

    #[test]
    fn a_flyout_as_tall_as_the_work_area_allows_lies_wholly_inside_it() {
        let inside = |a: Anchor, width: i32| {
            let height = a.tallest(12);
            let (x, y) = a.place(width, height, 12);
            let [left, top, right, bottom] = a.work;
            x >= left + 12 && y >= top + 12 && x + width <= right - 12 && y + height <= bottom - 12
        };
        let bottom = anchor([1700, 1040, 1724, 1072], [0, 0, 1920, 1032]);
        assert_eq!(bottom.tallest(12), 1008);
        assert!(inside(bottom, 252));
        // Over the hidden icons flyout, it may cover the flyout instead.
        let overflow = Anchor {
            overflow: Some(Overflow {
                rect: [1600, 876, 1756, 1032],
                window: 1,
            }),
            ..anchor([1700, 980, 1724, 1004], [0, 0, 1920, 1032])
        };
        assert!(inside(overflow, 252));
        // Beside a taskbar on the left, and under one at the top.
        assert!(inside(anchor([8, 900, 40, 924], [48, 0, 1920, 1080]), 252));
        let top = anchor([1700, 8, 1724, 40], [0, 48, 1920, 1080]);
        assert_eq!(top.tallest(12), 1008);
        assert!(inside(top, 252));
    }

    #[test]
    fn beside_a_window_on_the_desktop() {
        let beside = |part, window| Anchor {
            aside: Some(window),
            ..anchor(part, [0, 0, 1920, 1032])
        };
        // A panel on the left: on its right, level with the group.
        let panel = [20, 100, 300, 600];
        assert_eq!(
            beside([26, 300, 294, 380], panel).place(400, 500, 12),
            (312, 300)
        );
        // On the right: on its left.
        let panel = [1600, 100, 1880, 600];
        assert_eq!(
            beside([1606, 300, 1874, 380], panel).place(400, 500, 12),
            (1188, 300)
        );
        // A group low down: the flyout rises to stay inside.
        assert_eq!(
            beside([1606, 800, 1874, 880], panel).place(400, 500, 12),
            (1188, 520)
        );
        // A strip at the top: under it, centred on the group.
        let strip = [100, 20, 1500, 100];
        assert_eq!(
            beside([300, 28, 500, 92], strip).place(400, 500, 12),
            (200, 112)
        );
        // At the bottom: over it.
        let strip = [100, 900, 1500, 980];
        assert_eq!(
            beside([300, 908, 500, 972], strip).place(400, 500, 12),
            (200, 388)
        );
    }
}
