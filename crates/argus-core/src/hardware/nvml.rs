//! Board power and GPU-core activity from NVML (`nvml.dll`, which the
//! driver installs in System32). WDDM's adapter perf data leaves power empty
//! on NVIDIA cards and only ever gives it as a share of the budget. Loaded from
//! System32 only, never from the application or working directory; without an
//! NVIDIA driver it is simply absent. NVML needs no administrator rights.

use crate::diagnostics::{startup_native, startup_phase};
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};

use windows::Win32::Foundation::HMODULE;
use windows::Win32::System::LibraryLoader::{
    GetModuleFileNameW, GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
};
use windows::Win32::System::Memory::{
    MEM_COMMIT, MEM_IMAGE, MEMORY_BASIC_INFORMATION, PAGE_READWRITE, PAGE_WRITECOPY, VirtualQuery,
    VirtualUnlock,
};
use windows::Win32::System::ProcessStatus::{EnumProcessModules, GetModuleInformation, MODULEINFO};
use windows::Win32::System::SystemInformation::GetSystemDirectoryW;
use windows::Win32::System::Threading::GetCurrentProcess;
use windows::core::{PCSTR, s, w};
mod compute;
mod details;
mod slowdown;
pub(super) use details::Throughput;

type Device = *mut c_void;
type Return = i32;
const SUCCESS: Return = 0;
/// `NVML_ERROR_NOT_SUPPORTED`.
const NOT_SUPPORTED: Return = 3;
/// `NVML_ERROR_GPU_IS_LOST` (TDR, eGPU removal, or driver reset).
const GPU_IS_LOST: Return = 15;

/// `nvmlPciInfo_t` as filled by `nvmlDeviceGetPciInfo_v3`.
#[repr(C)]
#[derive(Default)]
struct PciInfo {
    bus_id_legacy: [u8; 16],
    domain: u32,
    bus: u32,
    device: u32,
    pci_device_id: u32,
    pci_sub_system_id: u32,
    bus_id: [u8; 32],
}

type Query = unsafe extern "C" fn(Device, *mut u32) -> Return;
#[repr(C)]
#[derive(Default)]
struct Utilization {
    gpu: u32,
    memory: u32,
}
type UtilizationQuery = unsafe extern "C" fn(Device, *mut Utilization) -> Return;
/// The sensor is `NVML_TEMPERATURE_GPU`, the only one there is.
type TemperatureQuery = unsafe extern "C" fn(Device, u32, *mut u32) -> Return;
const CORE_SENSOR: u32 = 0;

type DeviceCount = unsafe extern "C" fn(*mut u32) -> Return;
type DeviceByIndex = unsafe extern "C" fn(u32, *mut Device) -> Return;
type DevicePciInfo = unsafe extern "C" fn(Device, *mut PciInfo) -> Return;

pub(crate) struct Nvml {
    count: DeviceCount,
    by_index: DeviceByIndex,
    pci_info: DevicePciInfo,
    power_usage: Option<Query>,
    power_limit: Option<Query>,
    details: details::Queries,
    compute: compute::Queries,
    utilization: Option<UtilizationQuery>,
    temperature: Option<TemperatureQuery>,
    fan_count: Option<Query>,
    /// PCI bus and device number of each GPU NVML manages.
    devices: Vec<(u32, u32, u32, Device)>,
    gpu_lost: AtomicBool,
}

// NVML is thread-safe and its device handles stay valid for the process.
unsafe impl Send for Nvml {}

/// Looks up an export and casts it to the function type it is documented with.
unsafe fn export<F: Copy>(module: windows::Win32::Foundation::HMODULE, name: PCSTR) -> Option<F> {
    let f = unsafe { GetProcAddress(module, name) }?;
    debug_assert_eq!(size_of::<F>(), size_of_val(&f));
    Some(unsafe { std::mem::transmute_copy(&f) })
}

// Two wake/display transitions faulted at the same address in this NVML
// build (#765). A native access violation never returns an NVML error.
pub(super) fn drivers_supported<'a>(mut versions: impl Iterator<Item = &'a str>) -> bool {
    if versions.any(|v| v.trim() == "32.0.15.6624") {
        crate::diagnostics::warn(
            "gpu.nvml",
            "Windows GPU readings only for driver 32.0.15.6624",
        );
        return false;
    }
    true
}

