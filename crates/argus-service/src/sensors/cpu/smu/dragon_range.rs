//! Dragon Range header (Argus #1023, ZenTimings #57, zensmu #44).
//! Only package fields are shared. CCD and per-core offsets are not assumed.
use super::Kind;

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

#[cfg(test)]
mod tests {
    use super::super::{CpuSensors, Identity, UnsupportedSmuTable, decode, layout_for};
    use super::Kind;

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
