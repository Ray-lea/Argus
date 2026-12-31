//! Regression data includes the two load levels in #1033 and the single CCD in #1023.
use super::{CoreBlock, CoreSampler, CpuCoreSensors};
use crate::sensors::cpu::{
    CpuSensors, Identity,
    smu::{decode, layout_for},
    telemetry::core_slots,
};

fn words(raw: &[u8]) -> Vec<f32> {
    raw.as_chunks::<4>()
        .0
        .iter()
        .map(|w| f32::from_le_bytes(*w))
        .collect()
}

fn samplers(slots: impl IntoIterator<Item = usize>) -> Vec<CoreSampler> {
    slots
        .into_iter()
        .enumerate()
        .map(|(i, slot)| CoreSampler::fixture(i as u32, slot, (i * 2) as u8))
        .collect()
}

fn read(version: u32, data: &[f32], cores: &[CoreSampler]) -> CpuSensors {
    let id = Identity {
        intel: false,
        family: 0x19,
        model: 0x61,
        thermal: 0,
    };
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
    decode(layout_for(version, id).unwrap(), data, &mut frame, cores);
    frame
}

fn compare(version: u32, raw: &[u8], reference: &str) -> CpuSensors {
    let reference: serde_json::Value = serde_json::from_str(reference).unwrap();
    let count = reference["cpu"]["cores"].as_u64().unwrap() as usize;
    let readings = &reference["readings"];
    let frame = read(version, &words(raw), &samplers(0..count));
    assert_eq!(frame.core_temperatures.len(), count);
    for (i, c) in frame.cores.iter().enumerate() {
        let msr = readings["coreWatts"][i].as_f64().unwrap() as f32;
        assert!((c.watts.unwrap() - msr).abs() < 1.);
        let sum = c.smu_c0_percent.unwrap() + c.c1_percent.unwrap() + c.c6_percent.unwrap();
        assert!((sum - 100.).abs() < 0.01);
        assert_eq!(frame.core_temperatures[i].processor, (i * 2) as u8);
        assert!(c.voltage.is_none() && c.vid.is_none() && c.clock_mhz.is_none());
    }
    for (i, ccd) in frame.cores.chunks(8).enumerate() {
        let hottest = ccd
            .iter()
            .map(|c| c.celsius.unwrap())
            .reduce(f32::max)
            .unwrap();
        let sensor = readings["ccdCelsius"][i].as_f64().unwrap() as f32;
        assert!((hottest - sensor).abs() < 4.);
    }
    frame
}

const LIGHT: &[u8] =
    include_bytes!("../../../../../vendor/cpu-layouts/fixtures/smu-540208-first.bin");

#[test]
fn dragon_range_counters_track_power_temperature_and_load_on_both_layouts() {
    let single = compare(
        0x540108,
        include_bytes!("../../../../../vendor/cpu-layouts/fixtures/smu-540108-last.bin"),
        include_str!("../../../../../vendor/cpu-layouts/fixtures/smu-540108-last.json"),
    );
    assert!((single.cores[0].celsius.unwrap() - 40.485).abs() < 0.01);
    assert!((single.cores[0].c1_percent.unwrap() - 78.208).abs() < 0.01);
    let idle = compare(
        0x540208,
        LIGHT,
        include_str!("../../../../../vendor/cpu-layouts/fixtures/smu-540208-first.json"),
    );
    let busy = compare(
        0x540208,
        include_bytes!("../../../../../vendor/cpu-layouts/fixtures/smu-540208-last.bin"),
        include_str!("../../../../../vendor/cpu-layouts/fixtures/smu-540208-last.json"),
    );
    for (low, high) in idle.cores.iter().zip(&busy.cores) {
        assert!(high.celsius.unwrap() > low.celsius.unwrap() + 20.);
        assert!(high.smu_c0_percent.unwrap() > 99.);
        assert!(high.c6_percent.unwrap() < 1.);
    }
    assert!(idle.cores[15].c6_percent.unwrap() > 99.);
    assert!((idle.cores[0].c1_percent.unwrap() - 38.78).abs() < 0.01);
}

#[test]
fn disabled_8840hx_slots_keep_temperatures_but_never_get_a_core() {
    let ids: Vec<_> = (0..6).chain(8..14).collect();
    let slots = core_slots(&ids, &[0x0c, 0x14]).unwrap();
    let mut cores = samplers(slots);
    let mut data = words(LIGHT);
    // Reproduce #1033's four disabled lanes, including their plausible temperatures.
    for i in [2, 3, 10, 12] {
        for base in [298, 314, 378, 394] {
            data[base + i] = 0.;
        }
        data[410 + i] = 100.;
        data[330 + i] = 49.77;
    }
    let frame = read(0x540208, &data, &cores);
    assert_eq!(frame.core_temperatures.len(), 12);
    assert_eq!(frame.cores[2].celsius, Some(data[334]));
    assert_eq!(frame.cores[8].celsius, Some(data[341]));
    assert!(frame.cores.iter().all(|c| c.celsius != Some(49.77)));
    for slot in [None, Some(2), Some(0), Some(16)] {
        cores[2].smu_slot = slot;
        let frame = read(0x540208, &data, &cores);
        assert!(frame.core_temperatures.is_empty());
        assert!(
            frame
                .cores
                .iter()
                .all(|c| c.watts.is_none() && c.smu_c0_percent.is_none())
        );
        assert!(frame.core_voltage.is_some());
    }
}

#[test]
fn bad_core_data_is_skipped_and_independent_msr_readings_survive() {
    let mut data = words(LIGHT);
    let cores = samplers(0..16);
    assert!(CoreBlock::new(0x540209, &data, &cores).is_none());
    assert!(CoreBlock::new(0x540208, &data[..425], &cores).is_none());
    assert!(CoreBlock::new(0x540108, &data, &cores).is_none());
    data[330] = f32::NAN;
    data[378] = 0.;
    data[299] = f32::INFINITY;
    let block = CoreBlock::new(0x540208, &data, &cores).unwrap();
    let mut first = CpuCoreSensors {
        watts: Some(7.),
        clock_mhz: Some(3000.),
        ..Default::default()
    };
    block.apply(0, &mut first);
    assert_eq!(first.watts, Some(7.));
    assert_eq!(first.clock_mhz, Some(3000.));
    assert!(first.celsius.is_none() && first.smu_c0_percent.is_none());
    assert!(first.c1_percent.is_none() && first.c6_percent.is_none());
    let frame = read(0x540208, &data, &cores);
    assert!(frame.cores[1].watts.is_none() && frame.cores[1].celsius.is_some());
}
