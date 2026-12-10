//! Exact-version fields with published hardware measurements. The pinned
//! provenance and license live in vendor/cpu-layouts/manifest.json.
use super::{Identity, telemetry::CoreSampler, valid};
use argus_core::hardware::{CpuMetricKind as Kind, CpuSensorSource as Source, CpuSensors};

/// The table's package-wide fields hold on every core count of the family
/// and model the layout was measured on.
pub(super) fn eligible(version: u32, id: Identity) -> bool {
    let profile = match version {
        0x620205 | 0x620105 => Some((0x1a, 0x40..=0x4f)),
        0x540104 => Some((0x19, 0x60..=0x6f)),
        _ => None,
    };
    profile.is_none_or(|(family, models)| {
        !id.intel && id.family == family && models.contains(&id.model)
    })
}

/// Per-core blocks need a verified lane for every core: CoreIds of full
/// CCDs, or the fuse map of partial ones (see `telemetry::core_slots`).
fn lanes_mapped(version: u32, cores: &[CoreSampler]) -> bool {
    let lanes = match version {
        0x620205 => 16,
        0x620105 | 0x540104 => 8,
        _ => return true,
    };
    !cores.is_empty() && cores.iter().all(|c| c.smu_slot.is_some_and(|s| s < lanes))
}

