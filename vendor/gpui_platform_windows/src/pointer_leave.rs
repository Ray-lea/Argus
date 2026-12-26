//! Argus patch: the pointer leaving the window. Windows says only that its
//! tracking ended (`WM_MOUSELEAVE`, `WM_NCMOUSELEAVE`), also when the pointer
//! merely crosses between the client and non-client areas, and no move off
//! the window follows when the pointer leaves it quickly. GPUI kept the last
//! position inside, so whatever was under it stayed hovered.
use super::*;

/// Where GPUI's pointer goes once tracking ends, in client device pixels:
/// `None` while the pointer is still over the window (between its client and
/// non-client areas) or a press holds it, as the moves keep coming then.
/// Otherwise where it went, `at`, when that is off the client area, or just
/// off the area's corner when another window covers the area there or the
/// pointer cannot be found (`at` is `None`): over no part of the content.
pub(super) fn left_to(
    over_window: bool,
    captured: bool,
    at: Option<POINT>,
    client: RECT,
) -> Option<POINT> {
    if over_window || captured {
        return None;
    }
    let off = POINT {
        x: client.left - 1,
        y: client.top - 1,
    };
    Some(match at {
        Some(at)
            if at.x >= client.left
                && at.x < client.right
                && at.y >= client.top
                && at.y < client.bottom =>
        {
            off
        }
        Some(at) => at,
        None => off,
    })
}

impl WindowsWindowInner {
    /// Tracking has ended: if the pointer has left the window, moves GPUI's
    /// pointer off the client area, so that nothing stays hovered, and says
    /// that it left (`MouseExitEvent`), as the other platforms do.
    pub(super) fn dispatch_pointer_left(&self) {
        let hwnd = self.hwnd;
        let captured = unsafe { GetCapture() } == hwnd;
        let mut cursor = POINT::default();
        let found = !captured && unsafe { GetCursorPos(&mut cursor) }.is_ok();
        // `WindowFromPoint` asks this window's `WM_NCHITTEST`: a point it
        // leaves to the windows below (`HTTRANSPARENT`) is not over it.
        let over_window = found && {
            let under = unsafe { WindowFromPoint(cursor) };
            !under.is_invalid() && (under == hwnd || unsafe { GetAncestor(under, GA_ROOT) } == hwnd)
        };
        let at =
            (found && unsafe { ScreenToClient(hwnd, &mut cursor) }.as_bool()).then_some(cursor);
        let mut client = RECT::default();
        unsafe { GetClientRect(hwnd, &mut client) }.log_err();
        let Some(point) = left_to(over_window, captured, at, client) else {
            return;
        };
        let Some(mut func) = self.state.callbacks.input.take() else {
            return;
        };
        let position = logical_point(
            point.x as f32,
            point.y as f32,
            self.state.scale_factor.get(),
        );
        // A move back in at the same point is a real one.
        self.state.mouse_position.set(position);
        let modifiers = current_modifiers();
        func(PlatformInput::MouseMove(MouseMoveEvent {
            position,
            pressed_button: None,
            modifiers,
        }));
        func(PlatformInput::MouseExited(MouseExitEvent {
            position,
            pressed_button: None,
            modifiers,
        }));
        self.state.callbacks.input.set(Some(func));
    }
}

#[cfg(test)]
mod tests {
    use super::left_to;
    use windows::Win32::Foundation::{POINT, RECT};

    const CLIENT: RECT = RECT {
        left: 0,
        top: 0,
        right: 800,
        bottom: 600,
    };

    fn at(x: i32, y: i32) -> Option<POINT> {
        Some(POINT { x, y })
    }

    #[test]
    fn a_pointer_still_over_the_window_has_not_left() {
        // Into the non-client area (a resize edge, the caption) or back.
        assert_eq!(left_to(true, false, at(-3, 300), CLIENT), None);
        assert_eq!(left_to(true, false, at(400, 300), CLIENT), None);
    }

    #[test]
    fn a_press_holds_the_pointer() {
        // The window has the capture: the moves off it keep coming.
        assert_eq!(left_to(false, true, at(-200, 300), CLIENT), None);
    }

    /// Issue 728: the pointer left the list straight out of the window.
    #[test]
    fn a_pointer_that_left_goes_where_it_went() {
        assert_eq!(left_to(false, false, at(-40, 300), CLIENT), at(-40, 300));
        assert_eq!(left_to(false, false, at(820, 10), CLIENT), at(820, 10));
        assert_eq!(left_to(false, false, at(800, 600), CLIENT), at(800, 600));
    }

    #[test]
    fn a_pointer_over_a_window_in_front_goes_off_the_content() {
        // Another window covers the client area under the pointer.
        assert_eq!(left_to(false, false, at(400, 300), CLIENT), at(-1, -1));
        assert_eq!(left_to(false, false, at(0, 0), CLIENT), at(-1, -1));
        // Or the pointer cannot be found (a secure desktop).
        assert_eq!(left_to(false, false, None, CLIENT), at(-1, -1));
    }
}
