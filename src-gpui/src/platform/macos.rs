//! macOS integration stays outside the GPUI view model.
//!
//! The window itself is GPUI's; this module binds it to the host and applies
//! the settings that need the platform. Tray, taskbar monitor and global
//! hotkey are not implemented for macOS yet: the calls that would set them up
//! do nothing here rather than pretending they succeeded.
use std::cell::RefCell;

use crate::{
    Options,
    native_runtime::{HWND, Host},
    sampler::{Control, WindowState},
};
use gpui_kit::gpui::{Subscription, WindowAppearance};
use gpui_kit::{App, Window};

thread_local! {
    /// The main window's appearance observer. GPUI cancels an observer when
    /// its subscription drops, so the handle stays alive for the window.
    static APPEARANCE: RefCell<Option<Subscription>> = const { RefCell::new(None) };
}

/// Whether an appearance AppKit reports is one of its dark ones.
fn follows_dark(appearance: WindowAppearance) -> bool {
    matches!(
        appearance,
        WindowAppearance::Dark | WindowAppearance::VibrantDark
    )
}

pub(crate) fn attach_window(host: &Host, options: &Options, window: &mut Window, cx: &mut App) {
    // The host's `NativeWindow` only needs a non-zero identity to report that
    // the main window exists. Nothing on macOS drives it through a handle.
    host.bind_window(HWND(1));
    crate::shell::note_system_dark(follows_dark(cx.window_appearance()));
    crate::shell::apply_theme(host, host.settings().get().theme);
    // AppKit reports the new appearance after the system's light or dark
    // setting changes: follow it while the theme is `System`.
    let follower = host.clone();
    let subscription = window.observe_window_appearance(move |_window, cx| {
        crate::shell::note_system_dark(follows_dark(cx.window_appearance()));
        crate::shell::sync_system_theme(&follower);
    });
    APPEARANCE.with(|slot| *slot.borrow_mut() = Some(subscription));
    host.app()
        .sampler
        .send(Control::SetWindowProbe(Box::new(|| WindowState::Shown)));
    if options.hidden {
        crate::shell::started_hidden(host.app().task_manager_start);
    }
}

pub(crate) fn keep_on_top(_host: &Host, _on: bool) {
    // A GPUI window level is set through the native view; not wired up yet.
}

pub(crate) fn supports_backdrop() -> bool {
    false
}

pub(crate) fn is_dark(theme: crate::settings::Theme, cx: &App) -> bool {
    // Keep the host's answer current for the paths that have no app handle.
    crate::shell::note_system_dark(follows_dark(cx.window_appearance()));
    crate::shell::dark(theme)
}

pub(crate) fn system_motion() -> bool {
    crate::shell::animations_enabled()
}

pub(crate) fn process_window(_pid: u32) -> Option<argus_core::app_windows::ProcessWindow> {
    None
}

pub(crate) fn start_window_picker(_host: &Host) {}

pub(crate) fn cancel_window_picker(_host: &Host) {}

pub(crate) fn double_click_time() -> std::time::Duration {
    // NSEvent's default; the system setting is read through AppKit later.
    std::time::Duration::from_millis(500)
}

pub(crate) const KERNEL_SENSORS_SUPPORTED: bool = false;
pub(crate) const INSTALLER_ARCH: &str = if cfg!(target_arch = "aarch64") {
    "arm64"
} else {
    "x64"
};

pub(crate) fn update_targets() -> [String; 2] {
    let platform = format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH);
    [platform.clone(), format!("{platform}-dmg")]
}

/// Describes why the current process cannot display windows. macOS sessions
/// started over SSH have no window server connection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct NonInteractiveSession;

impl NonInteractiveSession {
    pub(crate) fn session_label(&self) -> String {
        "unavailable".into()
    }

    pub(crate) fn station_flags_label(&self) -> String {
        "unavailable".into()
    }
}

impl std::fmt::Display for NonInteractiveSession {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("cannot open a window without a connection to the window server")
    }
}

pub(crate) fn require_interactive_desktop() -> Result<(), NonInteractiveSession> {
    Ok(())
}
