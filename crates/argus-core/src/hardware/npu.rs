//! NPUs via DXCore hardware-type attributes and D3DKMT scheduler node statistics.

#[cfg(windows)]
use std::{collections::HashSet, ffi::c_void, time::Instant};

use serde::{Deserialize, Serialize};
use std::sync::Arc;
#[cfg(windows)]
use windows::Win32::Foundation::{E_INVALIDARG, LUID};
#[cfg(windows)]
use windows::Win32::Graphics::DXCore::{
    DXCoreAdapterProperty, DedicatedAdapterMemory, DedicatedSystemMemory, DriverDescription,
    IDXCoreAdapter, IDXCoreAdapterFactory, IDXCoreAdapterList, InstanceLuid, IsHardware,
    SharedSystemMemory,
};
#[cfg(windows)]
use windows::core::{GUID, HRESULT, Interface, s, w};

#[cfg(windows)]
use super::gpu::{adapter_statistics, compute_drivers, luid_key, node_running_time};
#[cfg(windows)]
use super::query::Retry;
#[cfg(windows)]
use super::vendor_gpu::Library;
#[cfg(windows)]
use crate::diagnostics::{startup_native, startup_phase};

#[cfg(any(windows, test))]
mod memory;
#[cfg(windows)]
mod sampling;
#[cfg(windows)]
mod timing;
#[cfg(windows)]
use sampling::Sampling;

// From dxcore_interface.h. windows 0.62.2 omits the hardware-type attributes.
#[cfg(windows)]
const DXCORE_HARDWARE_TYPE_ATTRIBUTE_GPU: GUID =
    GUID::from_u128(0xb69eb219_3ded_4464_979f_a00bd4687006);
#[cfg(windows)]
const DXCORE_HARDWARE_TYPE_ATTRIBUTE_NPU: GUID =
    GUID::from_u128(0xd46140c4_add7_451b_9e56_06fe8c3b58ed);
#[cfg(windows)]
const MAX_ADAPTERS: u32 = 64;

#[cfg(windows)]
type CreateAdapterFactory = unsafe extern "system" fn(*const GUID, *mut *mut c_void) -> HRESULT;

/// Static properties of one DXCore adapter, shared across samples. Capacities are in bytes.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct NpuInfo {
    pub shared_total: Option<u64>,
    pub memory_total: Option<u64>,
    pub driver_version: Option<String>,
    pub driver_date: Option<String>,
    pub physical_location: Option<String>,
}

/// Where `NpuStats::power_watts` came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum NpuPowerSource {
    EnergyMeter,
}

impl NpuPowerSource {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::EnergyMeter => "energyMeter",
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct NpuStats {
    /// Adapter LUID as a string.
    pub id: String,
    pub name: String,
    /// Busiest node, 0–100; `None` without a valid rate window or node counters.
    pub util: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub info: Option<Arc<NpuInfo>>,
    /// Resident bytes from aperture segments only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shared_used: Option<u64>,
    /// Resident bytes across all segments, including shared memory.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub memory_used: Option<u64>,
    /// Measured power, W; `None` when no reading is available.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub power_watts: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub power_source: Option<NpuPowerSource>,
}

#[cfg(windows)]
struct Adapter {
    dxcore: IDXCoreAdapter,
    luid: LUID,
    id: String,
    name: String,
    info: Arc<NpuInfo>,
    sampling: Sampling,
}

#[cfg(windows)]
struct DxCore {
    list: Option<IDXCoreAdapterList>,
    factory: IDXCoreAdapterFactory,
    list_retry: Retry,
    _library: Library,
}

#[cfg(windows)]
#[derive(Default)]
pub(crate) struct NpuTracker {
    // Fields drop in declaration order: adapters, then list and factory, then the DLL.
    adapters: Vec<Adapter>,
    dxcore: Option<DxCore>,
    pub(super) changed: bool,
}

// DXCore interfaces are free-threaded. The module handle can be released on any thread.
#[cfg(windows)]
unsafe impl Send for NpuTracker {}

#[cfg(windows)]
impl NpuTracker {
    pub fn new() -> Self {
        startup_phase("npu.enumerate", Self::init).unwrap_or_default()
    }