fn system_library_version() -> Option<String> {
    let mut system = [0u16; 260];
    let n = unsafe { GetSystemDirectoryW(Some(&mut system)) } as usize;
    if n == 0 || n >= system.len() {
        return None;
    }
    let mut path = String::from_utf16(&system[..n]).ok()?;
    path.push_str(r"\nvml.dll");
    crate::meta::version_info(&path).file_version
}

fn load_checked<T>(version: Option<&str>, load: impl FnOnce() -> Option<T>) -> Option<T> {
    if version.is_some_and(|v| v.trim() == "8.17.15.6624") {
        crate::diagnostics::warn("gpu.nvml", "skipping incompatible NVML 8.17.15.6624");
        return None;
    }
    load()
}

impl Nvml {
    pub fn load() -> Option<Self> {
        load_checked(
            system_library_version().as_deref(),
            Self::load_system_library,
        )
    }

    fn load_system_library() -> Option<Self> {
        let library = startup_phase("nvml.load-library", || unsafe {
            LoadLibraryExW(w!("nvml.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32)
        });
        log::info!(target: "argus_startup", "phase=nvml.library-result; status=0x{:08X}", library.as_ref().err().map_or(0, |error| error.code().0 as u32));
        let module = library.ok()?;
        unsafe {
            let init: unsafe extern "C" fn() -> Return = export(module, s!("nvmlInit_v2"))?;
            let count: unsafe extern "C" fn(*mut u32) -> Return =
                export(module, s!("nvmlDeviceGetCount_v2"))?;
            let by_index: unsafe extern "C" fn(u32, *mut Device) -> Return =
                export(module, s!("nvmlDeviceGetHandleByIndex_v2"))?;
            let pci_info: unsafe extern "C" fn(Device, *mut PciInfo) -> Return =
                export(module, s!("nvmlDeviceGetPciInfo_v3"))?;
            let power_usage = export(module, s!("nvmlDeviceGetPowerUsage"));
            let power_limit = export(module, s!("nvmlDeviceGetEnforcedPowerLimit"));
            let utilization = export(module, s!("nvmlDeviceGetUtilizationRates"));
            let temperature = export(module, s!("nvmlDeviceGetTemperature"));
            let fan_count = export(module, s!("nvmlDeviceGetNumFans"));
            // Initialized for the rest of the process; NVML is never shut down.
            if startup_native("nvml.init", 0, 0, || init()) != SUCCESS {
                return None;
            }
            let devices = enumerate_devices(count, by_index, pci_info)?;
            let released = startup_phase("nvml.release-startup-pages", release_startup_pages);
            log::info!(target: "argus_startup", "phase=nvml.released-pages; kib={}", released / 1024);
            (!devices.is_empty()).then_some(Self {
                count,
                by_index,
                pci_info,
                power_usage,
                power_limit,
                details: details::Queries::load(module),
                compute: compute::Queries::load(module),
                utilization,
                temperature,
                fan_count,
                devices,
                gpu_lost: AtomicBool::new(false),
            })
        }
    }

    /// Re-enumerates NVML device handles after driver reset / TDR or eGPU change.
    pub fn refresh(&mut self) {
        self.gpu_lost.store(false, Ordering::Relaxed);
        match unsafe { enumerate_devices(self.count, self.by_index, self.pci_info) } {
            Some(devices) => self.devices = devices,
            None => self.devices.clear(),
        }
    }

    pub fn take_gpu_lost(&self) -> bool {
        self.gpu_lost.swap(false, Ordering::Relaxed)
    }

    pub(super) fn probe_once() -> Option<usize> {
        let nvml = Self::load()?;
        for &(bus, device, function, _) in &nvml.devices {
            nvml.power(bus, device, function);
            nvml.utilization(bus, device, function);
        }
        Some(nvml.devices.len())
    }

    /// Driver GPU-core activity, including CUDA workloads missing from WDDM nodes.
    /// Zero is valid; unsupported or invalid readings remain absent.
    pub fn utilization(&self, bus: u32, device: u32, function: u32) -> Option<f32> {
        let query = self.utilization?;
        let &(_, _, _, handle) = self
            .devices
            .iter()
            .find(|&&(b, d, f, _)| (b, d, f) == (bus, device, function))?;
        let mut value = Utilization::default();
        let status = startup_native(
            "nvml.utilization",
            pci_key(bus, device, function),
            0,
            || unsafe { query(handle, &mut value) },
        );
        if status == GPU_IS_LOST {
            self.gpu_lost.store(true, Ordering::Relaxed);
            return None;
        }
        (status == SUCCESS && value.gpu <= 100).then_some(value.gpu as f32)
    }

    /// Core temperature in °C, for cards that WDDM gives none for. Some old
    /// boards answer with zero (#787), which is no reading.
    pub fn temperature(&self, bus: u32, device: u32, function: u32) -> Option<f32> {
        let query = self.temperature?;
        let &(_, _, _, handle) = self
            .devices
            .iter()
            .find(|&&(b, d, f, _)| (b, d, f) == (bus, device, function))?;
        let mut celsius = 0;
        let status = startup_native(
            "nvml.temperature",
            pci_key(bus, device, function),
            0,
            || unsafe { query(handle, CORE_SENSOR, &mut celsius) },
        );
        if status == GPU_IS_LOST {
            self.gpu_lost.store(true, Ordering::Relaxed);
            return None;
        }
        (status == SUCCESS && (1..=150).contains(&celsius)).then_some(celsius as f32)
    }

    /// Whether the board has fans of its own: without any, NVML counts none or
    /// calls the query unsupported. None when the driver does not answer.
    pub fn has_fan(&self, bus: u32, device: u32, function: u32) -> Option<bool> {
        let query = self.fan_count?;
        let &(_, _, _, handle) = self
            .devices
            .iter()
            .find(|&&(b, d, f, _)| (b, d, f) == (bus, device, function))?;
        let mut fans = 0;
        let status = startup_native(
            "nvml.fan-count",
            pci_key(bus, device, function),
            0,
            || unsafe { query(handle, &mut fans) },
        );
        match status {
            SUCCESS => Some(fans > 0),
            NOT_SUPPORTED => Some(false),
            GPU_IS_LOST => {
                self.gpu_lost.store(true, Ordering::Relaxed);
                None
            }
            _ => None,
        }
    }

    /// Board power draw and the limit the driver enforces, in watts.
    pub fn power(&self, bus: u32, device: u32, function: u32) -> (Option<f32>, Option<f32>) {
        let Some(&(_, _, _, handle)) = self
            .devices
            .iter()
            .find(|&&(b, d, f, _)| (b, d, f) == (bus, device, function))
        else {
            return (None, None);
        };
        let read = |phase: &'static str, query: Query, allow_zero: bool| {
            let mut milliwatts = 0;
            let status = startup_native(phase, pci_key(bus, device, function), 0, || unsafe {
                query(handle, &mut milliwatts)
            });
            if status == GPU_IS_LOST {
                self.gpu_lost.store(true, Ordering::Relaxed);
                return None;
            }
            (status == SUCCESS && (allow_zero || milliwatts > 0) && milliwatts <= 2_000_000)
                .then_some(milliwatts as f32 / 1000.0)
        };
        (
            self.power_usage.and_then(|q| read("nvml.power", q, true)),
            self.power_limit
                .and_then(|q| read("nvml.power-limit", q, false)),
        )
    }
}

unsafe fn enumerate_devices(
    count: DeviceCount,
    by_index: DeviceByIndex,
    pci_info: DevicePciInfo,
) -> Option<Vec<(u32, u32, u32, Device)>> {
    let mut n = 0;
    if startup_native("nvml.device-count", 0, 0, || unsafe { count(&mut n) }) != SUCCESS || n > 64 {
        return None;
    }
    Some(
        (0..n)
            .filter_map(|i| {
                let mut device = std::ptr::null_mut();
                let mut pci = PciInfo::default();
                if startup_native("nvml.device-handle", u64::from(i), 0, || unsafe {
                    by_index(i, &mut device)
                }) != SUCCESS
                    || startup_native("nvml.pci-info", u64::from(i), 0, || unsafe {
                        pci_info(device, &mut pci)
                    }) != SUCCESS
                    || pci.domain != 0
                {
                    return None;
                }
                let end = pci
                    .bus_id
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(pci.bus_id.len());
                let id = std::str::from_utf8(&pci.bus_id[..end]).ok()?;
                let function = u32::from_str_radix(id.rsplit_once('.')?.1, 16)
                    .ok()
                    .filter(|v| *v < 8)?;
                Some((pci.bus, pci.device, function, device))
            })
            .collect(),
    )
}

/// Removes the writable pages of NVML's images from the working set, once
/// NVML has started. Returns the size of the regions released.
///
/// The NVML that `System32\nvml.dll` loads from the driver store has a data
/// section of 20 MiB that `nvmlInit_v2` writes through: 20 MiB of private
/// working set, all but about 0.3 MiB of it zeros. The power and utilization
/// queries made afterwards come back to 48 KiB of it in ten minutes of
/// queries once a second (driver 32.0.16.2140, RTX 4060 Laptop), so the rest
/// would stay resident, unused, for the life of the process. `VirtualUnlock`
/// on pages that are not locked takes them out of the working set; Windows
/// compresses or pages them out, and a page touched again comes back.
fn release_startup_pages() -> usize {
    let process = unsafe { GetCurrentProcess() };
    let mut modules = [HMODULE::default(); 1024];
    let mut needed = 0;
    if unsafe {
        EnumProcessModules(
            process,
            modules.as_mut_ptr(),
            size_of_val(&modules) as u32,
            &mut needed,
        )
    }
    .is_err()
    {
        return 0;
    }
    let count = (needed as usize / size_of::<HMODULE>()).min(modules.len());
    let mut released = 0;
    for &module in &modules[..count] {
        let mut name = [0u16; 1024];
        let length = unsafe { GetModuleFileNameW(Some(module), &mut name) } as usize;
        let name = String::from_utf16_lossy(&name[..length.min(name.len())]);
        if !name.to_ascii_lowercase().ends_with("\\nvml.dll") {
            continue;
        }
        let mut info = MODULEINFO::default();
        if unsafe {
            GetModuleInformation(process, module, &mut info, size_of::<MODULEINFO>() as u32)
        }
        .is_err()
        {
            continue;
        }
        let start = info.lpBaseOfDll as usize;
        let end = start + info.SizeOfImage as usize;
        let mut at = start;
        while at < end {
            let mut region = MEMORY_BASIC_INFORMATION::default();
            if unsafe { VirtualQuery(Some(at as *const c_void), &mut region, size_of_val(&region)) }
                == 0
            {
                break;
            }
            if region.State == MEM_COMMIT
                && region.Type == MEM_IMAGE
                && (region.Protect == PAGE_READWRITE || region.Protect == PAGE_WRITECOPY)
            {
                // Reports ERROR_NOT_LOCKED once the pages have left the
                // working set: that is the expected outcome here.
                let _ = unsafe { VirtualUnlock(region.BaseAddress, region.RegionSize) };
                released += region.RegionSize;
            }
            let next = region.BaseAddress as usize + region.RegionSize;
            if next <= at {
                break;
            }
            at = next;
        }
    }
    released
}

fn pci_key(bus: u32, device: u32, function: u32) -> u64 {
    (u64::from(bus) << 32) | (u64::from(device) << 8) | u64::from(function)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn incompatible_nvml_is_never_loaded() {
        assert!(drivers_supported(
            ["32.0.16.2140", "32.0.15.6625"].into_iter()
        ));
        assert!(!drivers_supported(
            ["32.0.16.2140", "32.0.15.6624"].into_iter()
        ));
        assert!(drivers_supported(std::iter::empty()));
        assert_eq!(load_checked::<u8>(Some("8.17.15.6624"), || panic!()), None);
        for version in [
            Some("8.17.15.6623"),
            Some("8.17.15.66240"),
            Some("8.17.16.2140"),
            None,
        ] {
            assert_eq!(load_checked(version, || Some(1)), Some(1));
        }
    }

    unsafe extern "C" fn unavailable(_: Device, _: *mut u32) -> Return {
        3
    }
    unsafe extern "C" fn sample(device: Device, out: *mut Utilization) -> Return {
        let value = device as usize;
        if value == 999 {
            return 3;
        }
        unsafe {
            (*out).gpu = value as u32;
        }
        SUCCESS
    }
    unsafe extern "C" fn fans(device: Device, out: *mut u32) -> Return {
        // From 900 on, a status instead of a count.
        let value = device as usize;
        if value >= 900 {
            return (value - 900) as Return;
        }
        unsafe { *out = value as u32 };
        SUCCESS
    }
    unsafe extern "C" fn celsius(device: Device, sensor: u32, out: *mut u32) -> Return {
        assert_eq!(sensor, CORE_SENSOR);
        unsafe { fans(device, out) }
    }
    #[test]
    fn driver_utilization_and_fans_are_optional_bounded_and_matched_by_pci_address() {
        unsafe extern "C" fn zero_count(_: *mut u32) -> Return {
            3
        }
        unsafe extern "C" fn no_device(_: u32, _: *mut Device) -> Return {
            3
        }
        unsafe extern "C" fn no_pci(_: Device, _: *mut PciInfo) -> Return {
            3
        }
        let mut nvml = Nvml {
            count: zero_count,
            by_index: no_device,
            pci_info: no_pci,
            power_usage: None,
            power_limit: Some(unavailable),
            details: Default::default(),
            compute: compute::Queries::fake(compute::fakes::samples, compute::fakes::graphics),
            utilization: Some(sample),
            temperature: Some(celsius),
            fan_count: Some(fans),
            devices: vec![(1, 0, 0, 100usize as Device)],
            gpu_lost: AtomicBool::new(false),
        };
        assert_eq!(nvml.utilization(1, 0, 0), Some(100.0));
        // Only what computes without drawing, by its newest sample.
        let compute = |nvml: &Nvml, at| nvml.compute_use(at, compute::fakes::NOW);
        assert_eq!(compute(&nvml, (1, 0, 0)), [(100, 54.0)]);
        assert!(compute(&nvml, (2, 0, 0)).is_empty());
        nvml.devices[0].3 = 1usize as Device;
        assert!(compute(&nvml, (1, 0, 0)).is_empty());
        assert!(!nvml.take_gpu_lost());
        nvml.devices[0].3 = 2usize as Device;
        assert!(compute(&nvml, (1, 0, 0)).is_empty());
        assert!(nvml.take_gpu_lost());
        assert_eq!(nvml.utilization(2, 0, 0), None);
        nvml.devices[0].3 = std::ptr::null_mut();
        assert_eq!(nvml.utilization(1, 0, 0), Some(0.0));
        for value in [101usize, 999] {
            nvml.devices[0].3 = value as Device;
            assert_eq!(nvml.utilization(1, 0, 0), None);
        }
        nvml.utilization = None;
        assert_eq!(nvml.utilization(1, 0, 0), None);

        const UNKNOWN: Return = 999;
        for (fans, has_fan) in [
            (0, Some(false)),
            (2, Some(true)),
            // A board without fans, which is an answer; any other error is not.
            (900 + NOT_SUPPORTED, Some(false)),
            (900 + UNKNOWN, None),
        ] {
            nvml.devices[0].3 = fans as usize as Device;
            assert_eq!(nvml.has_fan(1, 0, 0), has_fan);
            assert!(!nvml.take_gpu_lost());
        }
        nvml.devices[0].3 = (900 + GPU_IS_LOST) as usize as Device;
        assert_eq!(nvml.has_fan(1, 0, 0), None);
        assert!(nvml.take_gpu_lost());
        assert_eq!(nvml.has_fan(2, 0, 0), None);
        nvml.fan_count = None;
        assert_eq!(nvml.has_fan(1, 0, 0), None);

        for (value, expected) in [
            (0, None),
            (64, Some(64.0)),
            (151, None),
            (900 + NOT_SUPPORTED, None),
        ] {
            nvml.devices[0].3 = value as usize as Device;
            assert_eq!(nvml.temperature(1, 0, 0), expected);
            assert!(!nvml.take_gpu_lost());
        }
        nvml.devices[0].3 = (900 + GPU_IS_LOST) as usize as Device;
        assert_eq!(nvml.temperature(1, 0, 0), None);
        assert!(nvml.take_gpu_lost());
        assert_eq!(nvml.temperature(2, 0, 0), None);
    }
}
