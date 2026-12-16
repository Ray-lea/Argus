//! Argus patch: a window whose renderer cannot be created on the current
//! DirectX device opens on another device instead of failing, and every such
//! failure is logged with the step that failed.
//!
//! On a hybrid laptop the discrete card can be listed first while only the
//! integrated one drives the display; a driver there removed the device right
//! after it was created, every time the window opened (Argus issue 266). The
//! window then tries a fresh device on the same card once (a removal can be
//! transient), and after that leaves the adapter out for the rest of the
//! session: the next hardware adapter in the system's order, then the
//! software rasterizer. The devices made after that, those of device-loss
//! recovery included, avoid the adapters left out.
use std::{cell::RefCell, fmt, sync::Mutex, time::Duration};

use windows::Win32::Graphics::{
    Direct3D11::ID3D11Device,
    Dxgi::{DXGI_ADAPTER_FLAG_SOFTWARE, IDXGIAdapter1},
};

use super::DirectXDevices;
use super::adapter_selection::luid_key;

/// The step of creating a window's renderer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Stage {
    Devices,
    SwapChain,
    RenderTarget,
    Rasterizer,
    Globals,
    Pipelines,
    /// One drawing pipeline, by its label.
    Pipeline(&'static str),
    Composition,
}

impl Stage {
    fn key(self) -> &'static str {
        match self {
            Stage::Devices => "devices",
            Stage::SwapChain => "swap_chain",
            Stage::RenderTarget => "render_target",
            Stage::Rasterizer => "rasterizer",
            Stage::Globals => "globals",
            Stage::Pipelines => "pipelines",
            Stage::Pipeline(label) => label,
            Stage::Composition => "composition",
        }
    }
}

/// An error raised at `stage`. The chain keeps the original error after it.
#[derive(Debug)]
pub(crate) struct StageFailure {
    stage: Stage,
    source: anyhow::Error,
}

impl fmt::Display for StageFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.stage {
            Stage::Devices => f.write_str("Creating DirectX devices"),
            Stage::SwapChain => f.write_str("Creating swap chain"),
            Stage::RenderTarget => f.write_str("Creating render target"),
            Stage::Rasterizer => f.write_str("Creating rasterizer state"),
            Stage::Globals => f.write_str("Creating DirectX global elements"),
            Stage::Pipelines => f.write_str("Creating DirectX render pipelines"),
            Stage::Pipeline(label) => write!(f, "Creating {label}"),
            Stage::Composition => f.write_str("Creating DirectComposition"),
        }
    }
}

impl std::error::Error for StageFailure {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(self.source.as_ref())
    }
}

/// `map_err` for a step of renderer creation.
pub(crate) fn at<E: Into<anyhow::Error>>(stage: Stage) -> impl FnOnce(E) -> anyhow::Error {
    move |error| {
        anyhow::Error::new(StageFailure {
            stage,
            source: error.into(),
        })
    }
}

/// Context that marks an error from creating a window's renderer, the only
/// kind another device can cure.
#[derive(Clone, Copy, Debug)]
pub(crate) struct CreatingRenderer;

impl fmt::Display for CreatingRenderer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Creating DirectX renderer")
    }
}

/// The innermost step named in `error`.
fn stage_of(error: &anyhow::Error) -> Option<Stage> {
    let mut found = error.downcast_ref::<StageFailure>()?;
    while let Some(inner) = found.source.downcast_ref::<StageFailure>() {
        found = inner;
    }
    Some(found.stage)
}

pub(crate) fn is_swap_chain_stage(error: &anyhow::Error) -> bool {
    stage_of(error) == Some(Stage::SwapChain)
}

/// The first HRESULT in `error`'s chain.
pub(crate) fn hresult_of(error: &anyhow::Error) -> Option<u32> {
    error
        .chain()
        .find_map(|cause| cause.downcast_ref::<windows::core::Error>())
        .map(|error| error.code().0 as u32)
}

fn hex(code: Option<u32>) -> String {
    code.map_or_else(|| "none".into(), |code| format!("0x{code:08X}"))
}

