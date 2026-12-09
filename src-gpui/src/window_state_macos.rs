//! Window placement on macOS.
//!
//! The frame is read from and written to AppKit directly: GPUI's window
//! bounds are converted from the display's coordinates, while the frame
//! Core Graphics uses round-trips exactly, including the title bar. The
//! placement lives in `preferences.json` (`argus_app::preferences`), as on
//! Windows; `rect` holds `[x, y, x + width, y + height]` in Cocoa screen
//! coordinates (y grows upward from the bottom of the primary display).
use std::path::PathBuf;
use std::sync::OnceLock;

use argus_app::preferences::WindowPlacement;
use gpui_kit::gpui::{App, Window};

use crate::macos_native;
use crate::native_runtime::HWND;

static FILE: OnceLock<PathBuf> = OnceLock::new();

/// Restores the saved placement and remembers where to save it again.
pub fn install(_window: &mut Window, _cx: &mut App, file: PathBuf) {
    if let Some(saved) = argus_app::preferences::window(&file) {
        let [x, y, width, height] = frame_of(saved);
        macos_native::set_main_window_frame([x, y, width, height]);
        // The saved frame is normally the zoomed one; only zoom when the
        // window does not already fill the screen.
        if saved.maximized {
            macos_native::zoom_main_window();
        }
    }
    let _ = FILE.set(file);
}

/// A hidden start shows at its created size on macOS.
pub fn prepare_show(_hwnd: HWND) {}

/// Saves the current placement (also before the process exits).
pub fn flush() {
    let Some(file) = FILE.get() else {
        return;
    };
    let Some(frame) = macos_native::main_window_frame() else {
        return;
    };
    let saved = placement_of(frame, macos_native::main_window_zoomed());
    if !saved.valid() {
        return;
    }
    if let Err(error) = argus_app::preferences::save_window(file, saved) {
        argus_core::diagnostics::warn("save window placement", argus_core::diagnostics::io(&error));
    }
}

fn placement_of(frame: [f64; 4], maximized: bool) -> WindowPlacement {
    let [x, y, width, height] = frame.map(|value| value.round() as i32);
    WindowPlacement {
        rect: [x, y, x + width, y + height],
        maximized,
    }
}

fn frame_of(placement: WindowPlacement) -> [f64; 4] {
    let [left, bottom, right, top] = placement.rect;
    [
        f64::from(left),
        f64::from(bottom),
        f64::from(right - left),
        f64::from(top - bottom),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_round_trip_through_the_placement() {
        let frame = [120.4, -40.6, 980.0, 720.0];
        let placement = placement_of(frame, true);
        assert_eq!(placement.rect, [120, -41, 1100, 679]);
        assert!(placement.valid());
        assert_eq!(frame_of(placement), [120.0, -41.0, 980.0, 720.0]);
        assert!(placement_of(frame, true).maximized);
    }
}
