//! Krackan Point (Ryzen AI 300, Family 1Ah Model 60h) SMU fields and per-core arrays (`0x00650005`).
use super::{CoreSampler, Kind, known_smu, valid};
use argus_core::hardware::CpuCoreSensors;

// Word indices corroborated by HWiNFO64 sensors and live hardware support samples on
// AMD Ryzen AI 7 H 350 (Family 1Ah Model 60h, SMU 11.101.13.0, table 0x00650005).
pub(super) const FIELDS: &[(Kind, usize, f64, f64)] = &[
    (Kind::PptLimitWatts, 2, 1., 2000.),
    (Kind::PptWatts, 3, 0., 2000.),
    (Kind::PptSlowWatts, 5, 0., 2000.),
    (Kind::TdcLimitAmps, 12, 1., 2000.),
    (Kind::TdcAmps, 13, 0., 2000.),
    (Kind::ThermalLimitCelsius, 16, 40., 125.),
    (Kind::EdcLimitAmps, 30, 1., 2000.),
    (Kind::EdcAmps, 35, 0., 2000.),
    (Kind::CoreVoltage, 170, 0.1, 2.5),
    (Kind::CoreCurrent, 171, 0., 2000.),
    (Kind::CoreRailWatts, 172, 0., 2000.),
    (Kind::CoreVrmCelsius, 173, 1., 150.),
    (Kind::SocVid, 174, 0.1, 2.5),
    (Kind::SocVoltage, 175, 0.1, 2.5),
    (Kind::SocCurrent, 176, 0., 2000.),
    (Kind::SocRailWatts, 177, 0., 500.),
    (Kind::SocVrmCelsius, 178, 1., 150.),
];

/// Float arrays starting at word 586 (8 physical slots x 8 columns):
/// watts, volts, temperatures, freq, eff_freq, C0, C1, C6.
pub(super) struct CoreBlock<'a> {
    watts: &'a [f32],
    temperatures: &'a [f32],
    residency: [&'a [f32]; 3],
}

impl<'a> CoreBlock<'a> {
    pub(super) fn new(version: u32, table: &'a [f32], cores: &[CoreSampler]) -> Option<Self> {
        if version != 0x650005 {
            return None;
        }
        const LANES: usize = 8;
        let data = table.get(586..586 + 8 * LANES)?;
        let column = |n: usize| &data[n * LANES..(n + 1) * LANES];
        let watts = column(0);
        let volts = column(1);
        let temperatures = column(2);
        let residency = [5, 6, 7].map(column);
        if cores.is_empty() || cores.len() > LANES {
            return None;
        }
        let mut used = [false; LANES];
        for core in cores {
            let slot = core.smu_slot?;
            if slot >= LANES || used[slot] {
                return None;
            }
            used[slot] = true;
        }
        for (slot, &active) in used.iter().enumerate() {
            if active {
                if !(0.1..=2.).contains(&volts[slot]) {
                    return None;
                }
            } else if watts[slot] != 0.
                || volts[slot] != 0.
                || residency.map(|values| values[slot]) != [0., 0., 100.]
            {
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
mod tests {
    use super::super::{CpuSensors, Identity, UnsupportedSmuTable, decode, layout_for};
    use super::{CoreSampler, CpuCoreSensors, Kind};

    const KRACKAN: Identity = Identity {
        intel: false,
        family: 0x1a,
        model: 0x60,
        thermal: 0,
    };

    fn samplers(count: usize) -> Vec<CoreSampler> {
        (0..count)
            .map(|i| CoreSampler::fixture(i as u32, i, (i * 2) as u8))
            .collect()
    }

    #[test]
    fn krackan_point_table_requires_family_1a_model_60() {
        for id in [
            Identity {
                family: 0x19,
                ..KRACKAN
            },
            Identity {
                model: 0x24,
                ..KRACKAN
            },
            Identity {
                model: 0x61,
                ..KRACKAN
            },
            Identity {
                intel: true,
                ..KRACKAN
            },
        ] {
            assert_eq!(
                layout_for(0x650005, id).unwrap_err(),
                UnsupportedSmuTable::Processor
            );
        }
        assert_eq!(
            layout_for(0x650006, KRACKAN).unwrap_err(),
            UnsupportedSmuTable::Version
        );
    }

    #[test]
    fn both_ai_7_350_samples_agree_with_independent_readings() {
        let layout = layout_for(0x650005, KRACKAN).unwrap();
        for (raw, reference) in [
            (
                include_bytes!("../../../../vendor/cpu-layouts/fixtures/smu-650005-first.bin"),
                include_str!("../../../../vendor/cpu-layouts/fixtures/smu-650005-first.json"),
            ),
            (
                include_bytes!("../../../../vendor/cpu-layouts/fixtures/smu-650005-last.bin"),
                include_str!("../../../../vendor/cpu-layouts/fixtures/smu-650005-last.json"),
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
            let cores = samplers(8);
            let mut frame = CpuSensors {
                cores: cores
                    .iter()
                    .map(|c| CpuCoreSensors {
                        core: c.core,
                        ..Default::default()
                    })
                    .collect(),
                ..Default::default()
            };
            decode(layout, &words, &mut frame, &cores);
            let value = |kind| frame.value(kind).unwrap();
            assert!(
                (value(Kind::FabricMhz)
                    - reference["unverified"]["fabricMhz"].as_f64().unwrap() as f32)
                    .abs()
                    < 0.1
            );
            assert!(
                (value(Kind::UncoreMhz)
                    - reference["unverified"]["uncoreMhz"].as_f64().unwrap() as f32)
                    .abs()
                    < 0.1
            );
            assert!(
                (value(Kind::MemoryMhz)
                    - reference["unverified"]["memoryMhz"].as_f64().unwrap() as f32)
                    .abs()
                    < 0.1
            );
            assert!((value(Kind::PptLimitWatts) - 60.).abs() < 0.001);
            assert!((value(Kind::TdcLimitAmps) - 90.).abs() < 0.001);
            assert!((value(Kind::EdcLimitAmps) - 150.).abs() < 0.001);
            assert!((value(Kind::ThermalLimitCelsius) - 83.).abs() < 0.001);
            assert!(
                (value(Kind::PptWatts)
                    - reference["readings"]["packageWatts"].as_f64().unwrap() as f32)
                    .abs()
                    < 1.
            );
            assert_eq!(value(Kind::CoreVoltage), words[170]);
            assert_eq!(value(Kind::SocVid), words[174]);
            assert_eq!(value(Kind::SocVoltage), words[175]);
            assert!(
                (value(Kind::SocVoltage) * value(Kind::SocCurrent) - value(Kind::SocRailWatts))
                    .abs()
                    < 0.05
            );
            assert!(value(Kind::CoreRailWatts) > 0.);
            assert!(value(Kind::SocRailWatts) > 0.);
            assert_eq!(frame.core_temperatures.len(), 8);
            for (i, c) in frame.cores.iter().enumerate() {
                let msr = reference["readings"]["coreWatts"][i].as_f64().unwrap() as f32;
                assert!((c.watts.unwrap() - msr).abs() < 1.);
                assert!((25.0..=50.0).contains(&c.celsius.unwrap()));
                let sum = c.smu_c0_percent.unwrap() + c.c1_percent.unwrap() + c.c6_percent.unwrap();
                assert!((sum - 100.).abs() < 0.5);
                assert_eq!(frame.core_temperatures[i].processor, (i * 2) as u8);
            }
        }
    }
}
