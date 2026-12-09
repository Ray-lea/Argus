//! Window motion on macOS.
//!
//! macOS does not fade a window through the Windows layered-window
//! transitions; GPUI's own window handling applies. The preference is kept so
//! the settings page and the interface's motion choice agree, and the fades
//! simply do not run.
use std::sync::atomic::{AtomicBool, Ordering};

use crate::native_runtime::HWND;

static ENABLED: AtomicBool = AtomicBool::new(false);

pub fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

pub fn changing_visibility() -> bool {
    false
}

pub fn is_leaving() -> bool {
    false
}

pub fn install(_hwnd: HWND, _changed: fn(HWND)) {}

pub fn set_enabled(_hwnd: Option<HWND>, enabled: bool) {
    ENABLED.store(enabled, Ordering::Relaxed);
}

pub fn show(_hwnd: HWND) {}

pub fn hide(_hwnd: HWND) {}
