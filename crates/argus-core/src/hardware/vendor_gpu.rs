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
mod nvapi;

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

#[cfg(any(windows, test))]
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
    AdlGfx,
    EnergyMeter,
}

impl GpuPowerSource {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Nvml => "nvml",
            Self::AdlBoard => "adlBoard",
            Self::AdlChip => "adlChip",
            Self::AdlGfx => "adlGfx",
            Self::Igcl => "igcl",
            Self::IgclChip => "igclChip",
            Self::Rapl => "rapl",
            Self::RaplMsr => "raplMsr",
            Self::EnergyMeter => "energyMeter",
        }
    }
}

#[cfg(windows)]
#[derive(Clone, Default)]
pub(super) struct Reading {
    pub details: super::GpuDetails,
    pub watts: Option<f32>,
    pub limit: Option<f32>,
    pub source: Option<GpuPowerSource>,
    pub temperature: Option<f32>,
    pub fan_rpm: Option<u32>,
    pub clock: Option<u32>,
    pub memory_clock: Option<u32>,
    pub voltage: Option<u32>,
}

/// One adapter to ask about.
#[cfg(windows)]
#[derive(Clone, Copy)]
pub(super) struct Ask {
    pub pci: Pci,
    /// An NVIDIA card that neither WDDM nor NVML gives a temperature for.
    /// NVAPI is loaded for the first of them, and not at all without one.
    pub nvapi: bool,
}

/// One adapter's answer: the request it answers, when its driver was read,
/// and the readings.
#[cfg(windows)]
#[derive(Clone)]
struct Reply {
    pci: Pci,
    asked: Instant,
    read: Instant,
    reading: Reading,
}

#[cfg(windows)]
type Cache = Arc<Mutex<Vec<Reply>>>;

/// The replies whose driver read lies within `timeout` of `now`, each with
/// the request it answers. Order follows the request and freshness the read:
/// a request can wait seconds while the worker loads the vendor libraries.
#[cfg(windows)]
fn fresh(cache: &[Reply], now: Instant, timeout: Duration) -> Vec<(Pci, Instant, Reading)> {
    cache
        .iter()
        .filter(|reply| now.saturating_duration_since(reply.read) < timeout)
        .map(|reply| (reply.pci, reply.asked, reply.reading.clone()))
        .collect()
}

/// Driver reads can be twenty seconds apart while idle. Keep each adapter's
/// reply until it is asked again, then allow the worker time to answer. An
/// actual reply with missing fields supersedes the previous one immediately.
#[cfg(windows)]
#[derive(Default)]
pub(super) struct VendorSlot {
    reading: Option<Reading>,
    after: Option<Instant>,
    waiting: Option<Instant>,
}

#[cfg(windows)]
impl VendorSlot {
    pub fn clear(&mut self, now: Instant) {
        *self = Self {
            after: Some(now),
            ..Self::default()
        };
    }

    pub fn sample(
        &mut self,
        now: Instant,
        timeout: Duration,
        asked: bool,
        reply: Option<(Instant, &Reading)>,
    ) -> Option<&Reading> {
        if let Some((at, reading)) = reply
            && self.after.is_none_or(|after| at > after)
        {
            self.reading = Some(reading.clone());
            self.after = Some(at);
            self.waiting = None;
        }
        if self
            .waiting
            .is_some_and(|since| now.duration_since(since) >= timeout)
        {
            self.reading = None;
        }
        if asked {
            self.waiting.get_or_insert(now);
        }
        self.reading.as_ref()
    }
}

