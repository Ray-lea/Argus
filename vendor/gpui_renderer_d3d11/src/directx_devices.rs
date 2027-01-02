use anyhow::{Context, Result};
#[cfg(debug_assertions)]
use gpui_util::ResultExt;
use itertools::Itertools;
use windows::Win32::{
    Foundation::HMODULE,
    Graphics::{
        Direct3D::{
            D3D_DRIVER_TYPE_UNKNOWN, D3D_FEATURE_LEVEL, D3D_FEATURE_LEVEL_10_1,
            D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_11_1,
        },
        Direct3D11::{
            D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_CREATE_DEVICE_DEBUG,
            D3D11_FEATURE_D3D10_X_HARDWARE_OPTIONS, D3D11_FEATURE_DATA_D3D10_X_HARDWARE_OPTIONS,
            D3D11_SDK_VERSION, D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext,
        },
        Dxgi::{
            CreateDXGIFactory2, DXGI_ADAPTER_DESC1, DXGI_ADAPTER_FLAG_SOFTWARE,
            DXGI_CREATE_FACTORY_DEBUG, DXGI_CREATE_FACTORY_FLAGS, IDXGIAdapter1, IDXGIFactory6,
        },
    },
};
use windows::core::Interface;

#[path = "adapter_selection.rs"]
mod adapter_selection;
pub use adapter_selection::presentation_candidate;
pub use adapter_selection::{adapter_target, list_hardware_adapters, log_renderer_change};
#[path = "device_fallback.rs"]
pub mod device_fallback;

