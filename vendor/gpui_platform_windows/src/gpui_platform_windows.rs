#![cfg(target_os = "windows")]

// Argus patch: Argus's additions call the D3D11 renderer directly.
#[cfg(not(feature = "d3d11"))]
compile_error!("Argus's Windows platform needs the `d3d11` feature");

mod clipboard;
mod destination_list;
mod device_change;
mod dialog;
mod direct_manipulation;
mod direct_write;
mod dispatcher;
mod display;
mod events;
mod frame_clock;
mod graphics;
mod keyboard;
mod platform;
mod system_notifications;
mod system_settings;
mod touch;
mod util;
mod vsync;
mod window;
mod wrapper;

pub(crate) use clipboard::*;
pub(crate) use destination_list::*;
pub(crate) use direct_write::*;
pub(crate) use dispatcher::*;
pub(crate) use display::*;
pub(crate) use events::*;
pub(crate) use keyboard::*;
pub(crate) use platform::*;
pub(crate) use system_notifications::*;
pub(crate) use system_settings::*;
pub(crate) use util::*;
pub(crate) use vsync::*;
pub(crate) use window::*;
pub(crate) use wrapper::*;

// Argus patch: the renderer's host hooks, counters and probes, under the name
// the host uses for the Windows platform.
pub use gpui_renderer_d3d11::{
    memory_stats, presentation_candidate, probe_hwnd_presentation, ui_activity,
};
// Argus patch: the platform keeps the devices and runs their recovery.
pub(crate) use gpui_renderer_d3d11::directx_devices::{
    try_to_recover_devices, try_to_recover_from_device_lost_until,
};
pub(crate) use gpui_renderer_d3d11::compositor_clock::{
    compositor_running, frames_reach_compositor,
};
pub(crate) use gpui_renderer_d3d11::{
    DirectXDevices, PresentOutcome, device_fallback, directx_devices, frame_trace,
    is_device_lost_error,
};
pub use platform::WindowsPlatform;
// Argus patch: no window is drawn while nobody can see the desktop.
pub use frame_clock::{desktop_unseen, set_desktop_unseen};

pub(crate) use windows::Win32::Foundation::HWND;