pub(super) fn decode(version: u32, data: &[f32], frame: &mut CpuSensors, cores: &[CoreSampler]) {
    if version == 0x380905
        && (cores.len() != 6 || cores.iter().any(|c| c.smu_slot.is_none_or(|s| s >= 8)))
    {
        return;
    }
    let field = |index: usize, low, high| data.get(index).and_then(|v| valid(*v as f64, low, high));
    let globals: &[(Kind, usize, f64, f64)] = match version {
        0x620205 => &[
            (Kind::PptLimitWatts, 2, 1., 2000.),
            (Kind::PptWatts, 3, 0., 2000.),
            (Kind::TdcLimitAmps, 8, 1., 2000.),
            (Kind::TdcAmps, 9, 0., 2000.),
            (Kind::ThermalLimitCelsius, 10, 40., 125.),
            (Kind::EdcLimitAmps, 63, 1., 2000.),
            (Kind::FabricMhz, 71, 50., 10000.),
            (Kind::UncoreMhz, 75, 50., 10000.),
            (Kind::MemoryMhz, 79, 50., 10000.),
            (Kind::SocVoltageSetpoint, 83, 0.1, 2.5),
            (Kind::MiscVoltage, 58, 0.1, 2.5),
            (Kind::VddgIodVolts, 259, 0.1, 2.),
            (Kind::VddgCcdVolts, 261, 0.1, 2.),
            (Kind::VddpVolts, 269, 0.1, 2.),
            (Kind::SocWatts, 21, 0., 500.),
            (Kind::VddioWatts, 22, 0., 500.),
            (Kind::Vdd18Watts, 23, 0., 500.),
        ],
        0x620105 => &[
            (Kind::PptLimitWatts, 2, 1., 2000.),
            (Kind::PptWatts, 3, 0., 2000.),
            (Kind::TdcLimitAmps, 8, 1., 2000.),
            (Kind::TdcAmps, 9, 0., 2000.),
            (Kind::ThermalLimitCelsius, 10, 40., 125.),
            (Kind::EdcLimitAmps, 63, 1., 2000.),
            (Kind::FabricMhz, 71, 50., 10000.),
            (Kind::UncoreMhz, 75, 50., 10000.),
            (Kind::MemoryMhz, 79, 50., 10000.),
            (Kind::SocVoltageSetpoint, 83, 0.1, 2.5),
            (Kind::MemoryIoVolts, 58, 0.1, 2.5),
            (Kind::SocWatts, 21, 0., 500.),
            (Kind::GraphicsWatts, 107, 0., 500.),
            (Kind::GraphicsMhz, 108, 1., 5000.),
        ],
        _ => &[],
    };
    for &(kind, index, low, high) in globals {
        frame.metric(kind, field(index, low, high), Source::Smu);
    }
    // These two tables share a header, but not every rail identity. In
    // particular d[64] (EDC), the SVI3/VRM block and L3 candidates are not
    // promoted to established telemetry from plausible values alone. d[18]
    // is also omitted: it has not been established as a hard VID ceiling.
    let profile = match version {
        0x620205 => (333, 317, 381, 397, 413, None),
        0x620105 => (317, 309, 341, 349, 357, Some(325)),
        0x540104 => (309, 301, 333, 341, 349, Some(317)),
        0x380905 => (188, 180, 228, 236, 244, Some(212)),
        _ => return,
    };
    if version == 0x620205 {
        frame.core_vid = field(19, 0.1, 2.);
    } else if version == 0x620105 {
        frame.core_vid = field(269, 0.1, 2.);
    }
    if !lanes_mapped(version, cores) {
        return;
    }
    for reading in &mut frame.cores {
        let Some(slot) = cores
            .iter()
            .find(|c| c.core == reading.core)
            .and_then(|c| c.smu_slot)
        else {
            continue;
        };
        reading.celsius = field(profile.0 + slot, 1., 125.);
        reading.voltage = field(profile.1 + slot, 0.1, 2.);
        let c0 = field(profile.2 + slot, 0., 100.);
        let c1 = field(profile.3 + slot, 0., 100.);
        let c6 = field(profile.4 + slot, 0., 100.);
        // An intact residency triplet sums to approximately 100%. Reject
        // partial/zero tables instead of displaying convincing false idle data.
        if let (Some(c0), Some(c1), Some(c6)) = (c0, c1, c6)
            && (98.0..=102.0).contains(&(c0 + c1 + c6))
        {
            reading.smu_c0_percent = Some(c0);
            reading.c1_percent = Some(c1);
            reading.c6_percent = Some(c6);
        }
        if let Some(base) = profile.5 {
            reading.clock_mhz = reading
                .clock_mhz
                .or_else(|| field(base + slot, 0.1, 12.).map(|v| v * 1000.));
        }
        // 0x620205 d[349..364] is FIT-related, not live frequency. Keep the
        // independent MSR/Windows clocks and energy counters on this profile.
    }
    let volts: Option<Vec<_>> = frame.cores.iter().map(|c| c.voltage).collect();
    frame.metric(
        Kind::CoreSmuVoltage,
        volts
            .filter(|v| !v.is_empty() && v.len() == cores.len())
            .map(|v| v.iter().sum::<f32>() / v.len() as f32),
        Source::Smu,
    );
}