thread_local! {
    static QUIET_RECOVERY_LOGS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub(crate) fn recovery_logs_quiet() -> bool {
    QUIET_RECOVERY_LOGS.with(std::cell::Cell::get)
}

pub struct QuietRecoveryLogsGuard(bool);

impl QuietRecoveryLogsGuard {
    pub fn enter(quiet: bool) -> Self {
        let prev = QUIET_RECOVERY_LOGS.with(|flag| flag.replace(quiet));
        Self(prev)
    }
}

impl Drop for QuietRecoveryLogsGuard {
    fn drop(&mut self) {
        QUIET_RECOVERY_LOGS.with(|flag| flag.set(self.0));
    }
}

const DEVICE_RECOVERY_DELAYS_MS: &[u64] = &[0, 150, 200, 300, 400, 500, 600, 750, 900, 1000];

/// Sleeps for `duration` in short slices, returning `false` promptly when `stop`
/// is set so shutdown never waits on a multi-second GPU recovery backoff.
pub fn sleep_interruptible(
    duration: std::time::Duration,
    stop: &std::sync::atomic::AtomicBool,
) -> bool {
    let deadline = std::time::Instant::now() + duration;
    loop {
        if stop.load(std::sync::atomic::Ordering::Acquire) {
            return false;
        }
        let Some(remaining) = deadline.checked_duration_since(std::time::Instant::now()) else {
            return true;
        };
        std::thread::sleep(remaining.min(std::time::Duration::from_millis(50)));
    }
}

pub fn try_to_recover_devices<T>(
    stop: &std::sync::atomic::AtomicBool,
    mut f: impl FnMut() -> Result<T>,
) -> Result<T> {
    let mut last = None;
    for &delay_ms in DEVICE_RECOVERY_DELAYS_MS {
        if delay_ms > 0 && !sleep_interruptible(std::time::Duration::from_millis(delay_ms), stop) {
            return Err(anyhow::anyhow!(
                "DirectXDevices recovery interrupted by shutdown"
            ));
        }
        if stop.load(std::sync::atomic::Ordering::Acquire) {
            return Err(anyhow::anyhow!(
                "DirectXDevices recovery interrupted by shutdown"
            ));
        }
        match f() {
            Ok(value) => return Ok(value),
            Err(err) => last = Some(err),
        }
    }
    Err(last.unwrap())
        .context("DirectXDevices failed to recover from lost device after progressive backoff")
}

pub fn try_to_recover_from_device_lost_until<T>(
    stop: &std::sync::atomic::AtomicBool,
    mut f: impl FnMut() -> Result<T>,
) -> Result<T> {
    let mut last = None;
    for i in 0..5u64 {
        if i > 0 && !sleep_interruptible(std::time::Duration::from_millis(100 + i * 10), stop) {
            return Err(anyhow::anyhow!(
                "DirectXDevices recovery interrupted by shutdown"
            ));
        }
        if stop.load(std::sync::atomic::Ordering::Acquire) {
            return Err(anyhow::anyhow!(
                "DirectXDevices recovery interrupted by shutdown"
            ));
        }
        match f() {
            Ok(value) => return Ok(value),
            Err(err) => last = Some(err),
        }
    }
    Err(last.unwrap())
        .context("D3D11Renderer failed to recover from lost device after multiple attempts")
}

pub(crate) fn try_to_recover_from_device_lost<T>(mut f: impl FnMut() -> Result<T>) -> Result<T> {
    (0..5)
        .map(|i| {
            if i > 0 {
                // Add a small delay before retrying
                std::thread::sleep(std::time::Duration::from_millis(100 + i * 10));
            }
            f()
        })
        .find_or_last(Result::is_ok)
        .unwrap()
        .context("Failed to recover from lost DirectX device after multiple attempts")
}

#[derive(Clone)]
pub struct DirectXDevices {
    pub adapter: IDXGIAdapter1,
    pub(crate) dxgi_factory: IDXGIFactory6,
    pub device: ID3D11Device,
    pub device_context: ID3D11DeviceContext,
    /// The adapter request this device was created for. It is what the live
    /// request is compared with, not what was found: a system without the
    /// requested adapter keeps its fallback device instead of looking again on
    /// every frame.
    pub request: gpui::WindowsGraphicsRequest,
}

impl DirectXDevices {
    pub fn new() -> Result<Self> {
        Self::create_for_request(gpui::windows_graphics_request())
    }

    #[cfg(test)]
    pub(crate) fn create(software: bool) -> Result<Self> {
        Self::create_for_request(if software {
            gpui::WindowsGraphicsRequest::Software
        } else {
            gpui::WindowsGraphicsRequest::Auto
        })
    }

    pub(crate) fn create_for_request(request: gpui::WindowsGraphicsRequest) -> Result<Self> {
        Self::create_avoiding(request, &device_fallback::excluded_adapters())
    }

    /// Devices for `request` on none of the `excluded` adapters (LUIDs).
    pub(crate) fn create_avoiding(
        request: gpui::WindowsGraphicsRequest,
        excluded: &[u64],
    ) -> Result<Self> {
        let _stage = crate::ui_activity::enter(crate::ui_activity::Stage::Device);
        let debug_layer_available = check_debug_layer_available();
        let dxgi_factory =
            get_dxgi_factory(debug_layer_available).context("Creating DXGI factory")?;
        let selected = adapter_selection::select_adapter(
            &dxgi_factory,
            debug_layer_available,
            request,
            excluded,
        );
        let (adapter, device, device_context, feature_level) =
            selected.context("Getting DXGI adapter")?;
        match feature_level {
            D3D_FEATURE_LEVEL_11_1 => {
                log::info!("Created device with Direct3D 11.1 feature level.")
            }
            D3D_FEATURE_LEVEL_11_0 => {
                log::info!("Created device with Direct3D 11.0 feature level.")
            }
            D3D_FEATURE_LEVEL_10_1 => {
                log::info!("Created device with Direct3D 10.1 feature level.")
            }
            _ => unreachable!(),
        }

        Ok(Self {
            adapter,
            dxgi_factory,
            device,
            device_context,
            request,
        })
    }
}

#[inline]
fn check_debug_layer_available() -> bool {
    #[cfg(debug_assertions)]
    {
        use windows::Win32::Graphics::Dxgi::{DXGIGetDebugInterface1, IDXGIInfoQueue};

        unsafe { DXGIGetDebugInterface1::<IDXGIInfoQueue>(0) }
            .log_err()
            .is_some()
    }
    #[cfg(not(debug_assertions))]
    {
        false
    }
}

#[inline]
fn get_dxgi_factory(debug_layer_available: bool) -> Result<IDXGIFactory6> {
    let factory_flag = if debug_layer_available {
        DXGI_CREATE_FACTORY_DEBUG
    } else {
        #[cfg(debug_assertions)]
        log::warn!(
            "Failed to get DXGI debug interface. DirectX debugging features will be disabled."
        );
        DXGI_CREATE_FACTORY_FLAGS::default()
    };
    unsafe { Ok(CreateDXGIFactory2(factory_flag)?) }
}

#[inline]
pub(super) fn get_adapter(
    dxgi_factory: &IDXGIFactory6,
    debug_layer_available: bool,
    request: gpui::WindowsGraphicsRequest,
    software_only: bool,
    excluded: &[u64],
) -> Result<(
    IDXGIAdapter1,
    ID3D11Device,
    ID3D11DeviceContext,
    D3D_FEATURE_LEVEL,
)> {
    for adapter_index in 0.. {
        let adapter: IDXGIAdapter1 = unsafe { dxgi_factory.EnumAdapters(adapter_index)?.cast()? };
        let desc = unsafe { adapter.GetDesc1() };
        // The software rasterizer is listed after the hardware adapters.
        if !adapter_selection::matches_pass(desc.as_ref().ok(), software_only) {
            continue;
        }
        if adapter_selection::is_excluded(desc.as_ref().ok(), excluded) {
            if !recovery_logs_quiet() {
                log::info!(
                    target: "argus::graphics",
                    "DirectX adapter skipped; index={adapter_index}; vendor_id=0x{:04X}",
                    desc.as_ref().map_or(0, |desc| desc.VendorId),
                );
            }
            continue;
        }
        if let Ok(selected) =
            try_adapter(adapter_index, adapter, desc, request, debug_layer_available)
        {
            return Ok(selected);
        }
    }

    unreachable!()
}

pub(super) fn try_adapter(
    adapter_index: u32,
    adapter: IDXGIAdapter1,
    desc: windows::core::Result<DXGI_ADAPTER_DESC1>,
    request: gpui::WindowsGraphicsRequest,
    debug_layer_available: bool,
) -> Result<(
    IDXGIAdapter1,
    ID3D11Device,
    ID3D11DeviceContext,
    D3D_FEATURE_LEVEL,
)> {
    let quiet = recovery_logs_quiet();
    if !quiet && let Ok(desc) = desc {
        log::info!(
            target: "argus::graphics",
            "DirectX adapter initialization; index={adapter_index}; vendor_id=0x{:04X}; device_id=0x{:04X}; flags=0x{:08X}; software={}",
            desc.VendorId,
            desc.DeviceId,
            desc.Flags,
            adapter_selection::is_software(&desc),
        );
    }
    // Check to see whether the adapter supports Direct3D 11 and create
    // the device if it does.
    let mut context: Option<ID3D11DeviceContext> = None;
    let mut feature_level = D3D_FEATURE_LEVEL::default();
    log::info!(target: "argus_startup", "phase=graphics.device; instance={adapter_index}; begin");
    let result = get_device(
        &adapter,
        Some(&mut context),
        Some(&mut feature_level),
        debug_layer_available,
    );
    log::info!(target: "argus_startup", "phase=graphics.device; instance={adapter_index}; end; success={}", result.is_ok());
    match result {
        Ok(device) => {
            if !quiet {
                log::info!(
                    target: "argus::graphics",
                    "DirectX adapter selected; index={adapter_index}; {}; renderer=d3d11; feature_level=0x{:04X}; display_outputs={}",
                    adapter_selection::selection_details(request, desc.as_ref().ok()),
                    feature_level.0 as u32,
                    device_fallback::display_outputs(&adapter),
                );
            }
            Ok((adapter, device, context.unwrap(), feature_level))
        }
        Err(error) => {
            if !quiet {
                if let Some(error) = error.downcast_ref::<windows::core::Error>() {
                    log::warn!(
                        target: "argus::graphics",
                        "DirectX adapter initialization failed; index={adapter_index}; code=0x{:08X}",
                        error.code().0 as u32,
                    );
                } else {
                    log::warn!(
                        target: "argus::graphics",
                        "DirectX adapter initialization failed; index={adapter_index}; required feature unavailable",
                    );
                }
            }
            Err(error)
        }
    }
}

#[inline]
fn get_device(
    adapter: &IDXGIAdapter1,
    context: Option<*mut Option<ID3D11DeviceContext>>,
    feature_level: Option<*mut D3D_FEATURE_LEVEL>,
    debug_layer_available: bool,
) -> Result<ID3D11Device> {
    let mut device: Option<ID3D11Device> = None;
    let device_flags = if debug_layer_available {
        D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_DEBUG
    } else {
        D3D11_CREATE_DEVICE_BGRA_SUPPORT
    };
    unsafe {
        D3D11CreateDevice(
            adapter,
            D3D_DRIVER_TYPE_UNKNOWN,
            HMODULE::default(),
            device_flags,
            // 4x MSAA is required for Direct3D Feature Level 10.1 or better
            Some(&[
                D3D_FEATURE_LEVEL_11_1,
                D3D_FEATURE_LEVEL_11_0,
                D3D_FEATURE_LEVEL_10_1,
            ]),
            D3D11_SDK_VERSION,
            Some(&mut device),
            feature_level,
            context,
        )?;
    }
    let device = device.unwrap();
    let mut data = D3D11_FEATURE_DATA_D3D10_X_HARDWARE_OPTIONS::default();
    unsafe {
        device
            .CheckFeatureSupport(
                D3D11_FEATURE_D3D10_X_HARDWARE_OPTIONS,
                &mut data as *mut _ as _,
                std::mem::size_of::<D3D11_FEATURE_DATA_D3D10_X_HARDWARE_OPTIONS>() as u32,
            )
            .context("Checking GPU device feature support")?;
    }
    if data
        .ComputeShaders_Plus_RawAndStructuredBuffers_Via_Shader_4_x
        .as_bool()
    {
        Ok(device)
    } else {
        Err(anyhow::anyhow!(
            "Required feature StructuredBuffer is not supported by GPU/driver"
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::{DXGI_ADAPTER_FLAG_SOFTWARE, DirectXDevices};

    #[test]
    fn a_software_request_takes_the_software_adapter() {
        let devices = DirectXDevices::create(true).expect("software devices");
        assert_eq!(devices.request, gpui::WindowsGraphicsRequest::Software);
        let desc = unsafe { devices.adapter.GetDesc1() }.expect("adapter description");
        assert_ne!(desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32, 0);
        // The request is kept as made, whatever adapter the system offers first.
        assert_eq!(
            DirectXDevices::create(false).expect("devices").request,
            gpui::WindowsGraphicsRequest::Auto
        );
    }
}
