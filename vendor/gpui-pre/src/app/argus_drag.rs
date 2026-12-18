//! Argus patch: an internal drag also ends when its button is no longer held
//! or when a window stops being active, not only on mouse up. A screenshot
//! tool that takes the foreground in the middle of a drag receives the mouse
//! up itself; the drag would otherwise go on following the pointer when it
//! comes back, with no button held.
use super::App;
use crate::{MouseMoveEvent, PlatformInput, Window};

impl App {
    /// How many internal drags this app has cancelled so far: a view that sees
    /// the count change between taking an item and letting it go knows the
    /// drag was not dropped, and can put the item back.
    pub fn cancelled_drags(&self) -> u64 {
        self.cancelled_drags
    }

    /// Ends the internal drag before `event` is dispatched when it is a move
    /// with no button held: the button went up where `window` could not see
    /// it. Dispatching first would let the drag listeners move the dragged
    /// item once more.
    pub(crate) fn end_released_drag(&mut self, event: &PlatformInput, window: &mut Window) {
        if let PlatformInput::MouseMove(MouseMoveEvent {
            pressed_button: None,
            ..
        }) = event
        {
            self.cancel_internal_drag(window);
        }
    }

    /// Ends the internal drag when `window` stops being active.
    pub(crate) fn end_drag_on_deactivation(&mut self, window: &mut Window) {
        self.cancel_internal_drag(window);
    }

    /// A drag the platform carries between windows or applications reports
    /// its own end; only a drag within the application is cancelled here.
    fn cancel_internal_drag(&mut self, window: &mut Window) {
        if self.platform_owned_drag.is_some() {
            return;
        }
        if self.stop_active_drag(window) {
            self.cancelled_drags = self.cancelled_drags.wrapping_add(1);
        }
    }
}
