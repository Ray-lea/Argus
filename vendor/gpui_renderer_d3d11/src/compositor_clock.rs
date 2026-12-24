//! Argus patch: the Windows 11 compositor clock, shared by the platform's
//! frame clock and the renderer's chart-layer policy.
use std::sync::LazyLock;

use windows::Win32::{
    Foundation::HANDLE,
    System::LibraryLoader::{GetModuleHandleW, GetProcAddress},
};
use windows::core::{s, w};

pub type CompositorClock = unsafe extern "system" fn(u32, *const HANDLE, u32) -> u32;

pub fn compositor_clock() -> Option<CompositorClock> {
    static CLOCK: LazyLock<Option<CompositorClock>> = LazyLock::new(|| unsafe {
        // The renderer already links dcomp.dll. Resolve the Windows 11 export
        // dynamically so the executable still loads on Windows 10.
        let module = GetModuleHandleW(w!("dcomp.dll")).ok()?;
        let entry = GetProcAddress(module, s!("DCompositionWaitForCompositorClock"))?;
        Some(std::mem::transmute::<
            unsafe extern "system" fn() -> isize,
            CompositorClock,
        >(entry))
    });
    *CLOCK
}

pub fn compositor_clock_available() -> bool {
    compositor_clock().is_some()
}
