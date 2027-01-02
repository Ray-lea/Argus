//! Core temperature of NVIDIA cards that neither WDDM nor NVML gives one for:
//! Quadro K600 (#787) and GeForce 940M (#1338). Loaded for such a card only.
//! Function IDs and structures: NVIDIA's public nvapi_interface.h and nvapi.h
//! (github.com/NVIDIA/nvapi, commit 51e5aae4bc40).
use std::ffi::c_void;

use windows::core::{s, w};

use super::{Library, Pci, Reading, bounded};

type Handle = *mut c_void;
type Status = i32;
const OK: Status = 0;
/// `NVAPI_MAX_PHYSICAL_GPUS`.
const MAX_GPUS: usize = 64;
/// `NVAPI_THERMAL_TARGET_GPU`, the core, and `NVAPI_THERMAL_TARGET_ALL`.
const CORE: i32 = 1;
const ALL_SENSORS: u32 = 15;

type Query = unsafe extern "C" fn(u32) -> *const c_void;
type Plain = unsafe extern "C" fn() -> Status;
type Enumerate = unsafe extern "C" fn(*mut [Handle; MAX_GPUS], *mut u32) -> Status;
type Number = unsafe extern "C" fn(Handle, *mut u32) -> Status;
type Thermal = unsafe extern "C" fn(Handle, u32, *mut ThermalSettings) -> Status;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Sensor {
    controller: i32,
    default_min: i32,
    default_max: i32,
    current: i32,
    target: i32,
}

/// `NV_GPU_THERMAL_SETTINGS_V2`.
#[repr(C)]
#[derive(Default)]
struct ThermalSettings {
    version: u32,
    count: u32,
    sensors: [Sensor; 3],
}

impl ThermalSettings {
    fn new() -> Self {
        Self {
            version: (2 << 16) | size_of::<Self>() as u32,
            ..Self::default()
        }
    }

    /// Zero is a sensor the driver does not read.
    fn core(&self) -> Option<f32> {
        self.sensors
            .iter()
            .take(self.count as usize)
            .find(|sensor| sensor.target == CORE)
            .and_then(|sensor| bounded(f64::from(sensor.current), 1.0, 150.0))
    }
}

pub(super) struct Nvapi {
    devices: Vec<(Pci, Handle)>,
    thermal: Thermal,
    unload: Plain,
    _library: Library,
}

unsafe fn entry<F: Copy>(query: Query, id: u32) -> Option<F> {
    let function = unsafe { query(id) };
    assert_eq!(size_of::<F>(), size_of_val(&function));
    (!function.is_null()).then(|| unsafe { std::mem::transmute_copy(&function) })
}

impl Nvapi {
    pub fn load() -> Option<Self> {
        let library = Library::load(w!("nvapi64.dll"))?;
        // SAFETY: the library outlives every call, and the signatures match
        // the declarations named above. Every entry is resolved before
        // initialization, so a partial driver install leaves nothing open.
        unsafe {
            let query: Query = library.export(s!("nvapi_QueryInterface"))?;
            let initialize: Plain = entry(query, 0x0150_e828)?;
            let unload: Plain = entry(query, 0xd22b_dd7e)?;
            let enumerate: Enumerate = entry(query, 0xe5ac_921f)?;
            let bus: Number = entry(query, 0x1be0_b8e5)?;
            let slot: Number = entry(query, 0x2a0a_350f)?;
            let thermal: Thermal = entry(query, 0xe364_0a56)?;
            if initialize() != OK {
                return None;
            }
            // From here on, dropping it balances the initialization.
            let mut nvapi = Self {
                devices: Vec::new(),
                thermal,
                unload,
                _library: library,
            };
            let mut handles = [std::ptr::null_mut(); MAX_GPUS];
            let mut count = 0;
            if enumerate(&mut handles, &mut count) != OK {
                return None;
            }
            let number = |query: Number, gpu| {
                let mut value = 0;
                (query(gpu, &mut value) == OK).then_some(value)
            };
            nvapi.devices = handles
                .into_iter()
                .take(count as usize)
                .filter_map(|gpu| {
                    // The graphics function of a card is always function 0.
                    Some(((number(bus, gpu)?, number(slot, gpu)?, 0), gpu))
                })
                .collect();
            (!nvapi.devices.is_empty()).then_some(nvapi)
        }
    }

    pub fn sample(&self, asked: &[Pci]) -> Vec<(Pci, Reading)> {
        self.devices
            .iter()
            .filter(|(pci, _)| asked.contains(pci))
            .map(|&(pci, gpu)| {
                let mut settings = ThermalSettings::new();
                // SAFETY: the handle and the versioned buffer are valid. A card
                // that is powered down answers with an error and stays asleep.
                let status = unsafe { (self.thermal)(gpu, ALL_SENSORS, &mut settings) };
                let temperature = (status == OK).then(|| settings.core()).flatten();
                (
                    pci,
                    Reading {
                        temperature,
                        ..Reading::default()
                    },
                )
            })
            .collect()
    }
}

impl Drop for Nvapi {
    fn drop(&mut self) {
        // SAFETY: paired with the initialization in `load`.
        unsafe { (self.unload)() };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_core_sensor_is_told_apart_from_the_board_and_empty_slots() {
        assert_eq!(size_of::<ThermalSettings>(), 68);
        let mut settings = ThermalSettings::new();
        assert_eq!(settings.version, 0x2_0044);
        let sensor = |target, current| Sensor {
            target,
            current,
            ..Sensor::default()
        };
        settings.sensors = [sensor(8, 41), sensor(CORE, 64), sensor(2, 70)];
        // The driver says how many of the slots it filled.
        for (count, expected) in [(0, None), (1, None), (2, Some(64.)), (9, Some(64.))] {
            settings.count = count;
            assert_eq!(settings.core(), expected);
        }
        for (current, expected) in [(0, None), (-5, None), (151, None), (1, Some(1.))] {
            settings.sensors[1].current = current;
            assert_eq!(settings.core(), expected);
        }
    }

    #[test]
    #[ignore = "Requires an NVIDIA card, which it wakes"]
    fn live_core_temperature_agrees_with_nvml() {
        let nvapi = Nvapi::load().expect("load NVAPI");
        let nvml = crate::hardware::nvml::Nvml::load().expect("load NVML");
        let asked: Vec<_> = nvapi.devices.iter().map(|(pci, _)| *pci).collect();
        for ((bus, device, function), reading) in nvapi.sample(&asked) {
            let other = nvml.temperature(bus, device, function);
            println!("NVAPI {:?}, NVML {other:?}", reading.temperature);
            let difference = reading.temperature.unwrap() - other.unwrap();
            assert!(difference.abs() <= 2.0);
        }
    }
}
