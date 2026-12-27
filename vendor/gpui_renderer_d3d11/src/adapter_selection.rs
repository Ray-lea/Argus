//! Argus patch: hardware graphics adapter enumeration and preferred-adapter
//! selection for Direct3D 11.
use std::collections::HashSet;

use anyhow::Result;
use windows::Wdk::Graphics::Direct3D::{
    D3DKMT_ADAPTERADDRESS, D3DKMT_ADAPTERTYPE, D3DKMT_CLOSEADAPTER, D3DKMT_OPENADAPTERFROMLUID,
    D3DKMT_QUERYADAPTERINFO, D3DKMTCloseAdapter, D3DKMTOpenAdapterFromLuid, D3DKMTQueryAdapterInfo,
    KMTQAITYPE_ADAPTERADDRESS, KMTQAITYPE_ADAPTERTYPE, KMTQUERYADAPTERINFOTYPE,
};
use windows::Win32::{
    Foundation::LUID,
    Graphics::{
        Direct3D::D3D_FEATURE_LEVEL,
        Direct3D11::{ID3D11Device, ID3D11DeviceContext},
        Dxgi::{
            CreateDXGIFactory1, DXGI_ADAPTER_DESC1, IDXGIAdapter1, IDXGIFactory1, IDXGIFactory6,
        },
    },
};

use super::{DXGI_ADAPTER_FLAG_SOFTWARE, get_adapter, try_adapter};

fn query_kmt<T>(handle: u32, kind: KMTQUERYADAPTERINFOTYPE, data: &mut T) -> bool {
    let mut query = D3DKMT_QUERYADAPTERINFO {
        hAdapter: handle,
        Type: kind,
        pPrivateDriverData: (data as *mut T).cast(),
        PrivateDriverDataSize: std::mem::size_of::<T>() as u32,
    };
    unsafe { D3DKMTQueryAdapterInfo(&mut query) }.is_ok()
}

/// Kernel-reported adapter flags and PCI bus/device/function. Answered by
/// `dxgkrnl` without waking an idle discrete adapter in D3.
fn adapter_kernel_info(luid: LUID) -> (bool, Option<(u32, u32, u32)>) {
    let mut open = D3DKMT_OPENADAPTERFROMLUID {
        AdapterLuid: luid,
        hAdapter: 0,
    };
    if unsafe { D3DKMTOpenAdapterFromLuid(&mut open) }.is_err() {
        return (true, None);
    }
    let mut kind = D3DKMT_ADAPTERTYPE::default();
    let render_hardware = if query_kmt(open.hAdapter, KMTQAITYPE_ADAPTERTYPE, &mut kind) {
        let bits = unsafe { kind.Anonymous.Value };
        let render = bits & 0x1 != 0;
        let software = bits & 0x4 != 0;
        let compute_only = bits & 0x800 != 0;
        render && !software && !compute_only
    } else {
        true
    };
    let mut address = D3DKMT_ADAPTERADDRESS::default();
    let pci = query_kmt(open.hAdapter, KMTQAITYPE_ADAPTERADDRESS, &mut address).then_some((
        address.BusNumber,
        address.DeviceNumber,
        address.FunctionNumber,
    ));
    let _ = unsafe {
        D3DKMTCloseAdapter(&D3DKMT_CLOSEADAPTER {
            hAdapter: open.hAdapter,
        })
    };
    (render_hardware, pci)
}

// The display and render-only variants of the Basic Render Driver can share IDs.
pub(super) fn is_software(desc: &DXGI_ADAPTER_DESC1) -> bool {
    desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0
}

pub(super) fn matches_pass(desc: Option<&DXGI_ADAPTER_DESC1>, software_only: bool) -> bool {
    !software_only || desc.is_some_and(is_software)
}

fn target_of(desc: &DXGI_ADAPTER_DESC1) -> (bool, gpui::WindowsAdapterTarget) {
    let (render_hardware, pci) = adapter_kernel_info(desc.AdapterLuid);
    (
        render_hardware && !is_software(desc),
        gpui::WindowsAdapterTarget {
            vendor_id: desc.VendorId,
            device_id: desc.DeviceId,
            sub_sys_id: Some(desc.SubSysId),
            pci,
        },
    )
}

fn adapter_name(description: &[u16]) -> String {
    let end = description
        .iter()
        .position(|&c| c == 0)
        .unwrap_or(description.len());
    let text = String::from_utf16_lossy(&description[..end])
        .trim()
        .to_owned();
    if text.is_empty() { "GPU".into() } else { text }
}

pub(super) fn luid_key(luid: LUID) -> u64 {
    (u64::from(luid.HighPart as u32) << 32) | u64::from(luid.LowPart)
}

/// The host may know that entering a driver is unsafe even before the first
/// device is created. Always keep the software rasterizer as a fallback.
fn compatible(desc: &DXGI_ADAPTER_DESC1) -> bool {
    is_software(desc)
        || gpui::windows_graphics_adapter_allowed(
            desc.VendorId,
            desc.DeviceId,
            luid_key(desc.AdapterLuid),
        )
}

