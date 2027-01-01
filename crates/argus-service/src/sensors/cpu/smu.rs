//! Fixed SMU telemetry calls only. Table layouts are exact-version matches;
//! no arbitrary mailbox command, address or physical-memory access is exposed.
mod dragon_range;
pub(super) use dragon_range::incomplete_sample;
mod krackan_point;
mod power_header;

use std::sync::OnceLock;
use std::time::{Duration, Instant};

use argus_core::hardware::{
    CoreTemperature, CpuMetric, CpuMetricKind as Kind, CpuSensorSource as Source, CpuSensors,
    SmuState, UnsupportedSmuTable,
};
use serde::Deserialize;

use super::telemetry::CoreSampler;
use super::{AMD_READING_MAX_AGE, Identity, Module, PciGuard, known_smu, valid};

pub(super) const BLOB: &[u8] = include_bytes!("../../../vendor/pawnio/RyzenSMU.bin");

#[derive(Debug, Deserialize)]
struct Processor {
    family: u32,
    first: u32,
    last: u32,
}

#[derive(Debug, Deserialize)]
pub(super) struct Layout {
    version: u32,
    processor: Option<Processor>,
    bytes: usize,
    power_header: Option<power_header::PowerHeader>,
    fclk: i32,
    uclk: i32,
    mclk: i32,
    soc_voltage: i32,
    vddp: i32,
    vddg_iod: i32,
    vddg_ccd: i32,
    misc_voltage: i32,
    svi3: i32,
    stride: i32,
    rails: usize,
}

impl Layout {
    fn sample_cells(&self) -> usize {
        // Header-only layouts need no access to the unverified tail.
        let bytes = self.power_header.as_ref().map_or(self.bytes, |h| h.bytes());
        bytes.min(self.bytes).min(4096).div_ceil(8)
    }
}

fn layouts() -> &'static [Layout] {
    static VALUE: OnceLock<Vec<Layout>> = OnceLock::new();
    VALUE.get_or_init(|| {
        serde_json::from_str(include_str!("../../../vendor/cpu-layouts/amd-smu.json"))
            .expect("embedded SMU layouts")
    })
}

/// Tables of a known size whose offsets nobody has confirmed. They bound a
/// sample for a support report; no reading comes from them.
fn candidates() -> &'static [Layout] {
    static VALUE: OnceLock<Vec<Layout>> = OnceLock::new();
    VALUE.get_or_init(|| {
        serde_json::from_str(include_str!(
            "../../../vendor/cpu-layouts/amd-smu-candidates.json"
        ))
        .expect("embedded SMU candidate layouts")
    })
}

/// The confirmed layout of a table on this processor, or why there is none.
pub(super) fn layout_for(
    version: u32,
    id: Identity,
) -> Result<&'static Layout, UnsupportedSmuTable> {
    let layout = layouts()
        .iter()
        .find(|l| l.version == version)
        .ok_or(UnsupportedSmuTable::Version)?;
    if layout.processor.as_ref().is_none_or(|p| {
        !id.intel && id.family == p.family && (p.first..=p.last).contains(&id.model)
    }) {
        Ok(layout)
    } else {
        Err(UnsupportedSmuTable::Processor)
    }
}

/// The size of a table, confirmed layout or not.
pub(super) fn table_bytes(version: u32) -> Option<usize> {
    layouts()
        .iter()
        .chain(candidates())
        .find(|l| l.version == version)
        .map(|l| l.bytes)
}

/// What the unconfirmed offsets of a table give, for a support report only.
pub(super) fn candidate_metrics(version: u32, words: &[u32]) -> Vec<CpuMetric> {
    let Some(layout) = candidates().iter().find(|l| l.version == version) else {
        return Vec::new();
    };
    let table: Vec<f32> = words.iter().map(|word| f32::from_bits(*word)).collect();
    let mut frame = CpuSensors::default();
    decode(layout, &table, &mut frame, &[]);
    frame.metrics
}

#[derive(Default)]
pub(super) struct Smu {
    module: Option<Module>,
    version: Option<u32>,
    attempt: Option<Instant>,
    resolved: Option<Instant>,
    cached: Option<CachedTable>,
}

struct CachedTable {
    at: Instant,
    layout: &'static Layout,
    values: Vec<f32>,
}

