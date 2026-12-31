use super::*;

fn metrics(chip: u16, vendor: &str, board: &str, inputs: &[(u16, u8)]) -> Vec<BoardMetric> {
    profile(chip, vendor, board)
        .wiring
        .unwrap()
        .metrics(|r| inputs.iter().find(|(reg, _)| *reg == r).map(|(_, v)| *v))
}

#[test]
fn explicit_dividers_and_unconfirmed_vcore_follow_the_exact_board() {
    let inputs = [
        (0x480, 125),
        (0x482, 205),
        (0x486, 120),
        (0x48d, 150),
        (0x491, 46),
    ];
    let apex = metrics(0xd806, "ASUS", "ROG CROSSHAIR X870E APEX", &inputs);
    expect(&apex, Kind::VcoreVolts, 151. / 136.);
    expect(&apex, Kind::SocVolts, 0.96 * 91. / 82.);
    expect(&apex, Kind::VddioVolts, 1.2 * 91. / 82.);
    expect(&apex, Kind::AvsbVolts, 3.28);
    expect(&apex, Kind::CpuSocketCelsius, 46.);
    assert_eq!(value(&apex, Kind::AvccVolts), None);
    assert_eq!(value(&apex, Kind::VrmCelsius), None);

    let glacial = metrics(0xd806, "ASUS", "ROG CROSSHAIR X870E GLACIAL", &inputs);
    expect(&glacial, Kind::VrmCelsius, 46.);
    assert_eq!(value(&glacial, Kind::CpuSocketCelsius), None);
    for board in ["ROG STRIX X670E-A GAMING WIFI", "PROART X670E-CREATOR WIFI"] {
        let chip = profile(0xd802, "ASUS", board);
        let values = chip.wiring.unwrap().metrics(|reg| {
            assert_ne!(reg, 0x480, "upstream marks Vcore as wrong");
            None
        });
        assert!(values.is_empty());
    }
}

#[test]
fn banked_rails_drop_filled_channels_and_impossible_dividers_independently() {
    let data = metrics(
        0xd806,
        "ASUS",
        "PRIME X870-P",
        &[
            (0x480, 0xff),
            (0x481, 125),
            (0x483, 208),
            (0x484, 219),
            (0x487, 1),
            (0x5d, 1),
            (0x488, 50),
            (0x48a, 0),
        ],
    );
    expect(&data, Kind::Plus5Volts, 5.);
    expect(&data, Kind::Plus3v3Volts, 3.328);
    expect(&data, Kind::BatteryVolts, 0.8);
    for kind in [
        Kind::Plus12Volts,
        Kind::VcoreVolts,
        Kind::Standby3v3Volts,
        Kind::VddioVolts,
    ] {
        assert_eq!(value(&data, kind), None);
    }
    let data = metrics(
        0xd451,
        "MSI",
        "B450-A PRO (MS-7B86)",
        &[(0x480, 120), (0x48c, 136), (0x48d, 85)],
    );
    expect(&data, Kind::VcoreVolts, 0.96);
    expect(&data, Kind::SocVolts, 1.088);
    expect(&data, Kind::DramVolts, 1.36);
}

#[test]
fn asrock_thermistors_follow_routing_and_disconnected_probes_stay_absent() {
    for board in ["X870E Nova WiFi", "X870E Taichi", "X870E Taichi Lite"] {
        let data = metrics(
            0xd802,
            "ASRock",
            board,
            &[
                (0x100, 6),
                (0x73, 35),
                (0x74, 0x80),
                (0x300, 5),
                (0x77, 30),
                (0x78, 0),
                (0x494, 99),
                (0x495, 0xd8),
                (0x4a2, 41),
                (0x491, 53),
            ],
        );
        expect(&data, Kind::Probe1Celsius, 30.);
        expect(&data, Kind::Probe2Celsius, 35.5);
        expect(&data, Kind::Probe3Celsius, 41.);
        assert_eq!(
            value(&data, Kind::CpuSocketCelsius),
            (board == "X870E Nova WiFi").then_some(53.)
        );
        let open = metrics(
            0xd802,
            "ASRock",
            board,
            &[(0x494, 0xd8), (0x495, 0xff), (0x4a2, 0)],
        );
        assert!(open.is_empty());
    }
    let hdv = metrics(
        0xd802,
        "ASRock",
        "B650M-HDV/M.2",
        &[(0x494, 19), (0x4a2, 37)],
    );
    assert!(hdv.is_empty());
}

#[test]
fn a_thermistor_slot_must_identify_the_right_source() {
    let strix = "ROG STRIX X670E-E GAMING WIFI";
    for (id, expected) in [(0x1f, Some(33.5)), (0xff, None), (0, None), (9, None)] {
        let data = metrics(
            0xd802,
            "ASUS",
            strix,
            &[(0x900, id), (0x7b, 33), (0x7c, 128), (0x496, 93)],
        );
        assert_eq!(value(&data, Kind::Probe1Celsius), expected);
    }
    let moved = metrics(0xd802, "ASUS", strix, &[(0x621, 0x1f), (0x27, 27)]);
    expect(&moved, Kind::Probe1Celsius, 27.);
    let name = "ROG STRIX B850-A GAMING WIFI";
    for id in [0x20, 0x00, 0x80, 0xff] {
        let data = metrics(0xd806, "ASUS", name, &[(0x900, id), (0x7b, 43)]);
        assert_eq!(
            value(&data, Kind::Probe1Celsius),
            (id == 0x20).then_some(43.)
        );
    }
    let data = metrics(
        0xd42b,
        "ASUS",
        "ROG STRIX B760-I GAMING WIFI",
        &[(0xc00, 10), (0x4a2, 38), (0x4a1, 0x80)],
    );
    expect(&data, Kind::Probe1Celsius, 38.5);
}