/// Why the device was removed (`GetDeviceRemovedReason`), None while it works.
fn removed_reason(device: &ID3D11Device) -> Option<u32> {
    unsafe { device.GetDeviceRemovedReason() }
        .err()
        .map(|error| error.code().0 as u32)
}

/// How many displays the adapter drives. The discrete card of a hybrid laptop
/// that renders for the integrated one has none.
pub(crate) fn display_outputs(adapter: &IDXGIAdapter1) -> u32 {
    let mut count = 0;
    while unsafe { adapter.EnumOutputs(count) }.is_ok() {
        count += 1;
    }
    count
}

#[derive(Clone, Copy)]
struct Adapter {
    luid: u64,
    vendor_id: u32,
    device_id: u32,
    sub_sys_id: u32,
    software: bool,
}

impl Adapter {
    fn of(adapter: &IDXGIAdapter1) -> Option<Self> {
        let desc = unsafe { adapter.GetDesc1() }.ok()?;
        Some(Self {
            luid: luid_key(desc.AdapterLuid),
            vendor_id: desc.VendorId,
            device_id: desc.DeviceId,
            sub_sys_id: desc.SubSysId,
            software: desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0,
        })
    }

    /// The card, whichever of its listings: DXGI can list one card several
    /// times under different LUIDs (seen with virtual displays it renders for).
    fn card(&self) -> (u32, u32, u32) {
        (self.vendor_id, self.device_id, self.sub_sys_id)
    }
}

/// Logs why a renderer could not be created on `devices`: the step, its
/// HRESULT, the device's removal reason and the adapter, all numeric.
/// `during` is a fixed description of what was being done.
pub(crate) fn log_renderer_failure(
    during: &'static str,
    error: &anyhow::Error,
    devices: &DirectXDevices,
) -> bool {
    let stage = stage_of(error).map_or("unknown", Stage::key);
    let code = hresult_of(error);
    let removed = removed_reason(&devices.device).or_else(|| injected_removal(devices));
    if during.starts_with("device recovery") {
        type FailureKey = (&'static str, &'static str, Option<u32>, Option<u32>);
        static LAST_LOG: Mutex<Option<(FailureKey, std::time::Instant)>> = Mutex::new(None);
        let key = (during, stage, code, removed);
        let mut last = LAST_LOG.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((prev_key, at)) = *last
            && prev_key == key
            && at.elapsed() < Duration::from_secs(60)
        {
            return false;
        }
        *last = Some((key, std::time::Instant::now()));
    }
    let adapter = Adapter::of(&devices.adapter);
    log::warn!(
        target: "argus::graphics",
        "DirectX renderer creation failed; during={during}; stage={stage}; code={}; removed_reason={}; vendor_id=0x{:04X}; device_id=0x{:04X}; software={}; display_outputs={}",
        hex(code),
        hex(removed),
        adapter.map_or(0, |a| a.vendor_id),
        adapter.map_or(0, |a| a.device_id),
        adapter.is_some_and(|a| a.software),
        display_outputs(&devices.adapter),
    );
    true
}

/// Adapters (by LUID) whose devices could not draw a window. Every later
/// device of this process, a recovered one included, is made on another.
static EXCLUDED: Mutex<Vec<u64>> = Mutex::new(Vec::new());

pub(crate) fn excluded_adapters() -> Vec<u64> {
    EXCLUDED
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone()
}

fn exclude(luid: u64) {
    let mut excluded = EXCLUDED
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if !excluded.contains(&luid) {
        excluded.push(luid);
    }
}

/// Excludes a non-software adapter for the rest of this session so runtime
/// device-loss recovery can step down to the next hardware adapter or WARP.
/// Returns `false` when the adapter is already software, already excluded,
/// or cannot be identified.
pub(crate) fn exclude_adapter(adapter: &IDXGIAdapter1) -> bool {
    let Some(info) = Adapter::of(adapter) else {
        return false;
    };
    if info.software {
        return false;
    }
    let mut excluded = EXCLUDED
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if excluded.contains(&info.luid) {
        return false;
    }
    excluded.push(info.luid);
    drop(excluded);
    log::warn!(
        target: "argus::graphics",
        "DirectX adapter excluded after runtime recovery failure; vendor_id=0x{:04X}; device_id=0x{:04X}",
        info.vendor_id,
        info.device_id,
    );
    true
}