impl Smu {
    pub fn sample(&mut self, frame: &mut CpuSensors, cores: &[CoreSampler], id: Identity) {
        frame.smu_table_version = self.version;
        frame.smu_state = Some(SmuState::Pending);
        let Some(_pci) = PciGuard::acquire() else {
            self.apply_cached(frame, cores);
            return;
        };
        if self.module.is_none() {
            if self
                .attempt
                .is_some_and(|at| at.elapsed() < Duration::from_secs(30))
            {
                frame.smu_state = Some(SmuState::Unavailable);
                return;
            }
            self.attempt = Some(Instant::now());
            self.module = Module::open(BLOB).ok();
        }
        let Some(module) = &self.module else {
            frame.smu_state = Some(SmuState::Unavailable);
            return;
        };
        if self
            .resolved
            .is_none_or(|at| at.elapsed() >= Duration::from_secs(30))
        {
            let mut info = [0u64; 2];
            if !module.call(b"ioctl_resolve_pm_table", &[], &mut info) || info[0] > u32::MAX as u64
            {
                self.module = None;
                self.resolved = None;
                self.version = None;
                self.cached = None;
                frame.smu_state = Some(SmuState::Unavailable);
                frame.smu_table_version = None;
                return;
            }
            self.version = Some(info[0] as u32);
            self.resolved = Some(Instant::now());
        }
        frame.smu_table_version = self.version;
        let layout = match layout_for(self.version.unwrap_or_default(), id) {
            Ok(layout) => layout,
            Err(reason) => {
                self.cached = None;
                frame.smu_state = Some(SmuState::UnsupportedTable);
                frame.unsupported_smu_table = Some(reason);
                return;
            }
        };
        // The signed module maps at most one page. Large Threadripper tables
        // still have their scalar rail/clock fields within this first page.
        let cells = layout.sample_cells();
        let mut raw = [0u64; 512];
        if !module.call_retry_prereq(b"ioctl_update_pm_table", &[], &mut [])
            || !module.call(b"ioctl_read_pm_table", &[], &mut raw[..cells])
        {
            frame.smu_state = Some(SmuState::Unavailable);
            self.apply_cached(frame, cores);
            return;
        }
        let at = Instant::now();
        let values: Vec<f32> = raw[..cells]
            .iter()
            .flat_map(|v| [f32::from_bits(*v as u32), f32::from_bits((v >> 32) as u32)])
            .collect();
        if !values.iter().any(|v| v.is_finite() && *v != 0.0)
            || dragon_range::incomplete_sample(layout.version, &values)
            || layout
                .power_header
                .as_ref()
                .is_some_and(|h| !h.valid(&values))
        {
            frame.smu_state = Some(SmuState::Unavailable);
            self.apply_cached(frame, cores);
            return;
        }
        decode(layout, &values, frame, cores);
        frame.smu_state = Some(SmuState::Ready);
        self.cached = Some(CachedTable { at, layout, values });
    }

    /// The package energy delta is collected after SMU. Never compare a
    /// value retained across bus contention with a fresh package sample.
    pub(super) fn confirm_ppt(&self, frame: &mut CpuSensors, started: Instant) {
        if let Some(sample) = &self.cached
            && let Some(header) = &sample.layout.power_header
            && frame.smu_table_version == Some(sample.layout.version)
            && sample.at >= started
            && sample.at.elapsed() <= Duration::from_millis(250)
        {
            header.confirm_ppt(&sample.values, frame);
        }
    }

    fn apply_cached(&self, frame: &mut CpuSensors, cores: &[CoreSampler]) -> bool {
        let Some(cached) = &self.cached else {
            return false;
        };
        if cached.at.elapsed() >= AMD_READING_MAX_AGE {
            return false;
        }
        if self.version != Some(cached.layout.version) {
            return false;
        }
        decode(cached.layout, &cached.values, frame, cores);
        frame.smu_table_version = self.version;
        frame.smu_state = Some(SmuState::Ready);
        true
    }
}

fn at(table: &[f32], offset: i32, low: f64, high: f64) -> Option<f32> {
    if offset < 0 || offset % 4 != 0 {
        return None;
    }
    table
        .get(offset as usize / 4)
        .and_then(|v| valid(*v as f64, low, high))
}

