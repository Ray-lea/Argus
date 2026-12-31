use super::*;

fn board_io(customer: u16) -> Ec {
    let mut io = Ec::new(customer);
    for index in [0, 1, 2, 3, 6, 7, 10, 14, 15] {
        io.data[0x1c0 + index] = 0x81;
        let byte = 0x140 + 2 * index;
        io.data[byte..byte + 2].copy_from_slice(&(1000 + index as u16).to_be_bytes());
    }
    for (slot, source, raw) in [
        (1, 2, 0x3080u16),
        (2, 9, 0x3300),
        (3, 0x31, 0x3500),
        (4, 10, 0x2680),
        (16, 0x66, 1000 << 4),
        (17, 0x67, 1008 << 4),
        (18, 0x68, 1100 << 4),
        (19, 0x69, 650 << 4),
        (20, 0x6a, 1320 << 4),
        (24, 0x60, 3300 << 4),
    ] {
        io.data[0x1a0 + slot] = source;
        let byte = 0x100 + 2 * slot;
        io.data[byte..byte + 2].copy_from_slice(&raw.to_be_bytes());
    }
    io
}

#[test]
fn x670_keeps_soc_and_socket_separate_and_traces_the_last_system_header() {
    for product in [
        "PRO X670-P WIFI (MS-7D67)",
        "MAG X670E TOMAHAWK WIFI (MS-7E12)",
    ] {
        for (customer, first, last) in [(0x0201, 2, 7), (0x020d, 15, 10)] {
            let io = board_io(customer);
            let data = io.probe(0xd592, MSI_NAME, product).read(&io).unwrap();
            assert_eq!(value(&data.metrics, Kind::VcoreVolts), Some(1.32));
            assert_eq!(value(&data.metrics, Kind::SocVolts), Some(1.1));
            assert_eq!(value(&data.metrics, Kind::DramVolts), None);
            assert_eq!(value(&data.metrics, Kind::CpuSocketCelsius), Some(38.5));
            assert_eq!(value(&data.metrics, Kind::MotherboardCelsius), Some(48.5));
            assert_eq!(value(&data.metrics, Kind::VrmCelsius), Some(51.));
            assert_eq!(data.headers[first], Some("SYS_FAN1"));
            assert_eq!(data.headers[last], Some("SYS_FAN6"));
            assert_eq!(data.fans[last], Some(1000. + last as f32));
        }
    }
}

#[test]
fn ddr4_boards_use_the_documented_divider_and_require_the_expected_pin() {
    for product in ["MAG B460M BAZOOKA (MS-7C83)", "PRO Z690-A DDR4 (MS-7D25)"] {
        let mut io = board_io(0x0201);
        io.data[0x128..0x12a].copy_from_slice(&(675u16 << 4).to_be_bytes());
        let profile = io.probe(0xd592, MSI_NAME, product);
        let data = profile.read(&io).unwrap();
        assert_eq!(value(&data.metrics, Kind::VcoreVolts), Some(1.1));
        assert_eq!(value(&data.metrics, Kind::DramVolts), Some(1.35));
        assert_eq!(value(&data.metrics, Kind::SocVolts), None);
        io.data[0x1b4] = 0x68;
        assert_eq!(
            value(&profile.read(&io).unwrap().metrics, Kind::DramVolts),
            None
        );
    }
}

#[test]
fn an_unconfirmed_divider_is_skipped_even_for_a_plausible_reading() {
    for product in ["MAG Z590 TORPEDO (MS-7D08)", "B560M BOMBER (MS-7D20)"] {
        let io = board_io(0x0201);
        let data = io.probe(0xd592, MSI_NAME, product).read(&io).unwrap();
        assert_eq!(value(&data.metrics, Kind::Plus12Volts), Some(12.));
        assert_eq!(value(&data.metrics, Kind::Plus5Volts), None);
        assert!(!io.reads.borrow().contains(&0x122));
        assert_eq!(data.headers[0], Some("CPU_FAN1"));
    }
    let io = board_io(0x0201);
    let data = io
        .probe(0xd592, MSI_NAME, "H510M PRO (MS-7D22)")
        .read(&io)
        .unwrap();
    assert_eq!(data.headers[0], Some("CPU_FAN1"));
    assert!(data.headers[1..].iter().all(Option::is_none));
    assert_eq!(data.fans[1], Some(1001.));
    assert!(Wiring::lookup(0xd592, 0x0201, "MSI", "B550 GAMING GEN3 (MS-7B86)").is_none());
}