pub(super) fn percentages(frame: &mut CpuSensors) {
    for (value, limit, kind) in [
        (Kind::PptWatts, Kind::PptLimitWatts, Kind::PptPercent),
        (Kind::TdcAmps, Kind::TdcLimitAmps, Kind::TdcPercent),
        (Kind::EdcAmps, Kind::EdcLimitAmps, Kind::EdcPercent),
    ] {
        let percent = frame
            .value(value)
            .zip(frame.value(limit))
            .filter(|(_, limit)| *limit > 0.)
            .and_then(|(v, l)| valid(f64::from(v / l * 100.), 0., 1000.));
        frame.metric(kind, percent, Source::Smu);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use argus_core::hardware::CpuCoreSensors;
    #[test]
    fn fused_middle_lanes_do_not_become_missing_voltage_or_false_full_cc6() {
        let slots = super::super::telemetry::core_slots(&[0, 1, 2, 3, 4, 5], &[0x330]).unwrap();
        let cores: Vec<_> = slots
            .iter()
            .enumerate()
            .map(|(core, slot)| CoreSampler::fixture(core as u32, *slot, core as u8 * 2))
            .collect();
        let mut data = vec![0.; 372];
        for slot in 0..8 {
            data[244 + slot] = 100.;
        }
        for slot in slots {
            data[180 + slot] = 1.0 + slot as f32 / 100.;
            data[188 + slot] = 40. + slot as f32;
            data[228 + slot] = 25.;
            data[236 + slot] = 50.;
            data[244 + slot] = 25.;
        }
        let mut frame = CpuSensors {
            cores: (0..6)
                .map(|core| CpuCoreSensors {
                    core,
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        };
        decode(0x380905, &data, &mut frame, &cores);
        for core in &frame.cores {
            assert!(core.voltage.is_some());
            assert_eq!(core.c6_percent, Some(25.));
        }
        assert_eq!(frame.cores[4].voltage, Some(1.06));
        assert_eq!(frame.cores[5].voltage, Some(1.07));
    }
    #[test]
    fn measured_vermeer_fixtures_preserve_disabled_core_slots_and_load_response() {
        let cores: Vec<_> = [0, 1, 4, 5, 6, 7]
            .into_iter()
            .enumerate()
            .map(|(core, slot)| CoreSampler::fixture(core as u32, slot, core as u8 * 2))
            .collect();
        let read = |bytes: &[u8]| {
            let data: Vec<_> = bytes
                .as_chunks::<4>()
                .0
                .iter()
                .map(|v| f32::from_le_bytes(*v))
                .collect();
            let mut frame = CpuSensors {
                cores: (0..6)
                    .map(|core| CpuCoreSensors {
                        core,
                        ..Default::default()
                    })
                    .collect(),
                ..Default::default()
            };
            decode(0x380905, &data, &mut frame, &cores);
            frame
        };
        let idle = read(include_bytes!(
            "../../../vendor/cpu-layouts/fixtures/vermeer-idle_01.bin"
        ));
        let busy = read(include_bytes!(
            "../../../vendor/cpu-layouts/fixtures/vermeer-core0_load.bin"
        ));
        assert!(
            idle.cores
                .iter()
                .all(|c| c.celsius.is_some() && c.c6_percent.is_some())
        );
        assert!((idle.cores[2].celsius.unwrap() - 38.18113).abs() < 0.001);
        assert!(busy.cores[0].celsius.unwrap() - idle.cores[0].celsius.unwrap() > 20.);
        assert!(busy.cores[0].smu_c0_percent.unwrap() > 80.);
        assert!(busy.cores[0].c6_percent.unwrap() < 15.);
        assert!(idle.cores[0].c6_percent.unwrap() > 60.);
    }
    #[test]
    fn granite_620205_uses_its_own_header_and_never_treats_fit_as_a_clock() {
        let cores: Vec<_> = (0..16)
            .map(|i| CoreSampler::fixture(i, i as usize, i as u8 * 2))
            .collect();
        let mut frame = CpuSensors {
            cores: (0..16)
                .map(|core| CpuCoreSensors {
                    core,
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        };
        let mut raw = vec![f32::NAN; 613];
        raw[0] = 999.;
        raw[1] = 999.;
        raw[2] = 230.;
        raw[3] = 115.;
        raw[8] = 160.;
        raw[9] = 80.;
        raw[63] = 225.;
        raw[64] = 100.;
        raw[71] = 2000.;
        raw[75] = 3000.;
        raw[79] = 3000.;
        raw[83] = 1.2;
        for slot in 0..16 {
            raw[317 + slot] = 1.1;
            raw[333 + slot] = 50. + slot as f32;
            raw[349 + slot] = 5.;
            raw[381 + slot] = 20.;
            raw[397 + slot] = 10.;
            raw[413 + slot] = 70.;
        }
        decode(0x620205, &raw, &mut frame, &cores);
        percentages(&mut frame);
        assert_eq!(frame.value(Kind::PptWatts), Some(115.));
        assert_eq!(frame.value(Kind::PptPercent), Some(50.));
        assert_eq!(frame.value(Kind::EdcAmps), None);
        assert_eq!(frame.value(Kind::SocVoltageSetpoint), Some(1.2));
        assert_eq!(frame.value(Kind::SocVoltage), None);
        assert_eq!(frame.cores[8].celsius, Some(58.));
        assert_eq!(frame.cores[8].c6_percent, Some(70.));
        assert_eq!(frame.cores[8].clock_mhz, None);
        assert_eq!(frame.cores[8].vid, None);
        let id = Identity {
            intel: false,
            family: 0x1a,
            model: 0x44,
            thermal: 0,
        };
        assert!(eligible(0x620205, id));
        assert!(!eligible(0x620205, Identity { family: 0x19, ..id }));
        assert!(!eligible(0x620105, Identity { intel: true, ..id }));
        assert!(eligible(
            0x540104,
            Identity {
                family: 0x19,
                model: 0x61,
                ..id
            }
        ));
        assert!(!eligible(0x540104, id));
    }

    #[test]
    fn granite_620205_on_twelve_cores_reads_package_fields_and_mapped_lanes_only() {
        // 2 x 6 with CCD0 slots 2-3 and CCD1 slots 0 and 7 fused off.
        let lanes = super::super::telemetry::core_slots(
            &[0, 1, 2, 3, 4, 5, 8, 9, 10, 11, 12, 13],
            &[0x0c, 0x81],
        )
        .unwrap();
        let mut raw = vec![f32::NAN; 613];
        raw[2] = 162.;
        raw[3] = 81.;
        raw[8] = 120.;
        raw[9] = 30.;
        raw[71] = 2000.;
        for lane in 0..16 {
            // Fused lanes: zero voltage and residency, as on Vermeer.
            raw[317 + lane] = 0.;
            raw[333 + lane] = 40.;
            raw[381 + lane] = 0.;
            raw[397 + lane] = 0.;
            raw[413 + lane] = 100.;
        }
        for &lane in &lanes {
            raw[317 + lane] = 1. + lane as f32 / 100.;
            raw[333 + lane] = 50. + lane as f32;
            raw[381 + lane] = 20.;
            raw[397 + lane] = 10.;
            raw[413 + lane] = 70.;
        }
        let decode_with = |cores: &[CoreSampler]| {
            let mut frame = CpuSensors {
                cores: (0..12)
                    .map(|core| CpuCoreSensors {
                        core,
                        ..Default::default()
                    })
                    .collect(),
                ..Default::default()
            };
            decode(0x620205, &raw, &mut frame, cores);
            percentages(&mut frame);
            frame
        };
        let mut cores: Vec<_> = lanes
            .iter()
            .enumerate()
            .map(|(core, lane)| CoreSampler::fixture(core as u32, *lane, core as u8 * 2))
            .collect();
        let mapped = decode_with(&cores);
        assert_eq!(mapped.value(Kind::PptPercent), Some(50.));
        assert_eq!(mapped.cores[2].celsius, Some(54.));
        assert_eq!(mapped.cores[6].celsius, Some(59.));
        assert_eq!(mapped.cores[11].celsius, Some(64.));
        assert!(mapped.cores.iter().all(|c| c.c6_percent == Some(70.)));
        assert!(mapped.value(Kind::CoreSmuVoltage).is_some());
        // Unverified lanes withhold every per-core field, not the package.
        cores[5].smu_slot = None;
        let pending = decode_with(&cores);
        assert_eq!(pending.value(Kind::PptWatts), Some(81.));
        assert_eq!(pending.value(Kind::TdcPercent), Some(25.));
        assert_eq!(pending.value(Kind::FabricMhz), Some(2000.));
        assert!(
            pending
                .cores
                .iter()
                .all(|c| c.celsius.is_none() && c.voltage.is_none() && c.c6_percent.is_none())
        );
        assert_eq!(pending.value(Kind::CoreSmuVoltage), None);
    }
}