fn decode(layout: &Layout, table: &[f32], frame: &mut CpuSensors, cores: &[CoreSampler]) {
    if let Some(header) = &layout.power_header {
        header.decode(table, frame);
        return;
    }
    for (kind, offset, low, high) in [
        (Kind::FabricMhz, layout.fclk, 50.0, 10000.0),
        (Kind::UncoreMhz, layout.uclk, 50.0, 10000.0),
        (Kind::MemoryMhz, layout.mclk, 50.0, 10000.0),
        (Kind::SocVoltage, layout.soc_voltage, 0.1, 2.5),
        (Kind::MiscVoltage, layout.misc_voltage, 0.1, 2.5),
        (Kind::VddpVolts, layout.vddp, 0.1, 2.0),
        (Kind::VddgIodVolts, layout.vddg_iod, 0.1, 2.0),
        (Kind::VddgCcdVolts, layout.vddg_ccd, 0.1, 2.0),
    ] {
        frame.metric(kind, at(table, offset, low, high), Source::Smu);
    }
    if layout.svi3 >= 0 {
        let rails = [
            [
                Kind::CoreRailVid,
                Kind::CoreVoltage,
                Kind::CoreCurrent,
                Kind::CoreVrmCelsius,
                Kind::CoreRailWatts,
            ],
            [
                Kind::SecondCoreRailVid,
                Kind::SecondCoreVoltage,
                Kind::SecondCoreCurrent,
                Kind::SecondCoreVrmCelsius,
                Kind::SecondCoreRailWatts,
            ],
            [
                Kind::SocVid,
                Kind::SocVoltage,
                Kind::SocCurrent,
                Kind::SocVrmCelsius,
                Kind::SocRailWatts,
            ],
            [
                Kind::MiscVid,
                Kind::MiscVoltage,
                Kind::MiscCurrent,
                Kind::MiscVrmCelsius,
                Kind::MiscRailWatts,
            ],
        ];
        let order: &[usize] = match layout.rails {
            2 => &[0, 2],
            3 => &[0, 2, 3],
            4 => &[0, 1, 2, 3],
            _ => &[],
        };
        for (index, rail) in order.iter().enumerate() {
            let offset = layout.svi3 + index as i32 * layout.stride;
            let kinds = rails[*rail];
            let volts = at(table, offset + 4, 0.1, 2.5);
            let amps = at(table, offset + 8, 0.0, 2000.0);
            frame.metric(kinds[0], at(table, offset, 0.1, 2.5), Source::Svi3);
            frame.metric(kinds[1], volts, Source::Svi3);
            frame.metric(kinds[2], amps, Source::Svi3);
            if layout.stride == 20 {
                frame.metric(kinds[3], at(table, offset + 16, 1.0, 150.0), Source::Svi3);
            }
            frame.metric(
                kinds[4],
                volts
                    .zip(amps)
                    .and_then(|(v, a)| valid((v * a) as f64, 0.0, 2000.0)),
                Source::Svi3,
            );
        }
    }
    // Named fields corroborated by the pinned LibreHardwareMonitor and RyzenAdj decoders.
    let fields: &[(Kind, usize, f64, f64)] = match layout.version {
        0x540108 | 0x540208 => dragon_range::FIELDS,
        0x650005 => krackan_point::FIELDS,
        0x621202 => &[
            (Kind::PptLimitWatts, 0, 1.0, 2000.0),
            (Kind::PptWatts, 1, 0.0, 2000.0),
            (Kind::PptFastLimitWatts, 2, 1.0, 2000.0),
            (Kind::PptSlowWatts, 3, 0.0, 2000.0),
            (Kind::PptFastWatts, 26, 0.0, 2000.0),
            (Kind::TdcLimitAmps, 8, 1.0, 2000.0),
            (Kind::TdcAmps, 9, 0.0, 2000.0),
            (Kind::EdcLimitAmps, 63, 1.0, 2000.0),
            (Kind::EdcAmps, 51, 0.0, 2000.0),
            (Kind::ThermalLimitCelsius, 10, 40.0, 125.0),
            (Kind::SocWatts, 21, 0.0, 500.0),
            (Kind::L3Ccd1Celsius, 595, 1.0, 125.0),
            (Kind::L3Ccd2Celsius, 596, 1.0, 125.0),
        ],
        0x540004 => &[
            (Kind::PptLimitWatts, 2, 1.0, 2000.0),
            (Kind::PptWatts, 3, 0.0, 2000.0),
            (Kind::TdcLimitAmps, 8, 1.0, 2000.0),
            (Kind::ThermalLimitCelsius, 10, 40.0, 125.0),
            (Kind::CoresWatts, 20, 0.0, 2000.0),
            (Kind::SocWatts, 21, 0.0, 500.0),
            (Kind::MiscWatts, 22, 0.0, 500.0),
            (Kind::TdcAmps, 48, 0.0, 2000.0),
            (Kind::EdcAmps, 49, 0.0, 2000.0),
            (Kind::EdcLimitAmps, 61, 1.0, 2000.0),
            (Kind::IoDieCelsius, 211, 1.0, 125.0),
            (Kind::L3Ccd1Celsius, 539, 1.0, 125.0),
            (Kind::L3Ccd2Celsius, 540, 1.0, 125.0),
        ],
        0x540104 => &[
            (Kind::PptLimitWatts, 2, 1.0, 2000.0),
            (Kind::PptWatts, 3, 0.0, 2000.0),
            (Kind::TdcLimitAmps, 8, 1.0, 2000.0),
            (Kind::TdcAmps, 9, 0.0, 2000.0),
            (Kind::ThermalLimitCelsius, 10, 40.0, 125.0),
            (Kind::CoresWatts, 20, 0.0, 2000.0),
            (Kind::SocWatts, 21, 0.0, 500.0),
            (Kind::MiscWatts, 22, 0.0, 500.0),
            (Kind::EdcLimitAmps, 61, 1.0, 2000.0),
            (Kind::IoDieCelsius, 211, 1.0, 125.0),
        ],
        0x370000..=0x370005 | 0x400001..=0x400005 | 0x450004 | 0x450005 | 0x4c0008 | 0x4c0009 => {
            &[(Kind::ThermalLimitCelsius, 16, 40.0, 125.0)]
        }
        0x380805 => &[
            (Kind::TdcAmps, 3, 0.0, 1000.0),
            (Kind::SocCelsius, 127, 1.0, 125.0),
        ],
        0x240903 => &[
            (Kind::TdcAmps, 15, 0.0, 1000.0),
            (Kind::EdcAmps, 21, 0.0, 1000.0),
            (Kind::SocCelsius, 115, 1.0, 125.0),
        ],
        0x1e0004 => &[
            (Kind::TdcAmps, 7, 0.0, 1000.0),
            (Kind::EdcAmps, 11, 0.0, 1000.0),
            (Kind::ThermalLimitCelsius, 22, 40.0, 125.0),
            (Kind::SocCurrent, 66, 0.0, 1000.0),
            (Kind::SocWatts, 67, 0.0, 500.0),
        ],
        0x1e0001..=0x1e0003 | 0x1e0005 | 0x1e000a | 0x1e0101 => {
            &[(Kind::ThermalLimitCelsius, 22, 40.0, 125.0)]
        }
        _ => &[],
    };
    for &(kind, index, low, high) in fields {
        if kind == Kind::CoresWatts && frame.value(kind).is_some() {
            continue;
        }
        frame.metric(kind, at(table, index as i32 * 4, low, high), Source::Smu);
    }
    known_smu::decode(layout.version, table, frame, cores);
    known_smu::percentages(frame);
    let dragon = dragon_range::CoreBlock::new(layout.version, table, cores);
    let krackan = krackan_point::CoreBlock::new(layout.version, table, cores);
    for reading in &mut frame.cores {
        let Some(core) = cores.iter().find(|c| c.core == reading.core) else {
            continue;
        };
        let Some(slot) = core.smu_slot else { continue };
        if let Some(block) = &dragon {
            block.apply(slot, reading);
        } else if let Some(block) = &krackan {
            block.apply(slot, reading);
        } else if layout.version == 0x621202 && slot < 16 {
            reading.celsius = at(table, (333 + slot) as i32 * 4, 1.0, 125.0);
            reading.vid = at(table, (317 + slot) as i32 * 4, 0.1, 2.0);
            reading.watts = reading
                .watts
                .or_else(|| at(table, (301 + slot) as i32 * 4, 0.0, 300.0));
            reading.clock_mhz = reading
                .clock_mhz
                .or_else(|| at(table, (349 + slot) as i32 * 4, 0.1, 12.0).map(|v| v * 1000.0));
        } else if layout.version == 0x1e0004 && slot < 4 {
            reading.celsius = at(table, (108 + slot) as i32 * 4, 1.0, 125.0);
        }
        if let Some(celsius) = reading.celsius {
            for (group, processor) in core.processors() {
                frame.core_temperatures.push(CoreTemperature {
                    group,
                    processor,
                    celsius,
                });
            }
        }
    }
    frame.core_voltage = frame.value(Kind::CoreVoltage).or(frame.core_voltage);
    frame.core_vid = frame
        .cores
        .iter()
        .filter_map(|c| c.vid)
        .reduce(f32::max)
        .or(frame.core_vid);
}

