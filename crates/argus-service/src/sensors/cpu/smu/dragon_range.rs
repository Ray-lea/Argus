//! Dragon Range package fields and per-core arrays (Argus #1023, #1033,
//! #1077, #1086, ZenTimings #57, zensmu #44).
use super::{CoreSampler, Kind, known_smu, valid};
use argus_core::hardware::CpuCoreSensors;

/// #1033: the first 8840HX sample repeats the exact Tctl word in every VRM
/// temperature, and repeats amps as watts on both auxiliary rails. Reject
/// this snapshot before caching it. Equal temperatures alone are valid.
pub(in crate::sensors::cpu) fn incomplete_sample(version: u32, words: &[f32]) -> bool {
    version == 0x540208
        && words.len() > 61
        && words[11] > 0.
        && [51, 56, 61].iter().all(|&i| words[i] == words[11])
        && words[53] == words[58]
        && words[54] == words[55]
        && words[59] == words[60]
}

// Word indices. The mobile header starts with STAPM, not PPT.
pub(super) const FIELDS: &[(Kind, usize, f64, f64)] = &[
    (Kind::PptLimitWatts, 2, 1., 2000.),
    (Kind::PptWatts, 3, 0., 2000.),
    (Kind::PptSlowWatts, 5, 0., 2000.),
    (Kind::TdcLimitAmps, 8, 1., 2000.),
    (Kind::TdcAmps, 9, 0., 2000.),
    (Kind::ThermalLimitCelsius, 10, 40., 125.),
    (Kind::CoresWatts, 20, 0., 2000.),
    (Kind::SocWatts, 21, 0., 500.),
    (Kind::MiscWatts, 22, 0., 500.),
    (Kind::EdcLimitAmps, 62, 1., 2000.),
    (Kind::EdcAmps, 63, 0., 2000.),
];

/// Float arrays starting at word 298. Each spans all physical slots,
/// including fused-off ones. Array 1 is used only to verify populated slots.
pub(super) struct CoreBlock<'a> {
    watts: &'a [f32],
    temperatures: &'a [f32],
    residency: [&'a [f32]; 3],
}

impl<'a> CoreBlock<'a> {
    pub(super) fn new(version: u32, table: &'a [f32], cores: &[CoreSampler]) -> Option<Self> {
        let lanes = match version {
            0x540108 => 8,
            0x540208 => 16,
            _ => return None,
        };
        let data = table.get(298..298 + 8 * lanes)?;
        let column = |n: usize| &data[n * lanes..(n + 1) * lanes];
        let watts = column(0);
        let volts = column(1);
        let temperatures = column(2);
        let residency = [5, 6, 7].map(column);
        if cores.is_empty() || cores.len() > lanes {
            return None;
        }
        let mut used = [false; 16];
        for core in cores {
            let slot = core.smu_slot?;
            if slot >= lanes || used[slot] {
                return None;
            }
            used[slot] = true;
        }
        for (slot, &active) in used[..lanes].iter().enumerate() {
            if active {
                if !(0.1..=2.).contains(&volts[slot]) {
                    return None;
                }
            } else if watts[slot] != 0.
                || volts[slot] != 0.
                || residency.map(|values| values[slot]) != [0., 0., 100.]
            {
                // #1033: disabled 8840HX lanes still have plausible temperatures.
                // A disagreement with the fuse map invalidates the whole mapping.
                return None;
            }
        }
        Some(Self {
            watts,
            temperatures,
            residency,
        })
    }

    pub(super) fn apply(&self, slot: usize, reading: &mut CpuCoreSensors) {
        reading.celsius = valid(self.temperatures[slot] as f64, 1., 125.);
        reading.watts = reading
            .watts
            .or_else(|| valid(self.watts[slot] as f64, 0., 300.));
        known_smu::residency(reading, self.residency.map(|values| Some(values[slot])));
    }
}

#[cfg(test)]
mod core_tests;

