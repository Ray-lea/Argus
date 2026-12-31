use super::*;

#[test]
fn early_standby_pair_is_used_only_when_configured_for_that_board() {
    let mut io = b650e_report();
    io.data[0x132..=0x135].copy_from_slice(&[0xd0, 0x80, 0xce, 0]);
    for product in [
        "MAG B850 TOMAHAWK MAX WIFI (MS-7E62)",
        "PRO B850M-P WIFI (MS-7E71)",
        "PRO B850-S WIFI6E (MS-7E80)",
    ] {
        let chip = io.probe(0xd592, MSI_NAME, product);
        io.reads.borrow_mut().clear();
        let frame = chip.read(&io).unwrap();
        assert_eq!(value(&frame.metrics, Kind::Standby3v3Volts), Some(3.336));
        assert_eq!(value(&frame.metrics, Kind::AvsbVolts), Some(3.296));
        assert_eq!(value(&frame.metrics, Kind::VddioVolts), Some(1.128));
        assert!(!io.reads.borrow().contains(&0x136));
        assert!(!io.reads.borrow().contains(&0x138));
    }
    io.data[0x1b9] = 0;
    io.data[0x1ba] = 0xff;
    let b850 = io.probe(0xd592, MSI_NAME, "MAG B850 TOMAHAWK MAX WIFI (MS-7E62)");
    let frame = b850.read(&io).unwrap();
    assert_eq!(value(&frame.metrics, Kind::Standby3v3Volts), Some(3.324));
    assert_eq!(value(&frame.metrics, Kind::AvsbVolts), Some(3.324));
    assert_eq!(
        frame
            .metrics
            .iter()
            .filter(|m| m.kind == Kind::AvsbVolts)
            .count(),
        1
    );
}

#[test]
fn assigned_inputs_select_which_temperature_and_divider_belong_to_the_slot() {
    let mut io = b650e_report();
    let dual = io.probe(0xd592, MSI_NAME, "MEG X870E ACE MAX (MS-7E85)");
    let intel = io.probe(0xd592, MSI_NAME, "MEG Z890 ACE (MS-7E22)");
    let common = io.probe(0xd592, MSI_NAME, "PRO X870-P WIFI (MS-7E47)");
    io.data[0x1a4..=0x1a6].copy_from_slice(&[0x8c, 0xb9, 0x8b]);
    io.data[0x108..=0x10d].copy_from_slice(&[28, 128, 54, 0, 32, 0]);
    io.data[0x128..=0x129].copy_from_slice(&[0x31, 0x80]);
    let values = dual.read(&io).unwrap().metrics;
    assert_eq!(value(&values, Kind::Probe1Celsius), Some(32.));
    assert_eq!(value(&values, Kind::Probe2Celsius), Some(28.5));
    assert_eq!(value(&values, Kind::CpuSocketCelsius), None);
    assert_eq!(value(&values, Kind::ChipsetBCelsius), Some(54.));
    assert_eq!(value(&values, Kind::VcoreVolts), Some(0.792));
    assert_eq!(value(&values, Kind::DramVolts), Some(1.128));
    let values = intel.read(&io).unwrap().metrics;
    assert_eq!(value(&values, Kind::ChipsetBCelsius), None);
    assert_eq!(value(&values, Kind::CpuSocketCelsius), None);
    assert_eq!(value(&values, Kind::VcoreVolts), Some(1.024));
    assert_eq!(value(&values, Kind::DramVolts), Some(1.584));
    io.data[0x1a4] = 0x0a;
    assert_eq!(
        value(&intel.read(&io).unwrap().metrics, Kind::CpuSocketCelsius),
        Some(28.5)
    );
    io.data[0x1b4] = 0x6b;
    io.data[0x1a5] = 0xb8;
    io.reads.borrow_mut().clear();
    let values = dual.read(&io).unwrap().metrics;
    assert_eq!(value(&values, Kind::VcoreVolts), None);
    assert_eq!(value(&values, Kind::ChipsetBCelsius), None);
    assert_eq!(value(&values, Kind::Probe2Celsius), None);
    assert!(
        io.reads
            .borrow()
            .iter()
            .all(|reg| !matches!(reg, 0x128 | 0x10a | 0x108))
    );
    let values = common.read(&io).unwrap().metrics;
    for kind in [
        Kind::VcoreVolts,
        Kind::DramVolts,
        Kind::CpuSocketCelsius,
        Kind::Probe1Celsius,
    ] {
        assert_eq!(value(&values, kind), None);
    }
}
