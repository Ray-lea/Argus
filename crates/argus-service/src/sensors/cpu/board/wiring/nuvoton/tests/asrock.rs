use super::*;

fn am5(name: &str) -> Model {
    let chip = profile(0xd802, "ASRock Inc.", name);
    assert_eq!(chip.name, "NCT6796DS");
    chip.wiring.unwrap()
}

#[test]
fn hdv_dump_agrees_with_both_direct_rpm_words_and_the_atx_dividers() {
    // LibreHardwareMonitor PR 2525, B650M-HDV/M.2, D802h.
    let chip = profile(0xd802, "ASRock", "B650M-HDV/M.2");
    let frame = chip
        .read(&BankedIo::new(0x4e, 0, |reg| match reg {
            0x804f => Some(0x5c),
            0x4f => Some(0xa3),
            0x5d | 0x100 => Some(1),
            0x73 | 0x491 => Some(0x23),
            0x74 => Some(0),
            0x480..=0x48e => Some(
                [
                    0x80, 0xe4, 0xd6, 0xcf, 0xd1, 0x83, 0x99, 0xd6, 0xcd, 0x70, 0x45, 0x46, 0x80,
                    0x70, 0x9d,
                ][usize::from(reg - 0x480)],
            ),
            0x4b0..=0x4bb => Some(
                [
                    0xff, 0x1f, 0x1d, 0x0d, 0xff, 0x1f, 0xff, 0x1f, 0x47, 0, 0xff, 0x1f,
                ][usize::from(reg - 0x4b0)],
            ),
            0x4cc => Some(0xff),
            0x4cd => Some(31),
            _ => None,
        }))
        .unwrap();
    for (i, rpm) in [(1, 0x59a), (4, 0x252)] {
        assert!((frame.fans[i].unwrap() - rpm as f32).abs() < 1.);
    }
    assert_eq!(frame.headers[0], None);
    assert_eq!(frame.headers[3], Some("CHA_FAN1"));
    assert_eq!(frame.headers[4], Some("CHA_FAN2"));
    expect(&frame.metrics, Kind::Plus12Volts, 12.0384);
    expect(&frame.metrics, Kind::Plus5Volts, 5.016);
    expect(&frame.metrics, Kind::VcoreVolts, 1.024);
    expect(&frame.metrics, Kind::SocVolts, 1.104);
    expect(&frame.metrics, Kind::VddioVolts, 1.256);
    expect(&frame.metrics, Kind::BatteryVolts, 3.28);
    expect(&frame.metrics, Kind::MotherboardCelsius, 35.);
    expect(&frame.metrics, Kind::CpuSocketCelsius, 35.);
}

#[test]
fn near_names_and_pump_variants_use_their_own_fan_headers() {
    let normal = am5("A620M-HDV/M.2");
    let plus = am5("A620M-HDV/M.2+");
    let p = am5("A620M-HDVP");
    assert_eq!(normal.headers, plus.headers);
    assert_eq!(normal.headers[3], Some("CHA_FAN1"));
    assert_eq!(p.headers[3], None);
    assert_eq!(p.headers[5], Some("CHA_FAN1"));
    for (name, pump) in [
        ("A620AM Pro RS", 2),
        ("B850 Challenger WiFi", 0),
        ("X870 Nova WiFi", 3),
        ("X870 Pro RS WiFi", 5),
    ] {
        let model = am5(name);
        assert_eq!(model.headers[pump], Some("AIO_PUMP"));
        assert_eq!(model.headers[1], Some("CPU_FAN1"));
    }
    assert!(
        profile(0xd802, "ASRock", "A620M-HDV/M.2++")
            .wiring
            .is_none()
    );
    assert!(profile(0xd42a, "ASRock", "A620M-HDV/M.2+").wiring.is_none());
    assert!(profile(0xd802, "ASUS", "X870 Pro RS").wiring.is_none());
    assert_eq!(profile(0xd802, "ASRock", "B650M-C").name, "NCT6799D");
}

#[test]
fn only_a_fitted_probe_or_vrm_input_has_a_temperature_route() {
    let read = |r| match r {
        0x490 => Some(31),
        0x492 => Some(51),
        0x4a2 => Some(23),
        0x48e => Some(160),
        _ => None,
    };
    for (name, probe, vrm) in [
        ("B850 Pro RS", None, None),
        ("X870 Pro RS", Some(23.), None),
        ("B850M Riptide WiFi", Some(23.), None),
        ("X670E Pro RS", None, Some(51.)),
        ("B850M Steel Legend WiFi", Some(23.), None),
    ] {
        let values = am5(name).metrics(read);
        expect(&values, Kind::DramVolts, 1.28);
        expect(&values, Kind::MotherboardCelsius, 31.);
        assert_eq!(value(&values, Kind::Probe1Celsius), probe);
        assert_eq!(value(&values, Kind::VrmCelsius), vrm);
    }
    let values = am5("B850M Steel Legend WiFi").metrics(|r| match r {
        0x621 => Some(31),
        0x27 => Some(34),
        0x4a2 => panic!("already assigned"),
        _ => read(r),
    });
    expect(&values, Kind::Probe1Celsius, 34.);
}