/// Every table layout, on a table of any length.
#[cfg(test)]
pub(super) fn fuzz(table: &[f32], cores: &[CoreSampler]) -> CpuSensors {
    let mut frame = CpuSensors::default();
    for layout in layouts().iter().chain(candidates()) {
        decode(layout, table, &mut frame, cores);
    }
    frame
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn brief_bus_contention_keeps_readings_but_expired_cache_is_not_reused() {
        let mut values = vec![f32::NAN; 613];
        values[49] = 1.21;
        let mut smu = Smu {
            version: Some(0x621202),
            cached: Some(CachedTable {
                at: Instant::now(),
                layout: layouts().iter().find(|l| l.version == 0x621202).unwrap(),
                values,
            }),
            ..Default::default()
        };
        let mut frame = CpuSensors::default();
        assert!(smu.apply_cached(&mut frame, &[]));
        assert_eq!(frame.core_voltage, Some(1.21));
        smu.cached.as_mut().unwrap().at = Instant::now() - Duration::from_secs(4);
        let mut frame = CpuSensors::default();
        assert!(!smu.apply_cached(&mut frame, &[]));
        assert!(frame.core_voltage.is_none());
    }

    #[test]
    fn disabled_core_gaps_do_not_shift_smu_temperature_or_vid_to_another_core() {
        use argus_core::hardware::CpuCoreSensors;
        let layout = layouts().iter().find(|l| l.version == 0x621202).unwrap();
        let mut table = vec![f32::NAN; layout.bytes.div_ceil(4)];
        table[333] = 54.0;
        table[341] = 47.0;
        table[317] = 1.20;
        table[325] = 1.10;
        let cores = [CoreSampler::fixture(0, 0, 0), CoreSampler::fixture(1, 8, 2)];
        let mut frame = CpuSensors {
            cores: vec![
                CpuCoreSensors::default(),
                CpuCoreSensors {
                    core: 1,
                    processor: 2,
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        decode(layout, &table, &mut frame, &cores);
        assert_eq!(frame.cores[0].celsius, Some(54.0));
        assert_eq!(frame.cores[1].celsius, Some(47.0));
        assert_eq!(frame.cores[1].vid, Some(1.10));
        assert_eq!(frame.core_temperatures[1].processor, 2);
        assert_eq!(frame.core_temperatures[1].celsius, 47.0);
    }

    #[test]
    fn table_layouts_are_bounded_unique_and_never_fall_back_to_candidates() {
        let mut versions = std::collections::HashSet::new();
        // A version is either confirmed or a candidate, never both.
        for layout in layouts().iter().chain(candidates()) {
            assert_eq!(layout.bytes % 4, 0);
            assert!(versions.insert(layout.version));
            assert!((64..=64 * 1024).contains(&layout.bytes));
            for offset in [
                layout.fclk,
                layout.uclk,
                layout.mclk,
                layout.soc_voltage,
                layout.vddp,
                layout.vddg_iod,
                layout.vddg_ccd,
                layout.misc_voltage,
            ] {
                assert!(
                    offset == -1
                        || (offset >= 0
                            && offset % 4 == 0
                            && (offset as usize + 4) <= layout.bytes.min(4096))
                );
            }
            assert!(matches!(layout.stride, 0 | 16 | 20));
        }
        assert!(
            !layouts()
                .iter()
                .any(|l| matches!(l.version, 0x620 | 0x650006 | 0x621201))
        );
    }

    #[test]
    fn zen5_svi3_separates_measured_voltage_vid_current_and_temperature() {
        let layout = layouts().iter().find(|l| l.version == 0x621202).unwrap();
        let mut table = vec![f32::NAN; layout.bytes.div_ceil(4)];
        table[0] = 230.0;
        table[1] = 101.0;
        table[8] = 160.0;
        table[9] = 81.0;
        table[63] = 225.0;
        table[10] = 95.0;
        table[48] = 1.25;
        table[49] = 1.21;
        table[50] = 82.0;
        table[51] = 110.0;
        table[52] = 45.0;
        table[53] = 1.20;
        table[54] = 1.18;
        table[55] = 12.0;
        table[57] = 42.0;
        table[58] = 1.10;
        table[59] = 1.08;
        table[60] = 2.0;
        table[62] = 39.0;
        let mut frame = CpuSensors::default();
        decode(layout, &table, &mut frame, &[]);
        assert_eq!(frame.core_voltage, Some(1.21));
        assert_eq!(frame.value(Kind::CoreRailVid), Some(1.25));
        assert_eq!(frame.value(Kind::CoreVrmCelsius), Some(45.0));
        assert_eq!(frame.value(Kind::SocVoltage), Some(1.18));
        assert_eq!(frame.value(Kind::MiscVoltage), Some(1.08));
        assert_eq!(frame.value(Kind::PptLimitWatts), Some(230.0));
        assert_eq!(frame.value(Kind::EdcAmps), Some(110.0));
        assert_eq!(frame.value(Kind::MemoryMhz), None);
        assert!(frame.metrics.iter().all(|m| m.value.is_finite()));
    }

    #[test]
    fn a_table_is_long_enough_for_the_last_field_decoded_from_it() {
        for (version, index, kind) in [
            (0x540004, 540, Kind::L3Ccd2Celsius),
            (0x1e0004, 178, Kind::MemoryMhz),
            (0x370000, 0x72c / 4, Kind::VddpVolts),
            (0x621202, 596, Kind::L3Ccd2Celsius),
        ] {
            let layout = layouts().iter().find(|l| l.version == version).unwrap();
            let mut table = vec![f32::NAN; layout.bytes.div_ceil(4)];
            let value = match kind {
                Kind::VddpVolts => 0.9,
                Kind::MemoryMhz => 1600.0,
                _ => 50.0,
            };
            *table.get_mut(index).unwrap() = value;
            let mut frame = CpuSensors::default();
            decode(layout, &table, &mut frame, &[]);
            assert_eq!(frame.value(kind), Some(value), "{version:x}");
        }
    }

    #[test]
    fn apu_and_raphael_tables_decode_corroborated_thermal_limits() {
        for (version, index, expected) in [
            (0x400005, 16, 105.0),
            (0x370005, 16, 105.0),
            (0x540004, 10, 95.0),
            (0x540104, 10, 95.0),
            (0x1e0004, 22, 95.0),
        ] {
            let layout = layouts().iter().find(|l| l.version == version).unwrap();
            let mut table = vec![f32::NAN; layout.bytes.div_ceil(4)];
            table[index] = expected;
            let mut frame = CpuSensors::default();
            decode(layout, &table, &mut frame, &[]);
            assert_eq!(frame.value(Kind::ThermalLimitCelsius), Some(expected));

            table[index] = 10.0;
            let mut out_of_range = CpuSensors::default();
            decode(layout, &table, &mut out_of_range, &[]);
            assert_eq!(out_of_range.value(Kind::ThermalLimitCelsius), None);
        }
    }

    #[test]
    fn raphael_single_ccd_540104_decodes_svi3_limits_clocks_and_mapped_cores() {
        use argus_core::hardware::CpuCoreSensors;
        let layout = layouts().iter().find(|l| l.version == 0x540104).unwrap();
        assert_eq!(layout.bytes, 1704);
        let mut table = vec![f32::NAN; layout.bytes.div_ceil(4)];
        table[2] = 142.0;
        table[3] = 71.0;
        table[8] = 110.0;
        table[9] = 22.0;
        table[10] = 95.0;
        table[20] = 30.0;
        table[21] = 15.0;
        table[22] = 5.0;
        // SVI3 block at byte 184 (d[46]), stride 20 (5 floats), 3 rails.
        table[46] = 1.38;
        table[47] = 1.37;
        table[48] = 22.0;
        table[49] = 30.0;
        table[50] = 54.0;
        table[51] = 1.25;
        table[52] = 1.24;
        table[53] = 12.0;
        table[55] = 52.0;
        table[56] = 1.11;
        table[57] = 1.08;
        table[58] = 4.9;
        table[60] = 48.0;
        table[61] = 170.0;
        table[62] = 78.0;
        table[70] = 2000.0;
        table[74] = 3000.0;
        table[78] = 3000.0;
        table[211] = 75.0;
        table[268] = 0.97;
        // 6-core Ryzen 5 7500F-like CCD0 with lanes 2 and 3 fused off.
        let lanes = super::super::telemetry::core_slots(&[0, 1, 2, 3, 4, 5], &[0x0c]).unwrap();
        for lane in 0..8 {
            table[301 + lane] = 0.0;
            table[309 + lane] = 40.0;
            table[317 + lane] = 0.0;
            table[333 + lane] = 0.0;
            table[341 + lane] = 0.0;
            table[349 + lane] = 100.0;
        }
        for &lane in &lanes {
            table[301 + lane] = 1.10 + lane as f32 * 0.01;
            table[309 + lane] = 60.0 + lane as f32;
            table[317 + lane] = 4.7;
            table[333 + lane] = 10.0;
            table[341 + lane] = 40.0;
            table[349 + lane] = 50.0;
        }
        let mut cores: Vec<_> = lanes
            .iter()
            .enumerate()
            .map(|(core, &lane)| CoreSampler::fixture(core as u32, lane, core as u8 * 2))
            .collect();
        let mut frame = CpuSensors {
            cores: (0..6)
                .map(|core| CpuCoreSensors {
                    core,
                    processor: core as u8 * 2,
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        };
        decode(layout, &table, &mut frame, &cores);
        assert_eq!(frame.value(Kind::PptLimitWatts), Some(142.0));
        assert_eq!(frame.value(Kind::PptWatts), Some(71.0));
        assert_eq!(frame.value(Kind::PptPercent), Some(50.0));
        assert_eq!(frame.value(Kind::TdcLimitAmps), Some(110.0));
        assert_eq!(frame.value(Kind::TdcAmps), Some(22.0));
        assert_eq!(frame.value(Kind::TdcPercent), Some(20.0));
        assert_eq!(frame.value(Kind::EdcLimitAmps), Some(170.0));
        assert_eq!(frame.value(Kind::EdcAmps), None);
        assert_eq!(frame.value(Kind::ThermalLimitCelsius), Some(95.0));
        assert_eq!(frame.value(Kind::IoDieCelsius), Some(75.0));
        assert_eq!(frame.value(Kind::L3Ccd1Celsius), None);
        assert_eq!(frame.value(Kind::FabricMhz), Some(2000.0));
        assert_eq!(frame.value(Kind::UncoreMhz), Some(3000.0));
        assert_eq!(frame.value(Kind::MemoryMhz), Some(3000.0));
        assert_eq!(frame.value(Kind::VddpVolts), Some(0.97));
        assert_eq!(frame.core_voltage, Some(1.37));
        assert_eq!(frame.value(Kind::CoreRailVid), Some(1.38));
        assert_eq!(frame.value(Kind::SocVoltage), Some(1.24));
        assert_eq!(frame.value(Kind::MiscVoltage), Some(1.08));
        assert_eq!(frame.cores[2].celsius, Some(64.0));
        assert_eq!(frame.cores[5].celsius, Some(67.0));
        assert_eq!(frame.cores[2].c6_percent, Some(50.0));
        assert_eq!(frame.core_temperatures.len(), 6);
        assert!(frame.value(Kind::CoreSmuVoltage).is_some());

        // Unverified fuse map withholds per-core SMU fields while preserving package telemetry.
        cores[0].smu_slot = None;
        let mut pending = CpuSensors {
            cores: (0..6)
                .map(|core| CpuCoreSensors {
                    core,
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        };
        decode(layout, &table, &mut pending, &cores);
        assert_eq!(pending.value(Kind::PptWatts), Some(71.0));
        assert_eq!(pending.value(Kind::FabricMhz), Some(2000.0));
        assert!(pending.core_temperatures.is_empty());
        assert_eq!(pending.value(Kind::CoreSmuVoltage), None);
    }
}
