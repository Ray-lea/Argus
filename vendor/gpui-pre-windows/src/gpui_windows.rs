#![cfg(target_os = "windows")]

mod clipboard;
mod destination_list;
mod dialog;
mod direct_manipulation;
mod direct_write;
mod directx_atlas;
mod directx_devices;
mod directx_renderer;
mod dispatcher;
mod display;
mod events;
mod frame_clock;
mod frame_trace;
mod gpu_timing;
mod keyboard;
pub mod memory_stats;
mod platform;
mod presentation_probe;
mod system_notifications;
mod system_settings;
mod touch;
pub mod ui_activity;
mod util;
mod vsync;
mod window;
mod window_icon;
mod wrapper;

pub(crate) use clipboard::*;
pub(crate) use destination_list::*;
pub(crate) use direct_write::*;
pub(crate) use directx_atlas::*;
pub(crate) use directx_devices::*;
pub(crate) use directx_renderer::*;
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

pub use directx_devices::presentation_candidate;
pub use platform::WindowsPlatform;
pub use presentation_probe::probe_hwnd_presentation;

pub(crate) use windows::Win32::Foundation::HWND;