/// Check both the process-wide driver filter and failed window devices.
pub(super) fn is_excluded(desc: Option<&DXGI_ADAPTER_DESC1>, excluded: &[u64]) -> bool {
    desc.is_some_and(|desc| excluded.contains(&luid_key(desc.AdapterLuid)) || !compatible(desc))
}

pub fn adapter_target(adapter: &IDXGIAdapter1) -> Option<gpui::WindowsAdapterTarget> {
    let desc = unsafe { adapter.GetDesc1() }.ok()?;
    Some(target_of(&desc).1)
}

/// Predict only the first candidate. Calling the compatibility filter here
/// would recursively start the very probe the host is preparing. Selection
/// still validates the actual adapter, including after a topology change.
pub fn presentation_candidate(request: gpui::WindowsGraphicsRequest) -> Option<(u32, u64)> {
    let factory = unsafe { CreateDXGIFactory1::<IDXGIFactory1>() }.ok()?;
    let mut targets = Vec::new();
    let mut luids = Vec::new();
    for index in 0.. {
        let Ok(adapter) = (unsafe { factory.EnumAdapters1(index) }) else {
            break;
        };
        let desc = unsafe { adapter.GetDesc1() }.ok()?;
        let luid = luid_key(desc.AdapterLuid);
        match request {
            gpui::WindowsGraphicsRequest::Auto => return Some((desc.VendorId, luid)),
            gpui::WindowsGraphicsRequest::Software => return None,
            gpui::WindowsGraphicsRequest::Adapter(_) => {
                let (hardware, target) = target_of(&desc);
                if hardware {
                    targets.push(target);
                    luids.push(luid);
                }
            }
        }
    }
    let gpui::WindowsGraphicsRequest::Adapter(preferred) = request else {
        return None;
    };
    let chosen = preferred.select(&targets)?;
    Some((targets[chosen].vendor_id, luids[chosen]))
}

pub fn list_hardware_adapters() -> Vec<gpui::WindowsAdapterInfo> {
    let Ok(factory) = (unsafe { CreateDXGIFactory1::<IDXGIFactory1>() }) else {
        return Vec::new();
    };
    let mut seen = HashSet::new();
    let mut adapters = Vec::new();
    for index in 0.. {
        let Ok(adapter) = (unsafe { factory.EnumAdapters1(index) }) else {
            break;
        };
        let Ok(desc) = (unsafe { adapter.GetDesc1() }) else {
            continue;
        };
        if !seen.insert(luid_key(desc.AdapterLuid)) || !compatible(&desc) {
            continue;
        }
        let (hardware, target) = target_of(&desc);
        if !hardware {
            continue;
        }
        adapters.push(gpui::WindowsAdapterInfo {
            target,
            name: adapter_name(&desc.Description),
        });
    }
    adapters
}

pub(super) fn select_adapter(
    dxgi_factory: &IDXGIFactory6,
    debug_layer_available: bool,
    request: gpui::WindowsGraphicsRequest,
    excluded: &[u64],
) -> Result<(
    IDXGIAdapter1,
    ID3D11Device,
    ID3D11DeviceContext,
    D3D_FEATURE_LEVEL,
)> {
    let in_order = |software_only| {
        get_adapter(
            dxgi_factory,
            debug_layer_available,
            request,
            software_only,
            excluded,
        )
    };
    match request {
        gpui::WindowsGraphicsRequest::Software => in_order(true).or_else(|_| {
            log::warn!(
                target: "argus::graphics",
                "DirectX software adapter unavailable; using system adapter order",
            );
            in_order(false)
        }),
        gpui::WindowsGraphicsRequest::Adapter(preferred) => {
            let mut entries = Vec::new();
            let mut targets = Vec::new();
            for index in 0.. {
                let Ok(adapter) = (unsafe { dxgi_factory.EnumAdapters1(index) }) else {
                    break;
                };
                let Ok(desc) = (unsafe { adapter.GetDesc1() }) else {
                    continue;
                };
                let (hardware, target) = target_of(&desc);
                // Match the exact PCI slot before probing a driver. Two cards
                // may have identical device IDs but only one was requested.
                if !hardware || excluded.contains(&luid_key(desc.AdapterLuid)) {
                    continue;
                }
                entries.push((index, adapter, desc));
                targets.push(target);
            }
            if let Some(chosen) = preferred.select(&targets) {
                let (index, adapter, desc) = entries.swap_remove(chosen);
                if compatible(&desc)
                    && let Ok(selected) =
                        try_adapter(index, adapter, Ok(desc), request, debug_layer_available)
                {
                    return Ok(selected);
                }
            }
            log::warn!(
                target: "argus::graphics",
                "DirectX preferred adapter unavailable; vendor_id=0x{:04X}; device_id=0x{:04X}; using system adapter order",
                preferred.vendor_id,
                preferred.device_id,
            );
            in_order(false)
        }
        gpui::WindowsGraphicsRequest::Auto => in_order(false),
    }
}