/// A removed device gets one more try on its card after this delay, the
/// time device-loss recovery leaves the system to settle.
const RETRY_DELAY: Duration = Duration::from_millis(350);
/// Bounds the attempts for one window whatever the adapters report. Each
/// failure leaves an adapter out, so the list runs out well before this.
const MAX_ATTEMPTS: u32 = 16;

#[derive(Debug, PartialEq, Eq)]
enum Next {
    RetrySame,
    Exclude,
    GiveUp,
}

fn next_step(removed: bool, retried: bool, attempts: u32) -> Next {
    if attempts >= MAX_ATTEMPTS {
        Next::GiveUp
    } else if removed && !retried {
        Next::RetrySame
    } else {
        Next::Exclude
    }
}

thread_local! {
    /// The devices the last window moved to, for the platform to adopt.
    static REPLACED: RefCell<Option<DirectXDevices>> = const { RefCell::new(None) };
}

/// The devices a window opened on this thread moved to, if it moved.
pub(crate) fn take_replacement() -> Option<DirectXDevices> {
    REPLACED.with(|replaced| replaced.borrow_mut().take())
}

/// The attempts of one window to find a device it can draw with.
#[derive(Default)]
pub(crate) struct Fallback {
    attempts: u32,
    /// Cards already given their second try, by `Adapter::card`.
    retried: Vec<(u32, u32, u32)>,
}

impl Fallback {
    /// The devices to create the window's renderer on after `error`, or None
    /// when `error` is not the renderer's or no device is left to try.
    pub(crate) fn replacement(
        &mut self,
        failed: &DirectXDevices,
        error: &anyhow::Error,
    ) -> Option<DirectXDevices> {
        error.downcast_ref::<CreatingRenderer>()?;
        log_renderer_failure("window creation", error, failed);
        let adapter = Adapter::of(&failed.adapter)?;
        let removed =
            removed_reason(&failed.device).is_some() || injected_removal(failed).is_some();
        let step = next_step(removed, self.retried.contains(&adapter.card()), self.attempts);
        self.attempts += 1;
        match step {
            Next::GiveUp => {
                log::warn!(
                    target: "argus::graphics",
                    "DirectX window renderer fallback stopped; attempts={}",
                    self.attempts - 1,
                );
                return None;
            }
            Next::RetrySame => {
                self.retried.push(adapter.card());
                log::info!(
                    target: "argus::graphics",
                    "DirectX window renderer retrying after device removal",
                );
                std::thread::sleep(RETRY_DELAY);
            }
            Next::Exclude => {
                exclude(adapter.luid);
                log::warn!(
                    target: "argus::graphics",
                    "DirectX adapter excluded for this session; vendor_id=0x{:04X}; device_id=0x{:04X}; software={}",
                    adapter.vendor_id,
                    adapter.device_id,
                    adapter.software,
                );
            }
        }
        match DirectXDevices::new() {
            Ok(devices) => {
                crate::ui_activity::mark(crate::ui_activity::Milestone::DeviceReady);
                log::info!(
                    target: "argus::graphics",
                    "DirectX window renderer moved to a replacement device",
                );
                REPLACED.with(|replaced| *replaced.borrow_mut() = Some(devices.clone()));
                Some(devices)
            }
            Err(error) => {
                log::warn!(
                    target: "argus::graphics",
                    "DirectX window renderer has no replacement device; code={}",
                    hex(hresult_of(&error)),
                );
                None
            }
        }
    }
}

