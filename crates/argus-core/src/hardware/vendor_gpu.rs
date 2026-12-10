//! Optional vendor telemetry. SDK calls run on one bounded worker; the sampler
//! only reads a fresh cache. All libraries come from System32, all exports are
//! read-only, and adapters are matched by the full PCI bus/device/function.
//! An SDK call wakes an adapter that has powered down, so the worker asks only
//! about the adapters the sampler names (see `gpu/power.rs`).

#[cfg(windows)]
mod adl;
#[cfg(windows)]
mod igcl;

#[cfg(windows)]
use std::sync::atomic::{AtomicBool, Ordering};
#[cfg(windows)]
use std::sync::{Arc, Mutex, mpsc};
#[cfg(windows)]
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
#[cfg(windows)]
use windows::Win32::Foundation::{FreeLibrary, HMODULE};
#[cfg(windows)]
use windows::Win32::System::LibraryLoader::{
    GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_PIN, GetModuleHandleExW,
    GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
};
#[cfg(windows)]
use windows::core::{PCSTR, PCWSTR};

#[cfg(windows)]
pub(super) type Pci = (u32, u32, u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum GpuPowerSource {
    Nvml,
    AdlBoard,
    AdlChip,
    Igcl,
    IgclChip,
    Rapl,
    RaplMsr,
}

impl GpuPowerSource {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Nvml => "nvml",
            Self::AdlBoard => "adlBoard",
            Self::AdlChip => "adlChip",
            Self::Igcl => "igcl",
            Self::IgclChip => "igclChip",
            Self::Rapl => "rapl",
            Self::RaplMsr => "raplMsr",
        }
    }
}

#[cfg(windows)]
#[derive(Clone, Default)]
pub(super) struct Reading {
    pub watts: Option<f32>,
    pub limit: Option<f32>,
    pub source: Option<GpuPowerSource>,
    pub temperature: Option<f32>,
    pub clock: Option<u32>,
    pub memory_clock: Option<u32>,
    pub voltage: Option<u32>,
}

#[cfg(windows)]
type Cache = Arc<Mutex<Option<(Instant, Vec<(Pci, Reading)>)>>>;

#[cfg(windows)]
enum Request {
    Sample(Vec<Pci>),
    Refresh,
}

#[cfg(windows)]
pub(super) struct VendorGpu {
    /// The adapters to ask about in the next round.
    tx: mpsc::SyncSender<Request>,
    cache: Cache,
    refresh_pending: Arc<AtomicBool>,
}