pub(super) fn selection_details(
    request: gpui::WindowsGraphicsRequest,
    desc: Option<&DXGI_ADAPTER_DESC1>,
) -> String {
    let requested = match request {
        gpui::WindowsGraphicsRequest::Auto => "auto",
        gpui::WindowsGraphicsRequest::Software => "software",
        gpui::WindowsGraphicsRequest::Adapter(_) => "adapter",
    };
    let Some(desc) = desc else {
        return format!("requested={requested}; description=unavailable");
    };
    format!(
        "requested={requested}; vendor_id=0x{:04X}; device_id=0x{:04X}; flags=0x{:08X}; software={}",
        desc.VendorId,
        desc.DeviceId,
        desc.Flags,
        is_software(desc),
    )
}

pub fn log_renderer_change(request: gpui::WindowsGraphicsRequest) {
    match request {
        gpui::WindowsGraphicsRequest::Auto => log::info!(
            target: "argus::graphics",
            "DirectX renderer change started; software=false; mode=auto",
        ),
        gpui::WindowsGraphicsRequest::Software => log::info!(
            target: "argus::graphics",
            "DirectX renderer change started; software=true; mode=software",
        ),
        gpui::WindowsGraphicsRequest::Adapter(target) => log::info!(
            target: "argus::graphics",
            "DirectX renderer change started; software=false; mode=adapter; vendor_id=0x{:04X}; device_id=0x{:04X}",
            target.vendor_id,
            target.device_id,
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::super::{DXGI_ADAPTER_FLAG_SOFTWARE, DirectXDevices};
    use super::{DXGI_ADAPTER_DESC1, adapter_name, list_hardware_adapters, matches_pass};
    use gpui::{WindowsAdapterTarget, WindowsGraphicsRequest};

    #[test]
    fn software_pass_distinguishes_basic_render_adapters_with_the_same_ids() {
        let display = DXGI_ADAPTER_DESC1 {
            VendorId: 0x1414,
            DeviceId: 0x008C,
            ..Default::default()
        };
        let warp = DXGI_ADAPTER_DESC1 {
            Flags: DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32,
            ..display
        };
        let gpu = DXGI_ADAPTER_DESC1 {
            VendorId: 0x10DE,
            DeviceId: 0x2684,
            ..Default::default()
        };
        let adapters = [display, gpu, warp];
        let first = |software_only| {
            adapters
                .iter()
                .position(|desc| matches_pass(Some(desc), software_only))
        };
        assert_eq!(first(false), Some(0));
        assert_eq!(first(true), Some(2));
    }

    #[test]
    fn target_selection_prefers_exact_slot_then_unique_device_ids() {
        let dual_a = WindowsAdapterTarget {
            vendor_id: 0x10DE,
            device_id: 0x2684,
            sub_sys_id: Some(0x1000),
            pci: Some((1, 0, 0)),
        };
        let dual_b = WindowsAdapterTarget {
            pci: Some((65, 0, 0)),
            ..dual_a
        };
        let igpu = WindowsAdapterTarget {
            vendor_id: 0x1002,
            device_id: 0x15BF,
            sub_sys_id: Some(0x2000),
            pci: Some((101, 0, 0)),
        };
        let candidates = [dual_a, dual_b, igpu];
        assert_eq!(dual_b.select(&candidates), Some(1));
        assert_eq!(igpu.select(&candidates), Some(2));

        // Moved to another PCIe/USB4 bus: unique device IDs still match, while
        // ambiguous identical cards do not guess the wrong one when both remain.
        let moved_igpu = WindowsAdapterTarget {
            pci: Some((8, 0, 0)),
            ..igpu
        };
        assert_eq!(moved_igpu.select(&candidates), Some(2));
        let moved_dual = WindowsAdapterTarget {
            pci: Some((99, 0, 0)),
            ..dual_a
        };
        assert_eq!(moved_dual.select(&candidates), None);
    }

    #[test]
    fn adapter_name_stops_at_first_nul_and_trims() {
        let raw = [
            b'R' as u16,
            b'T' as u16,
            b'X' as u16,
            b' ' as u16,
            0,
            b'X' as u16,
        ];
        assert_eq!(adapter_name(&raw), "RTX");
        assert_eq!(adapter_name(&[0, 0]), "GPU");
    }

    #[test]
    fn missing_preferred_adapter_falls_back_and_keeps_request() {
        let missing = WindowsGraphicsRequest::Adapter(WindowsAdapterTarget {
            vendor_id: 0xFFFF,
            device_id: 0xFFFF,
            sub_sys_id: None,
            pci: None,
        });
        let devices = DirectXDevices::create_for_request(missing).expect("fallback devices");
        assert_eq!(devices.request, missing);

        for adapter in list_hardware_adapters() {
            let req = WindowsGraphicsRequest::Adapter(adapter.target);
            let chosen = DirectXDevices::create_for_request(req).expect("hardware adapter");
            assert_eq!(chosen.request, req);
            let desc = unsafe { chosen.adapter.GetDesc1() }.expect("adapter desc");
            assert_eq!(desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32, 0);
            assert_eq!(desc.VendorId, adapter.target.vendor_id);
            assert_eq!(desc.DeviceId, adapter.target.device_id);
        }
    }
}
