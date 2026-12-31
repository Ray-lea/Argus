//! The read-only ctlPowerTelemetryGet ABI from Intel's igcl_api.h. Each item
//! carries its own support flag, units and scalar type; a zero is not missing.

use super::Header;
use crate::hardware::vendor_gpu::{GpuPowerSource, Reading, bounded};

const MHZ: i32 = 0;
const VOLTS: i32 = 3;
const CELSIUS: i32 = 5;
const JOULES: i32 = 6;
const SECONDS: i32 = 7;
const MILLIVOLTS: i32 = 13;
const BYTES: i32 = 8;
const RPM: i32 = 9; // CTL_UNITS_ANGULAR_SPEED_RPM
const GBPS: i32 = 12;

#[derive(Default)]
pub(super) struct Bandwidth {
    read: Option<(u64, f64)>,
    write: Option<(u64, f64)>,
}

fn rate(
    previous: &mut Option<(u64, f64)>,
    item: &Item,
    time: Option<f64>,
    direct: Option<&Item>,
) -> Option<f32> {
    // The v0 fields are cumulative bytes. Never round a large integer before subtraction.
    let bytes = match (item.supported != 0, item.units, item.kind) {
        (true, BYTES, 7) => Some(item.value),
        (true, BYTES, 6) if item.value <= i64::MAX as u64 => Some(item.value),
        _ => item
            .scalar(BYTES)
            .filter(|v| (0.0..=9_007_199_254_740_992.).contains(v))
            .map(|v| v as u64),
    };
    let current = bytes.zip(time.filter(|t| *t >= 0.));
    let before = std::mem::replace(previous, current);
    let valid = |v| bounded(v, 0., 100_000.);
    if let Some(v) = direct.and_then(|v| v.scalar(GBPS)).and_then(valid) {
        return Some(v);
    }
    let ((now, t), (old, at)) = current.zip(before)?;
    let delta = t - at;
    if !(0.001..=30.).contains(&delta) {
        return None;
    }
    valid(now.checked_sub(old)? as f64 / delta / 1e9)
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Item {
    supported: u8,
    units: i32,
    kind: i32,
    // Storage for ctl_data_value_t; Windows uses a little-endian scalar ABI.
    value: u64,
}

impl Item {
    fn scalar(&self, units: i32) -> Option<f64> {
        if self.supported == 0 || self.units != units {
            return None;
        }
        let value = match self.kind {
            0 => self.value as i8 as f64,
            1 => self.value as u8 as f64,
            2 => self.value as i16 as f64,
            3 => self.value as u16 as f64,
            4 => self.value as i32 as f64,
            5 => self.value as u32 as f64,
            6 => self.value as i64 as f64,
            7 => self.value as f64,
            8 => f32::from_bits(self.value as u32) as f64,
            9 => f64::from_bits(self.value),
            _ => return None,
        };
        value.is_finite().then_some(value)
    }
    /// `units/kind:value` whatever the units, for the diagnostics log.
    fn describe(&self) -> String {
        let value = match self.kind {
            0..=6 | 8 | 9 => Self { units: 0, ..*self }
                .scalar(0)
                .map_or_else(|| "nan".into(), |v| format!("{v}")),
            7 => self.value.to_string(),
            _ => format!("{:#x}", self.value),
        };
        format!("{}/{}:{value}", self.units, self.kind)
    }
}

#[repr(C)]
#[derive(Default)]
struct Psu {
    supported: u8,
    kind: i32,
    energy: Item,
    voltage: Item,
}

#[repr(C)]
#[derive(Default)]
pub(super) struct Telemetry {
    header: Header,
    timestamp: Item,
    gpu_energy: Item,
    gpu_voltage: Item,
    gpu_clock: Item,
    gpu_temperature: Item,
    activity: [Item; 3],
    gpu_limits: [u8; 5],
    vram_energy: Item,
    vram_voltage: Item,
    vram_clock: Item,
    vram_effective_clock: Item,
    vram_read: Item,
    vram_write: Item,
    vram_temperature: Item,
    vram_limits: [u8; 5],
    card_energy: Item,
    psu: [Psu; 5],
    fan: [Item; 5],
    // Version 1 starts here.
    gpu_vr_temp: Item,
    vram_vr_temp: Item,
    sa_vr_temp: Item,
    effective_clock: Item,
    percentages: [Item; 3],
    read_bandwidth: Item,
    write_bandwidth: Item,
}

impl Telemetry {
    fn new(version: u8) -> Self {
        Self {
            header: Header {
                size: if version == 0 {
                    std::mem::offset_of!(Self, gpu_vr_temp) as u32
                } else {
                    size_of::<Self>() as u32
                },
                version,
            },
            ..Default::default()
        }
    }

    /// The items the driver marks supported, as `name=units/kind:value`.
    pub(super) fn supported(&self) -> String {
        let extended = self.header.version >= 1 && self.header.size >= size_of::<Self>() as u32;
        let mut items: Vec<(String, &Item)> = vec![
            ("timestamp".into(), &self.timestamp),
            ("gpuEnergy".into(), &self.gpu_energy),
            ("gpuVoltage".into(), &self.gpu_voltage),
            ("gpuClock".into(), &self.gpu_clock),
            ("gpuTemperature".into(), &self.gpu_temperature),
            ("vramEnergy".into(), &self.vram_energy),
            ("vramVoltage".into(), &self.vram_voltage),
            ("vramClock".into(), &self.vram_clock),
            ("vramEffectiveClock".into(), &self.vram_effective_clock),
            ("vramRead".into(), &self.vram_read),
            ("vramWrite".into(), &self.vram_write),
            ("vramTemperature".into(), &self.vram_temperature),
            ("cardEnergy".into(), &self.card_energy),
        ];
        for (i, item) in self.activity.iter().enumerate() {
            items.push((format!("activity{i}"), item));
        }
        for (i, psu) in self
            .psu
            .iter()
            .enumerate()
            .filter(|(_, p)| p.supported != 0)
        {
            items.push((format!("psu{i}Energy"), &psu.energy));
            items.push((format!("psu{i}Voltage"), &psu.voltage));
        }
        for (i, item) in self.fan.iter().enumerate() {
            items.push((format!("fan{i}"), item));
        }
        if extended {
            items.extend([
                ("gpuVrTemperature".into(), &self.gpu_vr_temp),
                ("vramVrTemperature".into(), &self.vram_vr_temp),
                ("saVrTemperature".into(), &self.sa_vr_temp),
                ("effectiveClock".into(), &self.effective_clock),
                ("readBandwidth".into(), &self.read_bandwidth),
                ("writeBandwidth".into(), &self.write_bandwidth),
            ]);
            for (i, item) in self.percentages.iter().enumerate() {
                items.push((format!("percentage{i}"), item));
            }
        }
        let list = items
            .into_iter()
            .filter(|(_, item)| item.supported != 0)
            .map(|(name, item)| format!("{name}={}", item.describe()))
            .collect::<Vec<_>>();
        if list.is_empty() {
            "none".into()
        } else {
            list.join(" ")
        }
    }

    pub(super) fn details(&self, previous: &mut Bandwidth) -> crate::hardware::GpuDetails {
        let extended = self.header.version >= 1 && self.header.size >= size_of::<Self>() as u32;
        let temperature = |item: &Item| item.scalar(CELSIUS).and_then(|v| bounded(v, -40., 160.));
        let time = self.timestamp.scalar(SECONDS);
        let limits = self
            .gpu_limits
            .iter()
            .enumerate()
            .try_fold(0u8, |mask, (i, &flag)| {
                (flag <= 1).then_some(mask | (flag << i))
            });
        crate::hardware::GpuDetails {
            memory_c: temperature(&self.vram_temperature),
            core_vr_c: extended.then(|| temperature(&self.gpu_vr_temp)).flatten(),
            memory_vr_c: extended.then(|| temperature(&self.vram_vr_temp)).flatten(),
            effective_mhz: extended
                .then(|| self.effective_clock.scalar(MHZ))
                .flatten()
                .and_then(|v| bounded(v, 0., 20000.)),
            memory_mv: self
                .vram_voltage
                .scalar(VOLTS)
                .map(|v| v * 1000.)
                .or_else(|| self.vram_voltage.scalar(MILLIVOLTS))
                .and_then(|v| bounded(v, 0., 5000.)),
            read_gbps: rate(
                &mut previous.read,
                &self.vram_read,
                time,
                extended.then_some(&self.read_bandwidth),
            ),
            write_gbps: rate(
                &mut previous.write,
                &self.vram_write,
                time,
                extended.then_some(&self.write_bandwidth),
            ),
            policy: limits
                .filter(|m| *m != 0 || self.gpu_clock.supported != 0)
                .map(crate::hardware::GpuPolicy::Igcl),
            ..Default::default()
        }
    }

    /// `chip` keeps the previous GPU-chip energy sample; without one, where the
    /// chip is more than the GPU, no power is derived.
    pub(super) fn reading(&self, chip: Option<&mut Option<(f64, f64)>>) -> Reading {
        let watts = chip.and_then(|previous| self.power(previous));
        Reading {
            watts,
            source: watts.map(|_| GpuPowerSource::IgclChip),
            // #1180: a board can expose multiple tachometers, including
            // stopped fans. Keep the fastest valid one in the single RPM slot.
            fan_rpm: self
                .fan
                .iter()
                .filter_map(|item| item.scalar(RPM))
                .filter(|v| (0.0..=20_000.0).contains(v))
                .map(|v| v.round() as u32)
                .max(),
            temperature: self
                .gpu_temperature
                .scalar(CELSIUS)
                .and_then(|v| bounded(v, -100.0, 200.0)),
            clock: self
                .gpu_clock
                .scalar(MHZ)
                .and_then(|v| bounded(v, 0.0, 20_000.0))
                .map(|v| v as u32),
            memory_clock: self
                .vram_clock
                .scalar(MHZ)
                .and_then(|v| bounded(v, 0.0, 100_000.0))
                .map(|v| v as u32),
            voltage: self
                .gpu_voltage
                .scalar(VOLTS)
                .map(|v| v * 1000.0)
                .or_else(|| self.gpu_voltage.scalar(MILLIVOLTS))
                .and_then(|v| bounded(v, 0.0, 5000.0))
                .map(|v| v.round() as u32),
            ..Reading::default()
        }
    }

    fn power(&self, previous: &mut Option<(f64, f64)>) -> Option<f32> {
        let current = self
            .gpu_energy
            .scalar(JOULES)
            .zip(self.timestamp.scalar(SECONDS))
            .filter(|&(energy, time)| energy >= 0.0 && time >= 0.0);
        let before = std::mem::replace(previous, current);
        let ((energy, time), (before, at)) = current.zip(before)?;
        let elapsed = time - at;
        if !(0.001..=30.0).contains(&elapsed) {
            return None;
        }
        bounded((energy - before) / elapsed, 0.0, 2000.0)
    }
}

pub(super) fn query(
    version: &mut u8,
    mut read: impl FnMut(&mut Telemetry) -> i32,
) -> Option<Telemetry> {
    let mut telemetry = Telemetry::new(*version);
    let mut status = read(&mut telemetry);
    // Older drivers may only know the version-0 prefix of the struct. The
    // backing allocation still covers version 1; only version-0 fields are read.
    if *version != 0 && matches!(status, 0x40000009 | 0x4000000f) {
        *version = 0;
        telemetry = Telemetry::new(0);
        status = read(&mut telemetry);
    }
    (status == 0).then_some(telemetry)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(units: i32, value: f64) -> Item {
        Item {
            supported: 1,
            units,
            kind: 9,
            value: value.to_bits(),
        }
    }

    #[test]
    fn ffi_matches_x64_sdk_telemetry_layout() {
        assert_eq!(size_of::<Item>(), 24);
        assert_eq!(align_of::<Item>(), 8);
        assert_eq!(std::mem::offset_of!(Item, value), 16);
        assert_eq!(size_of::<Psu>(), 56);
        assert_eq!(size_of::<Telemetry>(), 1024);
        assert_eq!(std::mem::offset_of!(Telemetry, gpu_voltage), 56);
        assert_eq!(std::mem::offset_of!(Telemetry, gpu_clock), 80);
        assert_eq!(std::mem::offset_of!(Telemetry, gpu_temperature), 104);
        assert_eq!(std::mem::offset_of!(Telemetry, vram_clock), 256);
        assert_eq!(std::mem::offset_of!(Telemetry, gpu_vr_temp), 808);
        assert_eq!(std::mem::offset_of!(Telemetry, read_bandwidth), 976);
    }

    #[test]
    fn bandwidth_is_versioned_and_uses_device_time_and_integer_deltas() {
        let mut t = Telemetry::new(0);
        let mut previous = Bandwidth::default();
        t.timestamp = item(SECONDS, 1.);
        t.vram_read = Item {
            supported: 1,
            kind: 7,
            units: BYTES,
            value: 1 << 60,
        };
        t.read_bandwidth = item(GBPS, 51.);
        t.effective_clock = item(MHZ, 432.);
        t.gpu_limits = [1, 1, 0, 0, 0];
        assert_eq!(t.details(&mut previous).read_gbps, None);
        t.timestamp = item(SECONDS, 1.5);
        t.vram_read.value += 1_000_000_000;
        let d = t.details(&mut previous);
        assert_eq!(
            (d.read_gbps, d.write_gbps, d.effective_mhz),
            (Some(2.), None, None)
        );
        assert!(matches!(
            d.policy,
            Some(crate::hardware::GpuPolicy::Igcl(3))
        ));
        t.timestamp = item(SECONDS, 2.);
        t.vram_read.value = 0;
        assert_eq!(t.details(&mut previous).read_gbps, None);
        t.header = Telemetry::new(1).header;
        t.vram_voltage = item(VOLTS, 1.25);
        t.vram_temperature = item(CELSIUS, 56.);
        t.gpu_vr_temp = item(VOLTS, 50.);
        let d = t.details(&mut previous);
        assert_eq!(
            (
                d.read_gbps,
                d.effective_mhz,
                d.memory_mv,
                d.memory_c,
                d.core_vr_c
            ),
            (Some(51.), Some(432.), Some(1250.), Some(56.), None)
        );
    }

    #[test]
    fn both_versions_only_accept_supported_fans_in_rpm() {
        for version in [0, 1] {
            let mut t = Telemetry::new(version);
            t.fan = [
                item(4, 1200.),
                item(RPM, -1.),
                item(RPM, 65_535.),
                item(RPM, f64::NAN),
                item(RPM, 3000.),
            ];
            t.fan[4].supported = 0;
            assert_eq!(t.reading(None).fan_rpm, None);
            t.fan[1] = item(RPM, 0.);
            assert_eq!(t.reading(None).fan_rpm, Some(0));
            t.fan[2] = item(RPM, 1650.6);
            t.fan[3] = item(RPM, 1200.);
            assert_eq!(t.reading(None).fan_rpm, Some(1651));
        }
    }

    #[test]
    fn the_log_lists_supported_items_in_their_own_units() {
        let mut telemetry = Telemetry::new(0);
        assert_eq!(telemetry.supported(), "none");
        telemetry.gpu_clock = item(MHZ, 349.5);
        telemetry.fan[1] = item(4, 1200.0);
        // Version-1 items are never read from a version-0 answer.
        telemetry.effective_clock = item(MHZ, 1.0);
        assert_eq!(telemetry.supported(), "gpuClock=0/9:349.5 fan1=4/9:1200");
        telemetry.header.version = 1;
        telemetry.header.size = size_of::<Telemetry>() as u32;
        assert!(telemetry.supported().ends_with("effectiveClock=0/9:1"));
    }

    #[test]
    fn supported_idle_readings_survive_without_fabricating_unsupported_fields() {
        let mut telemetry = Telemetry::new(1);
        let empty = telemetry.reading(Some(&mut None));
        assert_eq!(
            (empty.temperature, empty.clock, empty.voltage),
            (None, None, None)
        );
        telemetry.gpu_temperature = item(CELSIUS, 35.0);
        telemetry.gpu_clock = item(MHZ, 349.4);
        telemetry.gpu_voltage = item(VOLTS, 0.8);
        telemetry.vram_clock = item(MHZ, 1797.0);
        let active = telemetry.reading(Some(&mut None));
        assert_eq!(
            (active.temperature, active.clock, active.voltage),
            (Some(35.0), Some(349), Some(800))
        );
        assert_eq!(active.memory_clock, Some(1797));
        telemetry.gpu_clock = item(MHZ, 0.0);
        telemetry.gpu_voltage = item(VOLTS, 0.0);
        let idle = telemetry.reading(Some(&mut None));
        assert_eq!((idle.clock, idle.voltage), (Some(0), Some(0)));
        telemetry.gpu_clock.supported = 0;
        telemetry.gpu_voltage = item(MILLIVOLTS, 725.0);
        let partial = telemetry.reading(Some(&mut None));
        assert_eq!((partial.clock, partial.voltage), (None, Some(725)));
    }

    #[test]
    fn all_scalar_types_are_decoded_with_units_and_validity_checks() {
        for (kind, value, expected) in [
            (0, 0xff, -1.0),
            (1, 0xff, 255.0),
            (2, 0xffff, -1.0),
            (3, 0xffff, 65535.0),
            (4, 0xffff_ffff, -1.0),
            (5, 0xffff_ffff, u32::MAX as f64),
            (6, u64::MAX, -1.0),
            (7, u64::MAX, u64::MAX as f64),
            (8, 35.5f32.to_bits() as u64, 35.5),
            (9, 35.5f64.to_bits(), 35.5),
        ] {
            assert_eq!(
                Item {
                    supported: 1,
                    units: CELSIUS,
                    kind,
                    value
                }
                .scalar(CELSIUS),
                Some(expected)
            );
        }
        for value in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert_eq!(item(CELSIUS, value).scalar(CELSIUS), None);
        }
        assert_eq!(item(VOLTS, 35.0).scalar(CELSIUS), None);
        assert_eq!(
            Item {
                kind: 10,
                ..item(CELSIUS, 35.0)
            }
            .scalar(CELSIUS),
            None
        );
        let mut telemetry = Telemetry::new(1);
        telemetry.gpu_temperature = item(CELSIUS, 1000.0);
        telemetry.gpu_clock = item(MHZ, -1.0);
        telemetry.gpu_voltage = item(VOLTS, 10.0);
        let invalid = telemetry.reading(Some(&mut None));
        assert_eq!(
            (invalid.temperature, invalid.clock, invalid.voltage),
            (None, None, None)
        );
    }

    #[test]
    fn chip_power_uses_gpu_energy_and_device_time_without_crossing_gaps() {
        let mut telemetry = Telemetry::new(1);
        let mut previous = None;
        let mut sample = |energy, time| {
            telemetry.gpu_energy = item(JOULES, energy);
            telemetry.timestamp = item(SECONDS, time);
            telemetry.power(&mut previous)
        };
        assert_eq!(sample(100.0, 1000.0), None);
        assert_eq!(sample(100.014, 1001.0), Some(0.014));
        assert_eq!(sample(100.014, 1002.0), Some(0.0));
        assert_eq!(sample(100.014, 1002.0), None);
        assert_eq!(sample(0.0, 1003.0), None);
        assert_eq!(sample(1.0, 1040.0), None);
        assert_eq!(sample(f64::NAN, 1041.0), None);
        assert_eq!(sample(2.0, 1042.0), None);
        assert_eq!(sample(3.0, 1043.0), Some(1.0));
    }

    #[test]
    fn old_driver_layout_is_negotiated_only_for_version_or_size_errors() {
        for error in [0x40000009, 0x4000000f] {
            let mut version = 1;
            let mut calls = Vec::new();
            assert!(
                query(&mut version, |data| {
                    calls.push((data.header.version, data.header.size));
                    if data.header.version == 1 { error } else { 0 }
                })
                .is_some()
            );
            assert_eq!(calls, [(1, 1024), (0, 808)]);
            assert_eq!(version, 0);
        }
        let mut calls = 0;
        assert!(
            query(&mut 1, |_| {
                calls += 1;
                0x4000000a
            })
            .is_none()
        );
        assert_eq!(calls, 1);
    }

    #[test]
    fn telemetry_without_power_domains_recovers_and_drops_failed_energy_intervals() {
        use super::super::{Device, Queries};
        use crate::hardware::query::Retry;
        use std::cell::Cell;
        use std::time::{Duration, Instant};

        struct Driver {
            calls: Cell<u32>,
            failed: Cell<bool>,
            energy: Cell<f64>,
            time: Cell<f64>,
        }
        unsafe extern "C" fn read(handle: *mut std::ffi::c_void, data: *mut Telemetry) -> i32 {
            let driver = unsafe { &*handle.cast::<Driver>() };
            driver.calls.set(driver.calls.get() + 1);
            if driver.failed.get() {
                return 0x4000000a;
            }
            let data = unsafe { &mut *data };
            data.gpu_clock = item(MHZ, 0.0);
            data.gpu_temperature = item(CELSIUS, 35.0);
            data.gpu_energy = item(JOULES, driver.energy.get());
            data.timestamp = item(SECONDS, driver.time.get());
            0
        }
        let driver = Driver {
            calls: Cell::new(0),
            failed: Cell::new(false),
            energy: Cell::new(10.0),
            time: Cell::new(100.0),
        };
        let queries = Queries {
            telemetry: Some(read),
            ..Default::default()
        };
        let device = |chip_energy| Device {
            pci: if chip_energy { (3, 0, 0) } else { (0, 2, 0) },
            handle: (&raw const driver).cast_mut().cast(),
            domain: None,
            telemetry_query: Retry::default(),
            telemetry_version: 1,
            chip_energy,
            previous: None,
            bandwidth: Default::default(),
            described: false,
        };
        let mut integrated = device(false);
        let mut device = device(true);
        let now = Instant::now();
        let first = queries.sample(&mut device, now);
        assert_eq!(
            (first.temperature, first.clock, first.watts),
            (Some(35.0), Some(0), None)
        );
        driver.energy.set(driver.energy.get() + 1.0);
        driver.time.set(driver.time.get() + 1.0);
        let second = queries.sample(&mut device, now + Duration::from_secs(1));
        assert_eq!(second.watts, Some(1.0));
        assert!(matches!(second.source, Some(GpuPowerSource::IgclChip)));
        driver.failed.set(true);
        let failed = queries.sample(&mut device, now + Duration::from_secs(2));
        assert_eq!(
            (failed.temperature, failed.clock, failed.watts),
            (None, None, None)
        );
        driver.failed.set(false);
        assert_eq!(
            queries
                .sample(&mut device, now + Duration::from_secs(3))
                .temperature,
            None
        );
        assert_eq!(driver.calls.get(), 3);
        driver.time.set(driver.time.get() + 6.0);
        let recovered = queries.sample(&mut device, now + Duration::from_secs(7));
        assert_eq!((recovered.temperature, recovered.watts), (Some(35.0), None));
        driver.time.set(driver.time.get() + 1.0);
        assert_eq!(
            queries
                .sample(&mut device, now + Duration::from_secs(8))
                .watts,
            Some(0.0)
        );
        // Processor graphics keeps its telemetry but not the package energy.
        for second in 9..12 {
            driver.energy.set(driver.energy.get() + 20.0);
            driver.time.set(driver.time.get() + 1.0);
            let reading = queries.sample(&mut integrated, now + Duration::from_secs(second));
            assert_eq!(
                (reading.temperature, reading.clock, reading.watts),
                (Some(35.0), Some(0), None)
            );
            assert!(reading.source.is_none());
        }
    }
}