    fn init() -> Option<Self> {
        let library = Library::load(w!("dxcore.dll"))?;
        let create: CreateAdapterFactory =
            unsafe { library.export(s!("DXCoreCreateAdapterFactory")) }?;
        let factory = dxcore_call("npu.dxcore-factory", 0, || unsafe {
            let mut raw = std::ptr::null_mut();
            create(&IDXCoreAdapterFactory::IID, &mut raw).and_then(|| {
                if raw.is_null() {
                    Err(windows::core::Error::empty())
                } else {
                    Ok(IDXCoreAdapterFactory::from_raw(raw))
                }
            })
        })
        .ok()?;
        let mut list_retry = Retry::default();
        let mut unsupported = false;
        let list = list_retry.query(Instant::now(), || match npu_list(&factory) {
            // Downlevel DXCore does not recognize the NPU hardware-type attribute.
            Err(E_INVALIDARG) => {
                unsupported = true;
                None
            }
            result => result.ok(),
        });
        if unsupported {
            return None;
        }
        Some(Self {
            adapters: list
                .as_ref()
                .map(|list| enumerate_list(list, &mut []))
                .unwrap_or_default(),
            changed: false,
            dxcore: Some(DxCore {
                list,
                factory,
                list_retry,
                _library: library,
            }),
        })
    }

    pub(crate) fn luids(&self) -> HashSet<u64> {
        self.adapters.iter().map(|a| luid_key(a.luid)).collect()
    }

    pub(crate) fn refresh(&mut self) {
        self.refresh_at(Instant::now(), true);
        self.changed = false;
    }

    fn refresh_at(&mut self, now: Instant, force: bool) {
        let Some(dxcore) = &mut self.dxcore else {
            return;
        };
        // Remove invalid adapters even while list creation is backing off.
        let before = self.adapters.len();
        self.adapters.retain(|a| unsafe { a.dxcore.IsValid() });
        self.changed |= before != self.adapters.len();
        if !force
            && before == self.adapters.len()
            && dxcore
                .list
                .as_ref()
                .is_some_and(|list| unsafe { !list.IsStale() })
        {
            return;
        }
        if force {
            dxcore.list_retry = Retry::default();
        }
        dxcore.list = dxcore
            .list_retry
            .query(now, || npu_list(&dxcore.factory).ok());
        let Some(list) = &dxcore.list else { return };
        let found = enumerate_list(list, &mut self.adapters);
        self.changed |= self
            .adapters
            .iter()
            .map(|a| luid_key(a.luid))
            .ne(found.iter().map(|a| luid_key(a.luid)));
        self.adapters = found;
        log::info!(target: "argus_diagnostics", "npu adapters enumerated again; listed={}", self.adapters.len());
    }

    pub fn sample(&mut self) -> Vec<NpuStats> {
        let now = Instant::now();
        self.refresh_at(now, false);
        self.adapters.iter_mut().map(|a| a.sample(now)).collect()
    }
}

#[cfg(windows)]
mod ops {
    use super::*;

    // Keep first-call HRESULT diagnostics when consuming projected COM results.
    pub(super) fn dxcore_call<T>(
        phase: &'static str,
        instance: u64,
        call: impl FnOnce() -> windows::core::Result<T>,
    ) -> Result<T, HRESULT> {
        let mut value = None;
        let status = startup_native(phase, instance, 0, || match call() {
            Ok(result) => {
                value = Some(result);
                0
            }
            Err(error) => error.code().0,
        });
        value.ok_or(HRESULT(status))
    }

    pub(super) fn npu_list(factory: &IDXCoreAdapterFactory) -> Result<IDXCoreAdapterList, HRESULT> {
        dxcore_call("npu.dxcore-list", 0, || unsafe {
            factory.CreateAdapterList(&[DXCORE_HARDWARE_TYPE_ATTRIBUTE_NPU])
        })
    }

