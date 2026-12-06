//! Argus patch: the delta of a `WM_MOUSEWHEEL`, in pages when the wheel is
//! set to scroll one screen at a time.
use gpui::{ScrollDelta, point};

/// What `SPI_GETWHEELSCROLLLINES` reports for "one screen at a time"
/// (WinUser.h's `WHEEL_PAGESCROLL`, `UINT_MAX`): a notch scrolls as a click
/// in the page region of a scroll bar does, not by that many lines.
const WHEEL_PAGESCROLL: u32 = u32::MAX;

/// The delta of `notches` (the wheel delta over `WHEEL_DELTA`) of an upright
/// wheel. `amount` is `SPI_GETWHEELSCROLLLINES`, or `SPI_GETWHEELSCROLLCHARS`
/// when Shift turns the wheel sideways. Taken as lines, the page setting
/// moved about 4.3 billion lines a notch: every scroller jumped to its end.
pub(super) fn wheel_delta(notches: f32, amount: u32, shift: bool) -> ScrollDelta {
    if shift {
        ScrollDelta::Lines(point(notches * amount as f32, 0.))
    } else if amount == WHEEL_PAGESCROLL {
        ScrollDelta::Pages(point(0., notches))
    } else {
        ScrollDelta::Lines(point(0., notches * amount as f32))
    }
}

#[cfg(test)]
mod tests {
    use super::{WHEEL_PAGESCROLL, wheel_delta};
    use gpui::ScrollDelta;

    fn parts(delta: ScrollDelta) -> (&'static str, f32, f32) {
        match delta {
            ScrollDelta::Lines(p) => ("lines", p.x, p.y),
            ScrollDelta::Pages(p) => ("pages", p.x, p.y),
            ScrollDelta::Pixels(p) => ("pixels", f32::from(p.x), f32::from(p.y)),
        }
    }

    #[test]
    fn a_notch_moves_the_set_lines() {
        assert_eq!(parts(wheel_delta(-1., 3, false)), ("lines", 0., -3.));
        assert_eq!(parts(wheel_delta(0.5, 3, false)), ("lines", 0., 1.5));
    }

    #[test]
    fn one_screen_at_a_time_moves_pages() {
        assert_eq!(
            parts(wheel_delta(-1., WHEEL_PAGESCROLL, false)),
            ("pages", 0., -1.)
        );
        // A high-resolution wheel's partial notch is part of a page.
        assert_eq!(
            parts(wheel_delta(0.25, WHEEL_PAGESCROLL, false)),
            ("pages", 0., 0.25)
        );
    }

    #[test]
    fn shift_moves_the_set_characters_sideways() {
        assert_eq!(parts(wheel_delta(1., 3, true)), ("lines", 3., 0.));
    }
}