/// Debug builds of isolated test instances (`--test`) only: with
/// `ARGUS_GPUI_TEST_FAIL_RENDERER=hardware`, creating a window's renderer on a
/// hardware adapter fails as on a removed device, so the fallback can be
/// exercised on any machine.
fn injection_enabled() -> bool {
    #[cfg(debug_assertions)]
    {
        static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *ENABLED.get_or_init(|| {
            std::env::var("ARGUS_GPUI_TEST_FAIL_RENDERER").is_ok_and(|value| value == "hardware")
                && std::env::args().any(|arg| arg == "--test")
        })
    }
    #[cfg(not(debug_assertions))]
    {
        false
    }
}

fn injected_removal(devices: &DirectXDevices) -> Option<u32> {
    use windows::Win32::Graphics::Dxgi::DXGI_ERROR_DEVICE_REMOVED;
    (injection_enabled() && Adapter::of(&devices.adapter).is_some_and(|a| !a.software))
        .then_some(DXGI_ERROR_DEVICE_REMOVED.0 as u32)
}

/// The failure injected before a window's renderer is created on `devices`.
pub(crate) fn injected_failure(devices: &DirectXDevices) -> anyhow::Result<()> {
    match injected_removal(devices) {
        Some(_) => Err(at(Stage::SwapChain)(windows::core::Error::from_hresult(
            windows::Win32::Graphics::Dxgi::DXGI_ERROR_DEVICE_REMOVED,
        ))),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::{CreatingRenderer, Next, Stage, at, hresult_of, next_step, stage_of};
    use crate::DirectXDevices;
    use anyhow::Context as _;
    use windows::Win32::Graphics::Dxgi::DXGI_ERROR_DEVICE_REMOVED;

    #[test]
    fn a_removed_device_is_retried_once_then_its_adapter_is_left_out() {
        assert_eq!(next_step(true, false, 0), Next::RetrySame);
        assert_eq!(next_step(true, true, 1), Next::Exclude);
        // A device that still works failed for good on that adapter.
        assert_eq!(next_step(false, false, 0), Next::Exclude);
        assert_eq!(next_step(true, false, super::MAX_ATTEMPTS), Next::GiveUp);
    }

    #[test]
    fn the_innermost_stage_and_the_hresult_are_found_through_contexts() {
        let removed = windows::core::Error::from_hresult(DXGI_ERROR_DEVICE_REMOVED);
        let error: anyhow::Result<()> = Err(at(Stage::SwapChain)(removed))
            .context("Creating DirectX resources")
            .map_err(at(Stage::Pipelines))
            .context(CreatingRenderer);
        let error = error.unwrap_err();
        assert!(error.downcast_ref::<CreatingRenderer>().is_some());
        assert_eq!(stage_of(&error), Some(Stage::SwapChain));
        assert_eq!(hresult_of(&error), Some(DXGI_ERROR_DEVICE_REMOVED.0 as u32));
        // The messages stay those of the steps.
        let text = format!("{error:#}");
        assert!(text.starts_with("Creating DirectX renderer: Creating DirectX render pipelines: Creating DirectX resources: Creating swap chain: "));

        let plain = anyhow::anyhow!("no step");
        assert_eq!(stage_of(&plain), None);
        assert_eq!(hresult_of(&plain), None);
    }

    #[test]
    fn a_left_out_adapter_is_not_chosen_again() {
        let first = DirectXDevices::create_avoiding(gpui::WindowsGraphicsRequest::Auto, &[])
            .expect("devices");
        let first = super::Adapter::of(&first.adapter).expect("adapter");
        let next = DirectXDevices::create_avoiding(gpui::WindowsGraphicsRequest::Auto, &[first.luid]);
        if first.software {
            // A machine without a graphics card has nothing else to offer.
            assert!(next.is_err());
            return;
        }
        // The software rasterizer is listed last, so another adapter is left.
        let next = super::Adapter::of(&next.expect("devices on another adapter").adapter);
        assert_ne!(next.expect("adapter").luid, first.luid);
        let software =
            DirectXDevices::create_avoiding(gpui::WindowsGraphicsRequest::Software, &[first.luid])
                .expect("software devices");
        assert!(super::Adapter::of(&software.adapter).expect("adapter").software);
    }
}
