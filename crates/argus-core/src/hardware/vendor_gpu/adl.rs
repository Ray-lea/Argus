//! Read-only ADL2 ABI from GPUOpen's display-library headers. PMLog covers
//! modern Radeon GPUs; Overdrive 5/6 supplies the older-driver fallback.

use super::{GpuPowerSource, Library, Pci, Reading, bounded};
use std::ffi::c_void;
use windows::Win32::System::Memory::{GetProcessHeap, HEAP_FLAGS, HeapAlloc};
use windows::core::{s, w};

type Context = *mut c_void;
type Destroy = unsafe extern "C" fn(Context) -> i32;
type PmLog = unsafe extern "C" fn(Context, i32, *mut Log) -> i32;
type Power = unsafe extern "C" fn(Context, i32, i32, *mut i32) -> i32;
type Temperature = unsafe extern "C" fn(Context, i32, i32, *mut Temp) -> i32;
type Current = unsafe extern "C" fn(Context, i32, *mut Activity) -> i32;
type Family = unsafe extern "C" fn(Context, i32, *mut i32, *mut i32) -> i32;

#[repr(C)]
struct Adapter {
    size: i32,
    index: i32,
    udid: [u8; 256],
    bus: i32,
    device: i32,
    function: i32,
    vendor: i32,
    name: [u8; 256],
    display: [u8; 256],
    present: i32,
    exists: i32,
    driver: [u8; 256],
    driver_ext: [u8; 256],
    pnp: [u8; 256],
    display_index: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Sensor {
    supported: i32,
    value: i32,
}
#[repr(C)]
struct Log {
    size: i32,
    sensors: [Sensor; 256],
}
#[repr(C)]
struct Temp {
    size: i32,
    millidegrees: i32,
}
#[repr(C)]
struct Activity {
    size: i32,
    clock: i32,
    memory: i32,
    voltage: i32,
    rest: [i32; 6],
}

pub(super) struct Adl {
    _library: Library,
    context: Context,
    destroy: Destroy,
    log: Option<PmLog>,
    power: Option<Power>,
    temperature: Option<Temperature>,
    activity: Option<Current>,
    family: Option<Family>,
    adapters: Vec<Device>,
}

struct Device {
    pci: Pci,
    index: i32,
    scope: Option<PowerScope>,
    /// Whether this enumeration logged the adapter's PMLog sensors yet.
    described: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum PowerScope {
    Discrete,
    Graphics,
    Unavailable,
}

/// Granite Ridge (13C0) and Raphael (164E), both Radeon 610M on the same I/O
/// die.
const UNVERIFIED_GRAPHICS: [&[u8]; 2] = [b"DEV_13C0", b"DEV_164E"];

fn initial_scope(pnp: &[u8]) -> Option<PowerScope> {
    // Granite Ridge's two-CU graphics reports tens of watts from PMLog's GFX
    // field even with idle engines, and its domain is unverified. Raphael
    // shares that graphics block, so it is held back until measured as well.
    let id = pnp.split(|&b| b == 0).next().unwrap_or_default();
    id.split(|&b| b == b'&')
        .any(|part| {
            UNVERIFIED_GRAPHICS
                .iter()
                .any(|device| part.eq_ignore_ascii_case(device))
        })
        .then_some(PowerScope::Unavailable)
}

/// The PCI address of an AMD adapter ADL lists as present or existing. With
/// the display off or over Remote Desktop, ADL reports every index of a GPU
/// as not present but still existing, and PMLog keeps answering for it
/// (GitHub issue 681).
fn listed(adapter: &Adapter) -> Option<Pci> {
    if (adapter.present == 0 && adapter.exists == 0)
        || !matches!(adapter.vendor, 1002 | 0x1002)
        || !(0..=255).contains(&adapter.bus)
        || !(0..=31).contains(&adapter.device)
        || !(0..=7).contains(&adapter.function)
    {
        return None;
    }
    Some((
        adapter.bus as u32,
        adapter.device as u32,
        adapter.function as u32,
    ))
}

unsafe extern "C" fn allocate(size: i32) -> *mut c_void {
    if !(1..=16_777_216).contains(&size) {
        return std::ptr::null_mut();
    }
    unsafe {
        GetProcessHeap()
            .map(|h| HeapAlloc(h, HEAP_FLAGS(0), size as usize))
            .unwrap_or_default()
    }
}

impl Adl {
    pub fn load() -> Option<Self> {
        let library = Library::load(w!("atiadlxx.dll"))?;
        unsafe {
            let create: unsafe extern "C" fn(
                unsafe extern "C" fn(i32) -> *mut c_void,
                i32,
                *mut Context,
            ) -> i32 = library.export(s!("ADL2_Main_Control_Create"))?;
            let destroy: Destroy = library.export(s!("ADL2_Main_Control_Destroy"))?;
            let count: unsafe extern "C" fn(Context, *mut i32) -> i32 =
                library.export(s!("ADL2_Adapter_NumberOfAdapters_Get"))?;
            let info: unsafe extern "C" fn(Context, *mut Adapter, i32) -> i32 =
                library.export(s!("ADL2_Adapter_AdapterInfo_Get"))?;
            let mut context = std::ptr::null_mut();
            if create(allocate, 1, &mut context) != 0 || context.is_null() {
                return None;
            }
            let mut result = Self {
                context,
                destroy,
                log: library.export(s!("ADL2_New_QueryPMLogData_Get")),
                power: library.export(s!("ADL2_Overdrive6_CurrentPower_Get")),
                temperature: library.export(s!("ADL2_Overdrive5_Temperature_Get")),
                activity: library.export(s!("ADL2_Overdrive5_CurrentActivity_Get")),
                family: library.export(s!("ADL2_Adapter_ASICFamilyType_Get")),
                _library: library,
                adapters: Vec::new(),
            };
            let mut n = 0;
            if count(context, &mut n) != 0 || !(1..=64).contains(&n) {
                return None;
            }
            let mut adapters: Vec<Adapter> = (0..n).map(|_| std::mem::zeroed()).collect();
            for adapter in &mut adapters {
                adapter.size = size_of::<Adapter>() as i32;
            }
            if info(
                context,
                adapters.as_mut_ptr(),
                (adapters.len() * size_of::<Adapter>()) as i32,
            ) != 0
            {
                return None;
            }
            // Present indices first, so a GPU keeps the one that drives a
            // display when it has both kinds.
            adapters.sort_by_key(|adapter| adapter.present == 0);
            for adapter in &adapters {
                let Some(pci) = listed(adapter) else {
                    continue;
                };
                // ADL can expose two display indices for the same physical GPU.
                if !result.adapters.iter().any(|device| device.pci == pci) {
                    result.adapters.push(Device {
                        pci,
                        index: adapter.index,
                        scope: initial_scope(&adapter.pnp).or_else(|| initial_scope(&adapter.udid)),
                        described: false,
                    });
                }
            }
            Some(result)
        }
    }