    pub(super) fn enumerate_list(
        list: &IDXCoreAdapterList,
        previous: &mut [Adapter],
    ) -> Vec<Adapter> {
        let mut seen = HashSet::new();
        let mut adapters: Vec<_> = (0..unsafe { list.GetAdapterCount() }.min(MAX_ADAPTERS))
            .filter_map(|i| {
                dxcore_call("npu.dxcore-adapter", u64::from(i), || unsafe {
                    list.GetAdapter(i)
                })
                .ok()
            })
            .filter_map(Adapter::describe)
            .filter(|a| seen.insert(luid_key(a.luid)))
            .collect();
        if !adapters.is_empty() {
            let mut drivers = startup_phase("npu.metadata.pnp", compute_drivers);
            for adapter in &mut adapters {
                let luid = adapter.luid;
                let key = luid_key(luid);
                if let Some(old) = previous.iter_mut().find(|a| a.luid == luid) {
                    adapter.sampling = std::mem::take(&mut old.sampling);
                }
                let (nodes, segments) = adapter.sampling.refresh(Instant::now(), || {
                    adapter_statistics("npu.adapter-statistics", luid)
                });
                log::info!(target: "argus_startup", "phase=npu.describe; instance={key}; nodes={nodes}; segments={segments}");
                if let Some(driver) = drivers.remove(&key) {
                    let info = Arc::make_mut(&mut adapter.info);
                    info.driver_version = driver.version;
                    info.driver_date = driver.date;
                    info.physical_location = driver.location;
                }
            }
        }
        adapters
    }

    impl Adapter {
        fn describe(dxcore: IDXCoreAdapter) -> Option<Self> {
            let luid = unsafe {
                if !dxcore.IsValid()
                    || !dxcore.IsAttributeSupported(&DXCORE_HARDWARE_TYPE_ATTRIBUTE_NPU)
                    || dxcore.IsAttributeSupported(&DXCORE_HARDWARE_TYPE_ATTRIBUTE_GPU)
                    || property::<u8>(&dxcore, IsHardware)? == 0
                {
                    return None;
                }
                property::<LUID>(&dxcore, InstanceLuid)?
            };
            let key = luid_key(luid);
            if key == 0 {
                return None;
            }
            let name = description(&dxcore).unwrap_or_else(|| "NPU".into());
            // All three DXCore memory properties are uint64_t byte counts.
            let (shared_total, local, reserved) = unsafe {
                (
                    property::<u64>(&dxcore, SharedSystemMemory),
                    property::<u64>(&dxcore, DedicatedAdapterMemory),
                    property::<u64>(&dxcore, DedicatedSystemMemory),
                )
            };
            Some(Self {
                dxcore,
                luid,
                id: key.to_string(),
                name,
                info: Arc::new(NpuInfo {
                    shared_total,
                    memory_total: memory::capacity(shared_total, local, reserved),
                    ..Default::default()
                }),
                sampling: Sampling::default(),
            })
        }

        pub(super) fn sample(&mut self, now: Instant) -> NpuStats {
            let luid = self.luid;
            let (util, resident) = self.sampling.sample(
                now,
                || adapter_statistics("npu.adapter-statistics", luid),
                |node| {
                    (
                        node_running_time("npu.node-statistics", luid, node),
                        Instant::now(),
                    )
                },
                |segments| memory::resident(luid, segments),
            );
            NpuStats {
                id: self.id.clone(),
                name: self.name.clone(),
                util,
                info: Some(self.info.clone()),
                shared_used: resident.map(|m| m.shared),
                memory_used: resident.map(|m| m.total),
                power_watts: None,
                power_source: None,
            }
        }
    }

    // The caller must pair the property with its SDK buffer type.
    unsafe fn property<T: Copy + Default>(
        adapter: &IDXCoreAdapter,
        prop: DXCoreAdapterProperty,
    ) -> Option<T> {
        let mut value = T::default();
        unsafe { adapter.GetProperty(prop, size_of::<T>(), (&raw mut value).cast()) }.ok()?;
        Some(value)
    }