#[cfg(windows)]
enum Request {
    Sample(Instant, Vec<Ask>),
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
                // None until asked for; Some(None) when it did not load.
                let mut nvidia: Option<Option<nvapi::Nvapi>> = None;
                let mut last = std::collections::HashMap::<Pci, Instant>::new();
                while let Ok(request) = rx.recv() {
                    let Some(epoch) = crate::standby::active() else {
                        continue;
                    };
                    if worker_refresh.swap(false, Ordering::AcqRel) {
                        // Tear down old SDK handles before initializing fresh ones so
                        // global ADL/IGCL state never overlaps across lifecycles.
                        drop(amd.take());
                        drop(intel.take());
                        drop(nvidia.take());
                        amd = adl::Adl::load();
                        intel = igcl::Igcl::load();
                        last.clear();
                        if let Ok(mut cache) = output.lock() {
                            cache.clear();
                        }
                    }
                    if let Request::Sample(at, mut asked) = request {
                        // Another adapter's polling must not consume the only
                        // read of an idle GPU for the next twenty seconds.
                        last.retain(|_, at| at.elapsed() < Duration::from_millis(500));
                        asked.retain(|ask| !last.contains_key(&ask.pci));
                        if asked.is_empty() {
                            continue;
                        }
                        let started = Instant::now();
                        let cards: Vec<Pci> =
                            asked.iter().filter(|a| a.nvapi).map(|a| a.pci).collect();
                        let asked: Vec<Pci> = asked.iter().map(|ask| ask.pci).collect();
                        last.extend(asked.iter().map(|pci| (*pci, started)));
                        let mut readings = Vec::new();
                        if !cards.is_empty()
                            && let Some(nvidia) = nvidia.get_or_insert_with(|| {
                                crate::diagnostics::startup_phase(
                                    "vendor.nvapi",
                                    nvapi::Nvapi::load,
                                )
                            })
                        {
                            readings.extend(nvidia.sample(&cards));
                        }
                        if let Some(amd) = &mut amd {
                            readings.extend(amd.sample(&asked));
                        }
                        if let Some(intel) = &mut intel {
                            readings.extend(intel.sample(&asked));
                        }
                        if epoch.current()
                            && !readings.is_empty()
                            && let Ok(mut cache) = output.lock()
                        {
                            cache.retain(|reply| !asked.contains(&reply.pci));
                            cache.extend(readings.into_iter().map(|(pci, reading)| Reply {
                                pci,
                                asked: at,
                                read: started,
                                reading,
                            }));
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
    pub fn sample(
        &self,
        now: Instant,
        timeout: Duration,
        asked: Vec<Ask>,
    ) -> Vec<(Pci, Instant, Reading)> {
        let readings = self
            .cache
            .try_lock()
            .ok()
            .map(|cache| fresh(&cache, now, timeout))
            .unwrap_or_default();
        if !asked.is_empty() {
            let _ = self.tx.try_send(Request::Sample(now, asked));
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

    #[cfg(windows)]
    #[test]
    fn idle_refresh_keeps_watts_until_the_reply_or_timeout() {
        let start = Instant::now();
        let at = |s| start + Duration::from_secs(s);
        let watts = |n| Reading {
            watts: Some(n),
            ..Reading::default()
        };
        let mut slot = VendorSlot::default();
        let mut tick = |s, asked, reply: Option<(u64, Reading)>| {
            slot.sample(
                at(s),
                Duration::from_secs(3),
                asked,
                reply.as_ref().map(|(s, r)| (at(*s), r)),
            )
            .and_then(|r| r.watts)
        };
        assert_eq!(tick(0, true, None), None);
        assert_eq!(tick(1, false, Some((0, watts(3.0)))), Some(3.0));
        assert_eq!(tick(19, false, None), Some(3.0));
        assert_eq!(tick(20, true, None), Some(3.0));
        assert_eq!(tick(21, false, Some((20, watts(0.0)))), Some(0.0));
        assert_eq!(tick(40, true, None), Some(0.0));
        assert_eq!(tick(43, false, Some((20, watts(0.0)))), None);
        assert_eq!(tick(60, true, None), None);
        assert_eq!(tick(61, true, Some((60, watts(2.0)))), Some(2.0));
        assert_eq!(tick(62, false, Some((61, Reading::default()))), None);
        slot.clear(at(63));
        assert!(
            slot.sample(
                at(64),
                Duration::from_secs(3),
                true,
                Some((at(61), &watts(2.0)))
            )
            .is_none()
        );
    }

    #[cfg(windows)]
    #[test]
    fn a_reply_delayed_by_library_loading_is_still_shown() {
        let start = Instant::now();
        let at = |s| start + Duration::from_secs(s);
        let timeout = Duration::from_secs(3);
        let reply = |pci, asked, read| Reply {
            pci,
            asked: at(asked),
            read: at(read),
            reading: Reading {
                watts: Some(4.0),
                ..Reading::default()
            },
        };
        // Asked at 0, read at 5 once the libraries loaded: fresh at 6, and
        // still answering the request of 0. A read 4 s old is not.
        let cache = [reply((3, 0, 0), 0, 5), reply((4, 0, 0), 2, 2)];
        let replies = fresh(&cache, at(6), timeout);
        assert_eq!(replies.len(), 1);
        let (pci, asked, reading) = &replies[0];
        assert_eq!((*pci, *asked), ((3, 0, 0), at(0)));
        // The slot gave up waiting at 3, and takes the late reply at 6.
        let mut slot = VendorSlot::default();
        assert!(slot.sample(at(0), timeout, true, None).is_none());
        assert!(slot.sample(at(3), timeout, false, None).is_none());
        assert_eq!(
            slot.sample(at(6), timeout, false, Some((*asked, reading)))
                .and_then(|r| r.watts),
            Some(4.0)
        );
    }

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