    pub fn sample(&mut self, asked: &[Pci]) -> Vec<(Pci, Reading)> {
        self.adapters
            .iter_mut()
            .filter(|device| asked.contains(&device.pci))
            .map(|device| {
                let index = device.index;
                // Asked when the adapter's power gate first permits driver I/O,
                // and again after a failed call: one failure must not demote a
                // discrete GPU for the life of this ADL context.
                let scope = match device.scope {
                    Some(scope) => scope,
                    None => {
                        let answer = self.family.map(|query| {
                            let (mut flags, mut valid) = (0, 0);
                            (unsafe { query(self.context, index, &mut flags, &mut valid) } == 0)
                                .then_some((flags, valid))
                        });
                        let (scope, settled) = asic_scope(answer);
                        if settled {
                            device.scope = Some(scope);
                        }
                        scope
                    }
                };
                let mut reading = Reading::default();
                if let Some(query) = self.log {
                    let mut log = Log {
                        size: size_of::<Log>() as i32,
                        sensors: [Sensor::default(); 256],
                    };
                    if unsafe { query(self.context, index, &mut log) } == 0 {
                        reading = decode(&log, scope);
                        if !std::mem::replace(&mut device.described, true) {
                            log::info!(
                                target: "argus_diagnostics",
                                "adl pmlog sensors; bus={}; scope={scope:?}; supported={}",
                                device.pci.0,
                                supported(&log)
                            );
                        }
                    }
                }
                if scope == PowerScope::Discrete
                    && reading.watts.is_none()
                    && let Some(query) = self.power
                {
                    let mut power = 0;
                    // OD6 TOTAL_POWER is ASIC power in Q8 watts, not board power.
                    if unsafe { query(self.context, index, 0, &mut power) } == 0 {
                        reading.watts = bounded(power as f64 / 256.0, 0.0, 2000.0);
                        reading.source = reading.watts.map(|_| GpuPowerSource::AdlChip);
                    }
                }
                if reading.temperature.is_none()
                    && let Some(query) = self.temperature
                {
                    let mut temp = Temp {
                        size: size_of::<Temp>() as i32,
                        millidegrees: 0,
                    };
                    if unsafe { query(self.context, index, 0, &mut temp) } == 0 {
                        reading.temperature =
                            bounded(temp.millidegrees as f64 / 1000.0, -20.0, 150.0);
                    }
                }
                if let Some(query) = self.activity {
                    let mut activity = Activity {
                        size: size_of::<Activity>() as i32,
                        clock: 0,
                        memory: 0,
                        voltage: 0,
                        rest: [0; 6],
                    };
                    if unsafe { query(self.context, index, &mut activity) } == 0 {
                        reading.clock = reading.clock.or_else(|| {
                            bounded(activity.clock as f64 / 100.0, 1.0, 10_000.0).map(|v| v as u32)
                        });
                        reading.memory_clock = reading.memory_clock.or_else(|| {
                            bounded(activity.memory as f64 / 100.0, 1.0, 20_000.0).map(|v| v as u32)
                        });
                        reading.voltage = reading.voltage.or_else(|| {
                            bounded(activity.voltage as f64, 1.0, 3000.0).map(|v| v as u32)
                        });
                    }
                }
                (device.pci, reading)
            })
            .collect()
    }
}

fn discrete_asic(flags: i32, valid: i32) -> bool {
    // ADL_ASIC_DISCRETE, INTEGRATED and FUSION. Require positive identification
    // before attributing a whole board or ASIC to a single GPU.
    flags & valid & (1 | 2 | 32) == 1
}

/// The power scope from `ADL2_Adapter_ASICFamilyType_Get`, and whether it is
/// settled. `answer` is None when the driver lacks the export and `Some(None)`
/// when the call failed; only a failed call is asked again with the next read.
fn asic_scope(answer: Option<Option<(i32, i32)>>) -> (PowerScope, bool) {
    match answer {
        Some(Some((flags, valid))) => (
            if discrete_asic(flags, valid) {
                PowerScope::Discrete
            } else {
                PowerScope::Graphics
            },
            true,
        ),
        Some(None) => (PowerScope::Graphics, false),
        None => (PowerScope::Graphics, true),
    }
}

/// The sensors the driver marks supported, as `id=raw` in ADL_PMLOG_SENSORS
/// order, for telling which a reading came from on an unfamiliar board.
fn supported(log: &Log) -> String {
    let list = log
        .sensors
        .iter()
        .enumerate()
        .filter(|(_, sensor)| sensor.supported != 0)
        .map(|(id, sensor)| format!("{id}={}", sensor.value))
        .collect::<Vec<_>>();
    if list.is_empty() {
        "none".into()
    } else {
        list.join(" ")
    }
}

fn decode(log: &Log, scope: PowerScope) -> Reading {
    let read = |id: usize, low, high| {
        let sensor = log.sensors[id];
        (sensor.supported != 0)
            .then(|| bounded(sensor.value as f64, low, high))
            .flatten()
    };
    let power = match scope {
        PowerScope::Discrete => read(73, 0.0, 2000.0)
            .map(|v| (v, GpuPowerSource::AdlBoard))
            .or_else(|| read(23, 0.0, 2000.0).map(|v| (v, GpuPowerSource::AdlChip))),
        PowerScope::Graphics => read(30, 0.0, 2000.0).map(|v| (v, GpuPowerSource::AdlGfx)),
        PowerScope::Unavailable => None,
    };
    Reading {
        details: crate::hardware::GpuDetails {
            // ADL_PMLOG_SENSORS. FAN_PERCENTAGE is relative to maximum RPM.
            hotspot_c: read(27, 1., 160.),
            memory_c: read(9, 1., 160.),
            core_vr_c: read(10, 1., 160.),
            memory_vr_c: read(11, 1., 160.),
            soc_vr_c: read(24, 1., 160.),
            fan_percent: read(15, 0., 100.),
            memory_activity: read(20, 0., 100.),
            policy: (log.sensors[35].supported != 0 && log.sensors[35].value >= 0)
                .then(|| crate::hardware::GpuPolicy::Adl(log.sensors[35].value as u32)),
            ..Default::default()
        },
        watts: power.map(|(watts, _)| watts),
        source: power.map(|(_, source)| source),
        temperature: read(8, -20.0, 150.0),
        clock: read(1, 1.0, 10_000.0).map(|v| v as u32),
        memory_clock: read(2, 1.0, 20_000.0).map(|v| v as u32),
        voltage: read(21, 1.0, 3000.0).map(|v| v as u32),
        ..Reading::default()
    }
}

impl Drop for Adl {
    fn drop(&mut self) {
        unsafe {
            (self.destroy)(self.context);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pmlog_respects_support_and_different_sensors() {
        let mut log = Log {
            size: 2052,
            sensors: [Sensor::default(); 256],
        };
        for (id, value) in [
            (8, 45),
            (27, 71),
            (9, 58),
            (10, 64),
            (11, 65),
            (24, 66),
            (15, 0),
            (20, 101),
            (35, 3),
        ] {
            log.sensors[id] = Sensor {
                supported: 1,
                value,
            };
        }
        let r = decode(&log, PowerScope::Discrete);
        let d = r.details;
        assert_eq!(
            (r.temperature, d.hotspot_c, d.memory_c),
            (Some(45.), Some(71.), Some(58.))
        );
        assert_eq!(
            (d.core_vr_c, d.memory_vr_c, d.soc_vr_c),
            (Some(64.), Some(65.), Some(66.))
        );
        assert_eq!((d.fan_percent, d.memory_activity), (Some(0.), None));
        assert!(matches!(d.policy, Some(crate::hardware::GpuPolicy::Adl(3))));
        log.sensors[27].supported = 0;
        assert_eq!(decode(&log, PowerScope::Discrete).details.hotspot_c, None);
        assert_eq!(
            supported(&log),
            "8=45 9=58 10=64 11=65 15=0 20=101 24=66 35=3"
        );
        assert_eq!(
            supported(&Log {
                size: 2052,
                sensors: [Sensor::default(); 256]
            }),
            "none"
        );
    }
    #[test]
    fn distinguishes_board_from_chip_and_missing_from_zero() {
        assert_eq!(size_of::<Adapter>(), 1572);
        assert_eq!(size_of::<Log>(), 2052);
        let mut log = Log {
            size: 2052,
            sensors: [Sensor::default(); 256],
        };
        assert!(decode(&log, PowerScope::Discrete).watts.is_none());
        log.sensors[23] = Sensor {
            supported: 1,
            value: 23,
        };
        assert_eq!(decode(&log, PowerScope::Discrete).watts, Some(23.0));
        assert_eq!(
            decode(&log, PowerScope::Discrete).source,
            Some(GpuPowerSource::AdlChip)
        );
        log.sensors[73] = Sensor {
            supported: 1,
            value: 0,
        };
        assert_eq!(decode(&log, PowerScope::Discrete).watts, Some(0.0));
        assert!(matches!(
            decode(&log, PowerScope::Discrete).source,
            Some(GpuPowerSource::AdlBoard)
        ));
        log.sensors[73].value = -1;
        assert_eq!(decode(&log, PowerScope::Discrete).watts, Some(23.0));
    }

    #[test]
    fn only_a_discrete_gpu_owns_the_whole_asic() {
        assert!(discrete_asic(1 | 4, 175));
        for (flags, valid) in [(34, 175), (3, 3), (1, 0), (0, 1)] {
            assert!(!discrete_asic(flags, valid));
        }
        // A failed type query is asked again; an answer or a missing export settles.
        assert_eq!(
            asic_scope(Some(Some((1 | 4, 175)))),
            (PowerScope::Discrete, true)
        );
        assert_eq!(
            asic_scope(Some(Some((34, 175)))),
            (PowerScope::Graphics, true)
        );
        assert_eq!(asic_scope(Some(None)), (PowerScope::Graphics, false));
        assert_eq!(asic_scope(None), (PowerScope::Graphics, true));
        let mut log = Log {
            size: size_of::<Log>() as i32,
            sensors: [Sensor::default(); 256],
        };
        for id in [23, 33, 73] {
            log.sensors[id] = Sensor {
                supported: 1,
                value: 130,
            };
        }
        assert_eq!(decode(&log, PowerScope::Graphics).watts, None);
        assert_eq!(
            initial_scope(b"PCI_VEN_1002&DEV_13c0&REV_C1"),
            Some(PowerScope::Unavailable)
        );
        assert_eq!(
            initial_scope(b"PCI\\VEN_1002&DEV_164E&SUBSYS_00000000&REV_C9\0"),
            Some(PowerScope::Unavailable)
        );
        assert_eq!(initial_scope(b"PCI_VEN_1002&DEV_13C1"), None);
        assert_eq!(initial_scope(b"PCI_VEN_1002&DEV_13C1\0&DEV_164E"), None);
        for watts in [0, 3, 31] {
            log.sensors[30] = Sensor {
                supported: 1,
                value: watts,
            };
            assert_eq!(decode(&log, PowerScope::Unavailable).watts, None);
            let reading = decode(&log, PowerScope::Graphics);
            assert_eq!(reading.watts, Some(watts as f32));
            assert_eq!(reading.source, Some(GpuPowerSource::AdlGfx));
        }
    }
    #[test]
    fn lists_gpus_that_exist_without_being_present() {
        let adapter = |vendor, present, exists| {
            // SAFETY: every field is a plain integer or byte array.
            let mut adapter: Adapter = unsafe { std::mem::zeroed() };
            (adapter.vendor, adapter.bus, adapter.device) = (vendor, 45, 0);
            (adapter.present, adapter.exists) = (present, exists);
            adapter
        };
        assert_eq!(listed(&adapter(0x1002, 1, 1)), Some((45, 0, 0)));
        assert_eq!(listed(&adapter(0x1002, 0, 1)), Some((45, 0, 0)));
        assert_eq!(listed(&adapter(1002, 1, 0)), Some((45, 0, 0)));
        assert_eq!(listed(&adapter(0x1002, 0, 0)), None);
        assert_eq!(listed(&adapter(0x10DE, 1, 1)), None);
    }
}