#[cfg(test)]
mod tests {
    use super::super::{CpuSensors, Identity, UnsupportedSmuTable, decode, layout_for};
    use super::{Kind, incomplete_sample};

    const DRAGON: Identity = Identity {
        intel: false,
        family: 0x19,
        model: 0x61,
        thermal: 0,
    };

    #[test]
    fn mobile_tables_require_the_reported_family_and_model() {
        for version in [0x540108, 0x540208] {
            for id in [
                Identity {
                    family: 0x1a,
                    ..DRAGON
                },
                Identity {
                    model: 0x60,
                    ..DRAGON
                },
                Identity {
                    model: 0x62,
                    ..DRAGON
                },
                Identity {
                    intel: true,
                    ..DRAGON
                },
            ] {
                assert_eq!(
                    layout_for(version, id).unwrap_err(),
                    UnsupportedSmuTable::Processor
                );
            }
        }
        assert_eq!(
            layout_for(0x540109, DRAGON).unwrap_err(),
            UnsupportedSmuTable::Version
        );
    }

    #[test]
    fn both_7745hx_samples_agree_with_independent_readings() {
        let layout = layout_for(0x540108, DRAGON).unwrap();
        for (raw, reference) in [
            (
                include_bytes!("../../../../vendor/cpu-layouts/fixtures/smu-540108-first.bin"),
                include_str!("../../../../vendor/cpu-layouts/fixtures/smu-540108-first.json"),
            ),
            (
                include_bytes!("../../../../vendor/cpu-layouts/fixtures/smu-540108-last.bin"),
                include_str!("../../../../vendor/cpu-layouts/fixtures/smu-540108-last.json"),
            ),
        ] {
            let reference: serde_json::Value = serde_json::from_str(reference).unwrap();
            assert_eq!(raw.len(), layout.bytes);
            let words: Vec<_> = raw
                .as_chunks::<4>()
                .0
                .iter()
                .map(|word| f32::from_le_bytes(*word))
                .collect();
            let mut frame = CpuSensors::default();
            decode(layout, &words, &mut frame, &[]);
            let value = |kind| frame.value(kind).unwrap();
            assert_eq!(
                value(Kind::MemoryMhz) * 2.,
                reference["memorySpeed"].as_f64().unwrap() as f32
            );
            assert_eq!(value(Kind::UncoreMhz), 2800.);
            assert_eq!(value(Kind::FabricMhz), 2000.);
            assert!((value(Kind::PptLimitWatts) - 105.).abs() < 0.001);
            assert!((value(Kind::TdcLimitAmps) - 108.).abs() < 0.001);
            assert_eq!(value(Kind::EdcLimitAmps), 160.);
            assert!(
                (value(Kind::PptWatts)
                    - reference["readings"]["packageWatts"].as_f64().unwrap() as f32)
                    .abs()
                    < 1.
            );
            assert!(
                (words[11] - reference["readings"]["controlCelsius"].as_f64().unwrap() as f32)
                    .abs()
                    < 0.25
            );
            assert!((value(Kind::VddpVolts) - 0.947).abs() < 0.001);
            // Each SVI3 block echoes the power at the head of the table.
            for (index, watts) in [
                (50, Kind::CoreRailWatts),
                (55, Kind::SocRailWatts),
                (60, Kind::MiscRailWatts),
            ] {
                assert!((value(watts) - words[index]).abs() < 0.1);
            }
            assert!(frame.core_temperatures.is_empty());
        }
    }

    #[test]
    fn repeated_8840hx_startup_values_are_skipped_but_live_samples_are_retained() {
        let mut words = [0.; 62];
        for index in [11, 51, 56, 61] {
            words[index] = 24.03916;
        }
        words[53..56].copy_from_slice(&[0.375612, 3.004895, 3.004895]);
        words[58..61].copy_from_slice(&[0.375612, 1.502447, 1.502447]);
        assert!(incomplete_sample(0x540208, &words));
        assert!(!incomplete_sample(0x540108, &words));
        assert!(!incomplete_sample(0x540208, &words[..60]));
        words[55] = 11.197;
        assert!(!incomplete_sample(0x540208, &words));
    }

