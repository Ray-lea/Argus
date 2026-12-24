//! Argus patch: when the fingers leave a touchpad.
//!
//! Direct Manipulation reports one manipulation from the first contact to the
//! end of its inertia, so upstream ended the scroll stream only when the
//! viewport was ready again: a lift that sets the content coasting looked like
//! the fingers still on the pad. GPUI's touch recognizer ends the stream at
//! the lift and again after its momentum (`gestures.rs`), and the overscroll
//! of `gpui-base` tells the momentum from the fingers by that first end.

use windows::Win32::Graphics::DirectManipulation::*;

/// Whether a status change is the fingers lifting off while the content
/// coasts on: running into inertia.
pub(crate) fn lifts_into_inertia(
    previous: DIRECTMANIPULATION_STATUS,
    current: DIRECTMANIPULATION_STATUS,
) -> bool {
    previous == DIRECTMANIPULATION_RUNNING && current == DIRECTMANIPULATION_INERTIA
}

#[cfg(test)]
mod tests {
    // Not `super::*`: it can bring `gpui::test`, which shadows `#[test]`.
    use super::lifts_into_inertia;
    use windows::Win32::Graphics::DirectManipulation::*;

    #[test]
    fn only_running_into_inertia_is_a_lift() {
        assert!(lifts_into_inertia(
            DIRECTMANIPULATION_RUNNING,
            DIRECTMANIPULATION_INERTIA
        ));
        // A lift without speed ends the manipulation, and the stream with it.
        assert!(!lifts_into_inertia(
            DIRECTMANIPULATION_RUNNING,
            DIRECTMANIPULATION_READY
        ));
        // Fingers back on the pad during inertia, and inertia running out.
        assert!(!lifts_into_inertia(
            DIRECTMANIPULATION_INERTIA,
            DIRECTMANIPULATION_RUNNING
        ));
        assert!(!lifts_into_inertia(
            DIRECTMANIPULATION_INERTIA,
            DIRECTMANIPULATION_READY
        ));
        assert!(!lifts_into_inertia(
            DIRECTMANIPULATION_READY,
            DIRECTMANIPULATION_RUNNING
        ));
    }
}