    fn description(adapter: &IDXCoreAdapter) -> Option<String> {
        let size = unsafe { adapter.GetPropertySize(DriverDescription) }.ok()?;
        if !(1..=4096).contains(&size) {
            return None;
        }
        let mut bytes = vec![0u8; size];
        unsafe { adapter.GetProperty(DriverDescription, bytes.len(), bytes.as_mut_ptr().cast()) }
            .ok()?;
        Some(adapter_name(&bytes))
    }
}

#[cfg(windows)]
use ops::{dxcore_call, enumerate_list, npu_list};

#[cfg(any(windows, test))]
fn adapter_name(bytes: &[u8]) -> String {
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    let text = String::from_utf8_lossy(&bytes[..end]);
    let trimmed = text.trim();
    if trimmed.is_empty() {
        "NPU".into()
    } else {
        trimmed.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flat_snapshot_distinguishes_idle_from_unavailable() {
        for util in [None, Some(0.0)] {
            let stats = NpuStats {
                id: "42".into(),
                name: "NPU".into(),
                util,
                ..Default::default()
            };
            assert_eq!(
                serde_json::to_value(stats).unwrap(),
                serde_json::json!({"id":"42", "name":"NPU", "util":util})
            );
        }
        let hw = super::super::Hardware::default();
        assert_eq!(
            serde_json::to_value(hw).unwrap()["npus"],
            serde_json::json!([])
        );
    }

    #[test]
    fn snapshots_keep_memory_and_driver_properties_with_the_selected_adapter() {
        let data = serde_json::json!({"npus": [
            {"id":"10", "name":"Contoso Neural", "util":0},
            {
                "id":"11", "name":"Contoso Neural", "util":null,
                "sharedUsed":0, "memoryUsed":4294967296u64,
                "info":{"sharedTotal":8589934592u64, "memoryTotal":12884901888u64,
                        "driverVersion":"32.0.20000.1000", "driverDate":"2026-09-17",
                        "physicalLocation":"PCI 0000:06:00.1"}
            }
        ]});
        let snapshot: super::super::Hardware = serde_json::from_value(data.clone()).unwrap();
        let legacy = &snapshot.npus[0];
        assert_eq!(legacy.util, Some(0.0));
        assert!(legacy.info.is_none());
        assert_eq!((legacy.shared_used, legacy.memory_used), (None, None));
        let current = &snapshot.npus[1];
        assert_eq!(current.util, None);
        assert_eq!(current.shared_used, Some(0));
        assert_eq!(current.memory_used, Some(1 << 32));
        let info = current.info.as_ref().unwrap();
        assert_eq!(info.memory_total, Some(12 << 30));
        assert_eq!(info.shared_total, Some(8 << 30));
        assert_eq!(serde_json::to_value(current).unwrap(), data["npus"][1]);
    }

    #[test]
    fn npu_power_fields_round_trip_and_omit_when_absent() {
        let powered = NpuStats {
            id: "72145".into(),
            name: "Hexagon NPU".into(),
            util: Some(0.0),
            power_watts: Some(0.0),
            power_source: Some(NpuPowerSource::EnergyMeter),
            ..Default::default()
        };
        let json = serde_json::to_value(&powered).unwrap();
        assert_eq!(json["powerWatts"], serde_json::json!(0.0));
        assert_eq!(json["powerSource"], serde_json::json!("energyMeter"));
        let decoded: NpuStats = serde_json::from_value(json).unwrap();
        assert_eq!(decoded, powered);
    }

    #[test]
    fn driver_description_trims_nul_and_whitespace_with_fallback() {
        assert_eq!(
            adapter_name(b"  Intel(R) AI Boost \0trailing"),
            "Intel(R) AI Boost"
        );
        assert_eq!(adapter_name(b"   \0"), "NPU");
    }
}
