//! Exercise the real renderer in a disposable process before using a driver
//! that can terminate the process inside a Direct3D or presentation call.
use anyhow::{Result, ensure};
use gpui::{
    Bounds, ContentMask, DevicePixels, Quad, ScaledPixels, Scene, WindowBackgroundAppearance,
    point, size,
};
use windows::{
    Win32::{
        Foundation::HWND,
        Graphics::Dxgi::DXGI_ADAPTER_FLAG_SOFTWARE,
        UI::WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_POPUP,
        },
    },
    core::w,
};

use crate::{D3D11Renderer, DirectXDevices, FontRenderingParams, PresentOutcome};

/// DirectWrite's default text settings, for renderers that draw no text the
/// user reads: this probe and the renderer's own tests.
pub(crate) fn plain_font_params() -> FontRenderingParams {
    FontRenderingParams {
        gamma_ratios: gpui::get_gamma_correction_ratios(1.8),
        grayscale_enhanced_contrast: 1.0,
        subpixel_enhanced_contrast: 0.5,
        is_bgr: false,
    }
}

/// Runs only in a fresh probe process. Never count a WARP fallback as a
/// driver success.
pub fn probe_hwnd_presentation(luid: u64) -> Result<()> {
    static TARGET: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    ensure!(TARGET.set(luid).is_ok());
    gpui::register_windows_graphics_filter(|_, _, id| TARGET.get() == Some(&id));
    ensure!(gpui::request_windows_opaque_window());
    let devices = DirectXDevices::new()?;
    let desc = unsafe { devices.adapter.GetDesc1()? };
    let actual =
        (u64::from(desc.AdapterLuid.HighPart as u32) << 32) | u64::from(desc.AdapterLuid.LowPart);
    ensure!(actual == luid && desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 == 0);
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
            w!("STATIC"),
            None,
            WS_POPUP,
            0,
            0,
            800,
            600,
            None,
            None,
            None,
            None,
        )?
    };
    let result = draw(hwnd, &devices);
    unsafe { DestroyWindow(hwnd)? };
    result
}

fn draw(hwnd: HWND, devices: &DirectXDevices) -> Result<()> {
    let mut renderer = D3D11Renderer::new(hwnd, devices, false, plain_font_params(), Default::default())?;
    for (width, height) in [(800, 600), (960, 640)] {
        renderer.try_resize(size(DevicePixels(width), DevicePixels(height)))?;
        let mut presented = 0;
        for _ in 0..12 {
            let bounds = Bounds::new(
                point(ScaledPixels(8. * presented as f32), ScaledPixels(0.)),
                size(ScaledPixels(400.), ScaledPixels(300.)),
            );
            let mut scene = Scene::default();
            scene.insert_primitive(Quad {
                bounds,
                content_mask: ContentMask { bounds },
                background: gpui::white().into(),
                ..Default::default()
            });
            scene.finish();
            scene.force_full_redraw.set(true);
            if matches!(
                renderer.draw(&scene, WindowBackgroundAppearance::Opaque)?,
                PresentOutcome::Presented
            ) {
                presented += 1;
                if presented == 3 {
                    break;
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(16));
        }
        ensure!(presented == 3);
    }
    unsafe { devices.device.GetDeviceRemovedReason()? };
    Ok(())
}
