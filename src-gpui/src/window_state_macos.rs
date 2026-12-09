//! Window placement on macOS.
//!
//! GPUI owns the window and keeps its own placement while it runs; this
//! build does not save the placement between runs yet. The functions exist so
//! the shared host compiles, and they do not pretend to have restored or
//! saved anything.
use std::path::PathBuf;

use crate::native_runtime::HWND;

/// Placement is not restored on macOS yet.
pub fn install(_hwnd: HWND, _file: PathBuf) {}

/// A hidden start shows at its created size on macOS.
pub fn prepare_show(_hwnd: HWND) {}

/// Placement is not saved on macOS yet.
pub fn flush() {}