#[cfg(windows)]
impl VendorGpu {
    pub fn inactive() -> Self {
        let (tx, _rx) = mpsc::sync_channel(1);
        Self {
            tx,
            cache: Arc::default(),
            refresh_pending: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn spawn() -> Self {
        let (tx, rx) = mpsc::sync_channel::<Request>(2);
        let cache: Cache = Arc::default();
        let output = cache.clone();
        let refresh_pending = Arc::new(AtomicBool::new(false));
        let worker_refresh = refresh_pending.clone();
        let _ = std::thread::Builder::new()
            .name("argus-gpu-sensors".into())
            .spawn(move || {
                crate::privilege::lower_current_thread_priority();
                let mut amd = crate::diagnostics::startup_phase("vendor.adl", adl::Adl::load);
                let mut intel = crate::diagnostics::startup_phase("vendor.igcl", igcl::Igcl::load);
                let mut last: Option<Instant> = None;
                while let Ok(request) = rx.recv() {
                    if worker_refresh.swap(false, Ordering::AcqRel) {
                        // Tear down old SDK handles before initializing fresh ones so
                        // global ADL/IGCL state never overlaps across lifecycles.
                        drop(amd.take());
                        drop(intel.take());
                        amd = adl::Adl::load();
                        intel = igcl::Igcl::load();
                        last = None;
                        if let Ok(mut cache) = output.lock() {
                            *cache = None;
                        }
                    }
                    if let Request::Sample(asked) = request {
                        if last.is_some_and(|at| at.elapsed() < Duration::from_millis(500)) {
                            continue;
                        }
                        let started = Instant::now();
                        last = Some(started);
                        let mut readings = Vec::new();
                        if let Some(amd) = &mut amd {
                            readings.extend(amd.sample(&asked));
                        }
                        if let Some(intel) = &mut intel {
                            readings.extend(intel.sample(&asked));
                        }
                        if let Ok(mut cache) = output.lock() {
                            *cache = Some((started, readings));
                        }
                    }
                }
            });
        Self {
            tx,
            cache,
            refresh_pending,
        }
    }

    /// Re-enumerates vendor SDK handles after GPU hot-plug or driver reset.
    pub fn refresh(&self) {
        self.refresh_pending.store(true, Ordering::Release);
        let _ = self.tx.try_send(Request::Refresh);
    }

    /// The readings of the last round, and a request for the next one about
    /// the adapters in `asked`; none are asked about when it is empty.
    pub fn sample(&self, interval: Duration, asked: Vec<Pci>) -> Vec<(Pci, Reading)> {
        // Read first: the next round replaces the readings of adapters it
        // leaves out.
        let readings = self
            .cache
            .try_lock()
            .ok()
            .and_then(|cache| {
                cache.as_ref().and_then(|(at, values)| {
                    (at.elapsed()
                        < interval.clamp(Duration::from_secs(1), Duration::from_secs(5)) * 3)
                        .then(|| values.clone())
                })
            })
            .unwrap_or_default();
        if !asked.is_empty() {
            let _ = self.tx.try_send(Request::Sample(asked));
        }
        readings
    }
}

#[cfg(windows)]
pub(super) struct Library(HMODULE);

#[cfg(windows)]
impl Library {
    pub(super) fn load(name: PCWSTR) -> Option<Self> {
        unsafe { LoadLibraryExW(name, None, LOAD_LIBRARY_SEARCH_SYSTEM32) }
            .ok()
            .map(Self)
    }

    /// Keeps the DLL in the process until it exits, whatever `FreeLibrary`
    /// does later, for libraries that leave callbacks registered behind them.
    fn pin(&self) {
        let mut module = HMODULE::default();
        unsafe {
            let _ = GetModuleHandleExW(
                GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_PIN,
                PCWSTR(self.0.0 as *const u16),
                &mut module,
            );
        }
    }

    pub(super) unsafe fn export<F: Copy>(&self, name: PCSTR) -> Option<F> {
        let function = unsafe { GetProcAddress(self.0, name) }?;
        assert_eq!(size_of::<F>(), size_of_val(&function));
        Some(unsafe { std::mem::transmute_copy(&function) })
    }
}

#[cfg(windows)]
impl Drop for Library {
    fn drop(&mut self) {
        unsafe {
            let _ = FreeLibrary(self.0);
        }
    }
}

#[cfg(any(windows, test))]
fn bounded(value: f64, min: f64, max: f64) -> Option<f32> {
    (value.is_finite() && (min..=max).contains(&value)).then_some(value as f32)
}

/// A reset, duplicate timestamp or discontinuity invalidates one interval.
#[cfg(any(windows, test))]
fn energy_watts(previous: &mut Option<(u64, u64)>, energy: u64, time: u64) -> Option<f32> {
    let before = previous.replace((energy, time))?;
    let elapsed = time.checked_sub(before.1)?;
    if !(1_000..=30_000_000).contains(&elapsed) {
        return None;
    }
    bounded(
        energy.checked_sub(before.0)? as f64 / elapsed as f64,
        0.0,
        2000.0,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn energy_deltas_use_device_time_and_discard_resets() {
        let mut previous = None;
        assert_eq!(energy_watts(&mut previous, 1_000_000, 1_000_000), None);
        assert_eq!(
            energy_watts(&mut previous, 26_000_000, 2_000_000),
            Some(25.0)
        );
        assert_eq!(
            energy_watts(&mut previous, 26_000_000, 3_000_000),
            Some(0.0)
        );
        assert_eq!(energy_watts(&mut previous, 26_000_000, 3_000_000), None);
        assert_eq!(energy_watts(&mut previous, 0, 4_000_000), None);
        assert_eq!(
            energy_watts(&mut previous, 30_000_000, 5_000_000),
            Some(30.0)
        );
        assert_eq!(energy_watts(&mut previous, 31_000_000, 40_000_000), None);
    }
}
