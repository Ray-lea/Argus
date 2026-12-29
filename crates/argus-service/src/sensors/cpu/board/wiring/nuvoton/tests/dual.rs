use super::*;

#[test]
fn b550_and_z690_taichi_assign_the_preexisting_d42a_id_different_jobs() {
    let rear = profile_at(0xd42a, 0x2e, "ASRock", "B550 Taichi");
    assert_eq!(rear.name, "NCT6796DR");
    let model = rear.wiring.unwrap();
    assert!(model.headers.is_empty());
    let values = model.metrics(|reg| match reg {
        0x480 => Some(75),
        0x481 | 0x484 => Some(210),
        0x485 => Some(125),
        0x486 => Some(170),
        0x490 => panic!("board temperature is on the other chip"),
        _ => None,
    });
    expect(&values, Kind::VcoreVolts, 1.2);
    expect(&values, Kind::Plus5Volts, 5.04);
    expect(&values, Kind::Plus12Volts, 11.088);
    expect(&values, Kind::SocVolts, 1.);
    expect(&values, Kind::DramVolts, 1.36);
    assert!(profile(0xd423, "ASRock", "B550 Taichi").wiring.is_none());
    let companion = profile_at(0xd42a, 0x4e, "ASRock", "Z690 Taichi");
    assert_eq!(companion.name, "NCT5585D");
    assert!(!companion.uses_latch());
    let model = companion.wiring.unwrap();
    assert_eq!(model.headers[0], Some("CHA_FAN3"));
    assert_eq!(model.headers[1], Some("CHA_FAN4"));
    assert_eq!(model.headers[6], Some("CHA_FAN2"));
    let values = model.metrics(|reg| (reg == 0x483).then_some(206));
    assert_eq!(values.len(), 1);
    expect(&values, Kind::Plus3v3Volts, 3.296);
}

#[test]
fn nova_uses_distinct_parts_on_identical_d42a_ids() {
    let nova = "Z790 Nova WiFi";
    let primary = profile_at(0xd42a, 0x2e, "ASRock", nova);
    let secondary = profile_at(0xd42a, 0x4e, "ASRock", nova);
    assert_eq!(primary.name, "NCT6796DE");
    assert_eq!(secondary.name, "NCT5585D");
    assert!(primary.uses_latch());
    assert!(!secondary.uses_latch());
    let data = secondary
        .read(&BankedIo::new(0x4e, 0, |r| {
            Some(match r {
                0x804f => 0x5c,
                0x4f => 0xa3,
                0x4b0 | 0x4b2 => 0x15,
                0x4b1 | 0x4b3 => 3,
                _ => panic!("unexpected secondary register {r:#x}"),
            })
        }))
        .unwrap();
    assert_eq!(data.headers[..2], [Some("VRM_FAN"), Some("MOS_FAN")]);
    assert_eq!(data.fans[..2], [Some(2000.); 2]);
    assert!(data.fans[2..].iter().all(Option::is_none));
    let model = primary.wiring.unwrap();
    assert_eq!(model.headers[0], Some("CHA_FAN3"));
    assert_eq!(model.headers[6], Some("CHA_FAN5"));
    let values = model.metrics(|reg| match reg {
        0x480 => Some(135),
        0x481 => Some(209),
        0x483 => Some(204),
        // LHM and the utility disagree on +12 V.
        0x484 | 0x48c => panic!("ambiguous divider"),
        0x490 => Some(40),
        0x492 => Some(31),
        0x493 => Some(0xff),
        0x494 => Some(33),
        _ => None,
    });
    expect(&values, Kind::MotherboardCelsius, 40.);
    expect(&values, Kind::Probe1Celsius, 31.);
    assert_eq!(value(&values, Kind::Probe2Celsius), None);
    expect(&values, Kind::Probe3Celsius, 33.);
    expect(&values, Kind::Plus5Volts, 5.016);
    assert_eq!(value(&values, Kind::Plus12Volts), None);
    assert!(profile_at(0xd42b, 0x4e, "ASRock", nova).wiring.is_none());
    assert!(
        profile_at(0xd42a, 0x4e, "ASRock", "Z790 Nova WiFi II")
            .wiring
            .is_none()
    );
}

#[test]
fn taichi_600_series_fan_inputs_and_dram_are_not_the_800_series_layout() {
    for name in ["X670E Taichi", "B650E Taichi", "B650E Taichi Lite"] {
        let chip = profile(0xd802, "ASRock", name);
        assert_eq!(chip.name, "NCT6796DS");
        let layout = chip.wiring.unwrap();
        assert_eq!(
            layout.headers[..5],
            [
                Some("CHA_FAN3"),
                Some("CPU_FAN1"),
                Some("CPU_FAN2"),
                Some("CHA_FAN1"),
                Some("CHA_FAN2")
            ]
        );
        let readings = layout.metrics(|reg| match reg {
            0x481 => Some(228),
            0x484 => Some(210),
            0x48a => Some(75),
            0x48e => Some(157),
            0x490 => Some(35),
            _ => None,
        });
        expect(&readings, Kind::Plus12Volts, 12.0384);
        expect(&readings, Kind::Plus5Volts, 5.04);
        expect(&readings, Kind::SocVolts, 1.2);
        expect(&readings, Kind::DramVolts, 1.256);
        expect(&readings, Kind::MotherboardCelsius, 35.);
    }
    let newer = profile(0xd802, "ASRock", "X870E Taichi").wiring.unwrap();
    assert_eq!(newer.headers[0], Some("CHA_FAN1"));
    assert!(
        newer
            .metrics(|reg| (reg == 0x48e).then_some(157))
            .is_empty()
    );
}
