use super::*;

// AIDA64 ISA dump in LibreHardwareMonitor #1720. The tachometers and
// integer RPMs are separate blocks in bank 4. No device identifiers.
#[test]
fn x670e_f_report_has_seven_matching_counters_and_distinct_fixed_rails() {
    // 4CCh is the seventh counter, followed by its direct RPM at 4CEh.
    const BANK4_C0: [u8; 16] = [
        0x03, 0x59, 0x03, 0x2d, 0x03, 0x40, 0x03, 0x55, 0x03, 0x42, 0x03, 0x8a, 0x07, 0x17, 0x15,
        0x59,
    ];
    let chip = profile(
        0xd802,
        "ASUSTeK COMPUTER INC.",
        "ROG STRIX X670E-F GAMING WIFI",
    );
    let io = BankedIo::new(0x4e, 0x0b, |reg| match reg {
        0x804f => Some(0x5c),
        0x4f => Some(0xa3),
        0x5d => Some(1),
        0x480..=0x488 => {
            Some([0x80, 0x7e, 0xd4, 0xd0, 0x7d, 0x80, 0x90, 0xd4, 0xd1][usize::from(reg - 0x480)])
        }
        0x100 | 0x200 | 0x300 => Some(0x10),
        // The report ends at bank 7. Leave the other selectors unavailable.
        0x800 | 0x900 | 0xa00 | 0xb00 | 0xc00 | 0xc26..=0xc2b => None,
        0x621 => Some(1),
        0x622 => Some(2),
        0x490 => Some(0x20),
        0x491 => Some(0x24),
        0x4b0..=0x4bb => Some(
            [
                0x31, 7, 0x33, 0x1c, 0x32, 0x15, 0x31, 0x0d, 0x32, 0x12, 0x2e, 0x11,
            ][usize::from(reg - 0x4b0)],
        ),
        0x4cc | 0x4cd => Some(BANK4_C0[usize::from(reg - 0x4c0)]),
        _ => panic!("unexpected register {reg:#x}"),
    });
    let data = chip.read(&io).unwrap();
    assert_eq!(value(&data.metrics, Kind::Probe1Celsius), None);
    for (index, offset) in [0, 2, 4, 6, 8, 10, 14].into_iter().enumerate() {
        let rpm = u16::from_be_bytes([BANK4_C0[offset], BANK4_C0[offset + 1]]);
        assert_eq!(data.fans[index].unwrap() as u16, rpm);
    }
    for (kind, measured) in [
        (Kind::Plus5Volts, 5.04),
        (Kind::Plus12Volts, 12.),
        (Kind::Plus3v3Volts, 3.328),
        (Kind::AvccVolts, 3.392),
        (Kind::Standby3v3Volts, 3.392),
        (Kind::BatteryVolts, 3.344),
        (Kind::MotherboardCelsius, 32.),
        (Kind::VrmCelsius, 36.),
    ] {
        expect(&data.metrics, kind, measured);
    }
    assert_eq!(io.bank.get(), 0x0b);
}

#[test]
fn reported_d806_variants_keep_the_fixed_inputs_and_skip_unspecified_external_wiring() {
    for board in [
        "PRIME X870-P WIFI",
        "PRIME Z890-P WIFI",
        "B850M AYW GAMING WIFI",
        "ROG CROSSHAIR X870E DARK HERO",
        "TUF GAMING B850M-PLUS WIFI7 W",
        "TUF GAMING B850M-PLUS",
        "ROG STRIX B850-F GAMING WIFI",
    ] {
        let chip = profile(0xd806, "ASUS", board);
        let wiring = chip.wiring.unwrap();
        let values = wiring.metrics(|reg| {
            Some(match reg {
                0x483 => 208,
                0x487 => 213,
                0x488 => 205,
                0x5d => 1,
                0x490 => 39,
                _ => panic!("unexpected input {reg:#x} on {board}"),
            })
        });
        assert_eq!(values.len(), 4);
        expect(&values, Kind::Plus3v3Volts, 3.328);
        expect(&values, Kind::Standby3v3Volts, 3.408);
        expect(&values, Kind::BatteryVolts, 3.28);
        expect(&values, Kind::MotherboardCelsius, 39.);
        assert!(wiring.headers.is_empty());
        assert!(profile(0xd802, "ASUS", board).wiring.is_none());
        assert!(profile(0xd806, "ASRock", board).wiring.is_none());
    }
}

#[test]
fn regional_x570_and_z490_variants_use_only_confirmed_headers() {
    // LHM #2684 identifies the Brazilian chipset fan. The plain model
    // has a different lm-sensors file; preserve its existing assignment.
    let model = |name| profile(0xd42b, "ASUS", name).wiring.unwrap();
    let br = model("TUF GAMING X570-PLUS_BR");
    assert_eq!(br.headers.iter().flatten().count(), 1);
    assert_eq!(br.headers[4], Some("PCH_FAN"));
    let samples = br.metrics(|reg| match reg {
        0x490 => Some(25),
        0x670 | 0xc26 => panic!("unverified chipset input"),
        _ => None,
    });
    expect(&samples, Kind::MotherboardCelsius, 25.);
    assert_eq!(value(&samples, Kind::ChipsetCelsius), None);
    assert_eq!(model("TUF GAMING X570-PLUS").headers.get(4), None);
    assert_eq!(
        model("ROG STRIX Z490-H GAMING").headers,
        [Some("CHA_FAN1"), Some("CPU_FAN")]
    );
    assert!(model("PRIME B760-PLUS D4").headers.is_empty());
}
