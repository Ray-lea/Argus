use super::*;

#[test]
fn w890_does_not_share_the_trx50_atx_inputs() {
    let model = profile(0xd802, "ASUSTeK COMPUTER INC.", "Pro WS W890E-SAGE SE")
        .wiring
        .unwrap();
    let values = model.metrics(|r| match r {
        0x480 => Some(112),
        0x481 => Some(128),
        0x482 => Some(213),
        0x483 => Some(215),
        0x48a => Some(112),
        0x484 | 0x48b => panic!("other or standby input"),
        _ => None,
    });
    expect(&values, Kind::Plus12Volts, 12.288);
    expect(&values, Kind::Plus5Volts, 5.1072);
    expect(&values, Kind::Plus3v3Volts, 3.44);
    expect(&values, Kind::VcoreVolts, 0.896);
    for name in ["Pro WS TRX50-SAGE WIFI A", "Pro WS TRX50-SAGE WIFI"] {
        let trx = profile(0xd802, "ASUS", name).wiring.unwrap();
        let values = trx.metrics(|r| match r {
            0x481 | 0x484 => Some(125),
            0x48a => Some(151),
            0x48f => Some(135),
            _ => None,
        });
        expect(&values, Kind::VddioVolts, 1.208);
        expect(&values, Kind::SocVolts, 1.08);
        expect(&values, Kind::Plus12Volts, 12.);
        expect(&values, Kind::Plus5Volts, 5.);
        assert_eq!(trx.headers[5], Some("W_PUMP+"));
    }
    assert!(
        profile(0xd42b, "ASUS", "Pro WS W890E-SAGE SE")
            .wiring
            .is_none()
    );
}

#[test]
fn separate_pump_and_chassis_assignments_on_x670e() {
    for name in ["TUF GAMING X670E-PLUS WIFI", "ROG CROSSHAIR X670E HERO"] {
        let model = profile(0xd802, "ASUS", name).wiring.unwrap();
        assert_eq!(model.headers[1], Some("CPU_FAN"));
        assert_eq!(model.headers[4], Some("CHA_FAN4"));
        assert_eq!(model.headers[5], None);
        assert_eq!(model.headers[6], Some("AIO_PUMP"));
    }
    let gene = profile(0xd802, "ASUS", "ROG CROSSHAIR X670E GENE")
        .wiring
        .unwrap();
    assert_eq!(gene.headers.len(), 2);
    let proart = profile(0xd802, "ASUS", "ProArt X670E-CREATOR WIFI")
        .wiring
        .unwrap();
    assert_eq!(proart.headers, [None, Some("CPU_FAN")]);
    assert!(
        profile(0xd42b, "ASUS", "TUF GAMING X670E-PLUS WIFI")
            .wiring
            .is_none()
    );
}

#[test]
fn small_asrock_boards_have_a_different_atx_pin_and_monitor_source() {
    for (id, board, twelve) in [
        (0xc911, "B450 Gaming-ITX/ac", false),
        (0xd121, "Z390M-ITX/ac", true),
    ] {
        let model = profile(id, "ASRock", board).wiring.unwrap();
        for source in [1, 3, 0xff] {
            let values = model.metrics(|r| match r {
                0x621 => Some(source),
                0x27 if source == 1 => Some(37),
                0x490 => Some(30),
                0x48d => Some(210),
                0x48c if twelve => Some(228),
                0x489 | 0x48c | 0x27 => panic!("unconfirmed assignment"),
                _ => None,
            });
            expect(
                &values,
                Kind::MotherboardCelsius,
                if source == 1 { 37. } else { 30. },
            );
            expect(&values, Kind::Plus5Volts, 5.04);
            if twelve {
                expect(&values, Kind::Plus12Volts, 12.0384)
            } else {
                assert_eq!(value(&values, Kind::Plus12Volts), None)
            }
        }
    }
}

#[test]
fn x370_uses_the_soc_input_without_assuming_a_five_volt_divider() {
    let model = profile(0xd352, "MSI", "X370 SLI PLUS (MS-7A33)")
        .wiring
        .unwrap();
    let values = model.metrics(|r| match r {
        0x481 => Some(130),
        0x484 => Some(125),
        0x48d => Some(85),
        0x483 => panic!("disputed supply"),
        _ => None,
    });
    expect(&values, Kind::SocVolts, 1.04);
    expect(&values, Kind::DramVolts, 1.36);
    assert_eq!(value(&values, Kind::Plus5Volts), None);
    assert_eq!(model.headers[0], Some("PUMP_FAN1"));
}