    #[test]
    fn dual_ccd_reports_agree_on_ddr5_5200_and_the_three_supply_rails() {
        let layout = layout_for(0x540208, DRAGON).unwrap();
        // Last frame of #1033 (8840HX), #1077 (8940HX) and #1086 (7945HX).
        for (ppt, tdc, edc, core, soc, misc) in [
            (85., 90., 115., 0.94208, 1.1145, 1.1),
            (72., 108., 160., 0.73503, 1.105, 1.095),
            (75., 108., 160., 1.184, 1.0951, 1.095),
        ] {
            let mut words = vec![f32::NAN; layout.bytes / 4];
            for (i, value) in [
                (2, ppt),
                (8, tdc),
                (62, edc),
                (48, core),
                (53, soc),
                (58, misc),
                (71, 1733.333),
                (75, 2600.),
                (79, 2600.),
            ] {
                words[i] = value;
            }
            assert!(!incomplete_sample(layout.version, &words));
            let mut frame = CpuSensors::default();
            decode(layout, &words, &mut frame, &[]);
            for (kind, value) in [
                (Kind::PptLimitWatts, ppt),
                (Kind::TdcLimitAmps, tdc),
                (Kind::EdcLimitAmps, edc),
                (Kind::CoreVoltage, core),
                (Kind::SocVoltage, soc),
                (Kind::MiscVoltage, misc),
                (Kind::FabricMhz, 1733.333),
                (Kind::UncoreMhz, 2600.),
                (Kind::MemoryMhz, 2600.),
            ] {
                assert_eq!(frame.value(kind), Some(value));
            }
        }
    }

    #[test]
    fn dual_ccd_7945hx_header_keeps_power_and_rail_units_separate() {
        // Selected values from ZenTimings #57, comment 2507152441.
        let layout = layout_for(0x540208, DRAGON).unwrap();
        assert_eq!(layout.bytes, 0x8d0);
        let mut words = vec![f32::NAN; layout.bytes / 4];
        for (offset, value) in [
            (0x000, 55.),
            (0x008, 65.),
            (0x00c, 42.49424),
            (0x014, 44.80101),
            (0x020, 80.),
            (0x024, 16.44846),
            (0x028, 100.),
            (0x0bc, 1.040419),
            (0x0c0, 1.032785),
            (0x0c4, 16.45078),
            (0x0d4, 1.084881),
            (0x0e8, 1.095315),
            (0x0f8, 95.),
            (0x0fc, 49.),
            (0x11c, 1866.667),
            (0x12c, 2800.),
            (0x13c, 2800.),
            (0x430, 55.),
            (0x434, 0.94717),
        ] {
            words[offset / 4] = value;
        }
        let mut frame = CpuSensors::default();
        decode(layout, &words, &mut frame, &[]);
        assert_eq!(frame.value(Kind::PptLimitWatts), Some(65.));
        assert_eq!(frame.value(Kind::PptSlowWatts), Some(44.80101));
        assert_eq!(frame.value(Kind::EdcAmps), Some(49.));
        assert_eq!(frame.value(Kind::ThermalLimitCelsius), Some(100.));
        assert_eq!(frame.value(Kind::FabricMhz), Some(1866.667));
        assert_eq!(frame.value(Kind::MemoryMhz), Some(2800.));
        assert_eq!(frame.core_voltage, Some(1.032785));
        assert_eq!(frame.value(Kind::CoreCurrent), Some(16.45078));
        assert_eq!(frame.value(Kind::SocVoltage), Some(1.084881));
        assert_eq!(frame.value(Kind::MiscVoltage), Some(1.095315));
        assert_eq!(frame.value(Kind::VddpVolts), Some(0.94717));
    }
}
