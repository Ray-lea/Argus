//! Argus patch: Windows DirectX adapter enumeration and selection request.
use parking_lot::Mutex;
use std::sync::OnceLock;

/// Hardware identifiers of a Windows DXGI graphics adapter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowsAdapterTarget {
    /// PCI vendor ID (`DXGI_ADAPTER_DESC1::VendorId`).
    pub vendor_id: u32,
    /// PCI device ID (`DXGI_ADAPTER_DESC1::DeviceId`).
    pub device_id: u32,
    /// PCI subsystem ID (`DXGI_ADAPTER_DESC1::SubSysId`), when known.
    pub sub_sys_id: Option<u32>,
    /// PCI `(bus, device, function)`, when reported by the kernel adapter.
    pub pci: Option<(u32, u32, u32)>,
}

impl WindowsAdapterTarget {
    /// Finds the matching adapter among `candidates` in enumeration order:
    /// exact PCI address and device IDs first, then unique device IDs when an
    /// adapter moved to another slot or port.
    pub fn select(self, candidates: &[Self]) -> Option<usize> {
        if let Some(pci) = self.pci {
            if let Some(sub_sys_id) = self.sub_sys_id
                && let Some(index) = candidates.iter().position(|c| {
                    c.vendor_id == self.vendor_id
                        && c.device_id == self.device_id
                        && c.sub_sys_id == Some(sub_sys_id)
                        && c.pci == Some(pci)
                })
            {
                return Some(index);
            }
            if let Some(index) = candidates.iter().position(|c| {
                c.vendor_id == self.vendor_id
                    && c.device_id == self.device_id
                    && c.pci == Some(pci)
            }) {
                return Some(index);
            }
        }
        if let Some(sub_sys_id) = self.sub_sys_id {
            let mut matches = candidates.iter().enumerate().filter(|(_, c)| {
                c.vendor_id == self.vendor_id
                    && c.device_id == self.device_id
                    && c.sub_sys_id == Some(sub_sys_id)
            });
            if let Some((index, _)) = matches.next()
                && matches.next().is_none()
            {
                return Some(index);
            }
        }
        let mut matches = candidates.iter().enumerate().filter(|(_, c)| {
            c.vendor_id == self.vendor_id && c.device_id == self.device_id
        });
        let (index, _) = matches.next()?;
        matches.next().is_none().then_some(index)
    }
}

/// A selectable hardware graphics adapter on Windows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WindowsAdapterInfo {
    /// Hardware identifiers used to match this adapter across restarts.
    pub target: WindowsAdapterTarget,
    /// Human-readable adapter description from DXGI.
    pub name: String,
}

/// Which Direct3D 11 adapter the Windows renderer should draw on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WindowsGraphicsRequest {
    /// Follow the system's adapter order (including per-app Windows Graphics Settings).
    #[default]
    Auto,
    /// Use a specific hardware adapter, falling back to `Auto` if unavailable.
    Adapter(WindowsAdapterTarget),
    /// Use the Microsoft Basic Render Driver (WARP) software rasterizer.
    Software,
}

static WINDOWS_GRAPHICS_REQUEST: Mutex<WindowsGraphicsRequest> =
    Mutex::new(WindowsGraphicsRequest::Auto);
static WINDOWS_GRAPHICS_ENUMERATOR: OnceLock<fn() -> Vec<WindowsAdapterInfo>> = OnceLock::new();

/// Sets the adapter request for the Windows renderer. Set before the
/// application starts, it decides the first device; set later, open windows
/// move to the requested device within a frame.
pub fn set_windows_graphics_request(request: WindowsGraphicsRequest) {
    *WINDOWS_GRAPHICS_REQUEST.lock() = request;
}

/// Returns the current adapter request for the Windows renderer.
pub fn windows_graphics_request() -> WindowsGraphicsRequest {
    *WINDOWS_GRAPHICS_REQUEST.lock()
}

/// Registers the Windows platform's hardware-adapter enumerator.
pub fn register_windows_graphics_enumerator(enumerator: fn() -> Vec<WindowsAdapterInfo>) {
    let _ = WINDOWS_GRAPHICS_ENUMERATOR.set(enumerator);
}

/// Lists the usable hardware graphics adapters reported by the Windows platform.
pub fn windows_graphics_adapters() -> Vec<WindowsAdapterInfo> {
    WINDOWS_GRAPHICS_ENUMERATOR
        .get()
        .map_or_else(Vec::new, |enumerator| enumerator())
}
