use super::*;
use argus_core::hardware::BoardProbeFailure;

fn steel_legend() -> Ec {
    // X670E Steel Legend: values and source order from nct6687d #193.
    // Reconstruct the high bytes visible to Linux, with no assumed low bits.
    let mut io = Ec::new(0x1632);
    io.data[0x1a0..=0x1af].copy_from_slice(&[
        10, 8, 9, 0x46, 0xe6, 0xe7, 0xe8, 0xe9, 0xeb, 0xec, 0xed, 0x60, 0x61, 0x62, 0x63, 0x64,
    ]);
    io.data[0x100..=0x107].copy_from_slice(&[28, 128, 35, 0, 33, 128, 45, 0]);
    for (i, v) in [59, 60, 62, 103, 76, 70, 87, 198, 214, 214, 113, 202]
        .into_iter()
        .enumerate()
    {
        io.data[0x108 + i * 2] = v;
    }
    for (i, rpm) in [2414u16, 2222, 1954, 1869, 1470, 1343]
        .into_iter()
        .enumerate()
    {
        io.data[0x1c0 + i] = 0x81;
        io.data[0x140 + 2 * i..=0x141 + 2 * i].copy_from_slice(&rpm.to_be_bytes());
    }
    io
}

#[test]
fn x670e_high_bytes_use_asrock_dividers_and_only_confirmed_headers() {
    let io = steel_legend();
    let chip = io.probe(0xd441, "ASRock", " X670E STEEL LEGEND ");
    let frame = chip.read(&io).unwrap();
    check(
        &frame.metrics,
        [
            Some(11.904),
            Some(4.8192),
            Some(3.168),
            Some(3.424),
            Some(3.232),
            Some(35.),
            None,
            None,
        ],
    );
    assert_eq!(value(&frame.metrics, Kind::VcoreVolts), Some(0.944));
    assert_eq!(value(&frame.metrics, Kind::SocVolts), Some(1.216));
    assert_eq!(value(&frame.metrics, Kind::DramVolts), Some(1.392));
    assert_eq!(value(&frame.metrics, Kind::AvsbVolts), Some(3.424));
    assert_eq!(
        frame.headers[..6],
        [
            Some("CPU_FAN1"),
            Some("CPU_FAN2"),
            Some("CHA_FAN4"),
            Some("CHA_FAN1"),
            None,
            None
        ]
    );
    assert_eq!(
        frame.fans[..6],
        [2414., 2222., 1954., 1869., 1470., 1343.].map(Some)
    );
    // None of the external voltage low bytes is needed by this layout.
    assert!(!io.reads.borrow().contains(&0x10b));
}

#[test]
fn asrock_dedicated_customer_ids_require_the_exact_family_chip_and_model() {
    for (customer, product) in [(0x1632, "X670E Steel Legend"), (0x162c, "W790 WS R2.0")] {
        let mut io = steel_legend();
        io.customer = customer;
        let profile = io.probe(0xd441, "ASRock Inc.", product);
        assert!(profile.has_wiring());
        if customer == 0x162c {
            let frame = profile.read(&io).unwrap();
            assert_eq!(
                frame.headers[..5],
                [
                    Some("CPU_FAN1"),
                    Some("CHA_FAN1"),
                    Some("CPU_FAN2"),
                    Some("CHA_FAN3"),
                    Some("CHA_FAN2")
                ]
            );
            assert_eq!(value(&frame.metrics, Kind::VcoreVolts), None);
            assert_eq!(value(&frame.metrics, Kind::VrmCelsius), Some(33.5));
        }
        for (chip, vendor, model) in [
            (0xd441, "MSI", product),
            (0xd441, "ASRock", "B850 Steel Legend WiFi"),
            (0xd592, "ASRock", product),
            (0xc732, "ASRock", product),
        ] {
            io.reads.borrow_mut().clear();
            let error = nct668x::probe(chip, &io, || Some((vendor.into(), model.into())))
                .err()
                .unwrap();
            assert_eq!(error.failure, Some(BoardProbeFailure::Firmware));
            assert_eq!(error.customer, Some(customer));
            assert_eq!(*io.reads.borrow(), [0x602, 0x603]);
        }
    }
}

#[test]
fn b850i_and_b850_use_different_probes_and_headers() {
    let mut io = steel_legend();
    io.customer = 0x164a;
    for (model, probe, pump, chassis) in [
        ("B850I Lightning WiFi", 33.5, 1, 3),
        ("B850 Steel Legend WiFi", 28.5, 2, 5),
    ] {
        let frame = io.probe(0xd441, "ASRock", model).read(&io).unwrap();
        assert_eq!(frame.headers[pump], Some("AIO_PUMP"));
        assert_eq!(frame.headers[chassis], Some("CHA_FAN1"));
        assert_eq!(value(&frame.metrics, Kind::Probe1Celsius), Some(probe));
        assert_eq!(value(&frame.metrics, Kind::Plus12Volts), Some(11.904));
        assert_eq!(value(&frame.metrics, Kind::DramVolts), Some(1.392));
    }
}

#[test]
fn intel_rails_require_the_expected_vcc_and_external_input_type() {
    let mut io = steel_legend();
    io.customer = 0x163d;
    io.data[0x1a3] = 11;
    io.data[0x10c] = 63;
    io.data[0x10e] = 62;
    let profile = io.probe(0xd441, "ASRock", "Z890 Steel Legend WiFi");
    let frame = profile.read(&io).unwrap();
    assert_eq!(value(&frame.metrics, Kind::Plus5Volts), Some(5.06016));
    assert_eq!(value(&frame.metrics, Kind::Plus12Volts), Some(11.904));
    assert_eq!(value(&frame.metrics, Kind::Probe1Celsius), Some(45.));
    assert_eq!(value(&frame.metrics, Kind::VrmCelsius), Some(33.5));
    assert_eq!(frame.headers[1], Some("CHA_FAN3"));
    assert_eq!(frame.headers[7], Some("AIO_PUMP"));
    io.data[0x1a6] = 2;
    io.reads.borrow_mut().clear();
    let frame = profile.read(&io).unwrap();
    assert_eq!(value(&frame.metrics, Kind::Plus5Volts), None);
    assert!(!io.reads.borrow().contains(&0x10c));
    assert_eq!(value(&frame.metrics, Kind::Plus12Volts), Some(11.904));
    io.data[0x1ab] = 0xff;
    io.reads.borrow_mut().clear();
    let frame = profile.read(&io).unwrap();
    assert_eq!(value(&frame.metrics, Kind::Plus12Volts), None);
    assert_eq!(value(&frame.metrics, Kind::VcoreVolts), None);
    assert!(!io.reads.borrow().contains(&0x10e));
    assert_eq!(value(&frame.metrics, Kind::MotherboardCelsius), Some(35.));
    assert_eq!(frame.fans[4], Some(1470.));
}

#[test]
fn asrock_slots_are_bounded_and_never_shared() {
    for json in [
        r#"{"v5":5,"v12":6}"#,
        r#"{"vcc":11,"vcore":11}"#,
        r#"{"vcc":11,"v5":32}"#,
        r#"{"vcc":11,"vrm":2,"probes":[2]}"#,
        r#"{"vcc":11,"probes":[6,7,8,9]}"#,
    ] {
        let map: super::super::asrock::Inputs = serde_json::from_str(json).unwrap();
        assert!(!map.valid(Wiring::Asrock));
    }
}

#[test]
fn b550_taichi_uses_the_first_thermistor_and_seven_6683_tachometers() {
    let name = "B550 Taichi";
    let mut io = steel_legend();
    io.customer = 0x0e2c;
    io.data[0x1a0] = 0x82;
    io.data[0x1c6] = 0x81;
    io.data[0x14c..=0x14d].copy_from_slice(&900u16.to_be_bytes());
    let chip = io.probe(0xc732, "ASRock", name);
    let frame = chip.read(&io).unwrap();
    assert_eq!(value(&frame.metrics, Kind::MotherboardCelsius), Some(28.5));
    assert_eq!(frame.metrics.len(), 1);
    assert_eq!(
        frame.headers[..7],
        [
            "CPU_FAN1", "CHA_FAN3", "CPU_FAN2", "CHA_FAN1", "CHA_FAN2", "CHA_FAN4", "CHA_FAN5"
        ]
        .map(Some)
    );
    assert_eq!(frame.fans[6], Some(900.));
    assert!(!io.reads.borrow().contains(&0x10a));
    io.data[0x1a0] = 0x60;
    assert!(chip.read(&io).unwrap().metrics.is_empty());
    assert!(Wiring::lookup(0xc732, 0x020d, "ASRock", name).is_none());
    assert!(Wiring::lookup(0xc732, 0x0e2c, "ASRock", "B550 Taichi Razer Edition").is_none());
}

#[test]
fn z590_taichi_requires_the_reported_ec_and_uses_slot_ten_for_dram_only_on_this_model() {
    let mut io = steel_legend();
    io.customer = 0x1621;
    let name = "Z590 Taichi";
    let frame = io.probe(0xd441, "ASRock", name).read(&io).unwrap();
    assert_eq!(
        frame.headers[..6],
        [
            "CPU_FAN1", "CHA_FAN3", "CPU_FAN2", "CHA_FAN1", "CHA_FAN2", "MOS_FAN1"
        ]
        .map(Some)
    );
    assert_eq!(frame.headers[6], None);
    assert_eq!(value(&frame.metrics, Kind::VcoreVolts), Some(0.944));
    assert_eq!(value(&frame.metrics, Kind::DramVolts), Some(1.392));
    assert_eq!(value(&frame.metrics, Kind::VrmCelsius), Some(33.5));
    assert_eq!(value(&frame.metrics, Kind::Plus3v3Volts), None);
    let other = io.probe(0xd441, "ASRock", "Z690 Taichi").read(&io).unwrap();
    assert_eq!(value(&other.metrics, Kind::DramVolts), None);
    assert!(Wiring::lookup(0xd441, 0x164a, "ASRock", name).is_none());
    assert!(Wiring::lookup(0xc732, 0x1621, "ASRock", name).is_none());
}

#[test]
fn taichi_ec_reads_only_its_side_of_the_board() {
    let mut io = steel_legend();
    io.customer = 0x1631;
    for name in [
        "X670E Taichi",
        "X670E Taichi Carrara",
        "B650E Taichi",
        "B650E Taichi Lite",
    ] {
        io.reads.borrow_mut().clear();
        let frame = io.probe(0xd441, "ASRock", name).read(&io).unwrap();
        assert_eq!(
            frame.headers[0..3],
            [Some("CHA_FAN4"), Some("CHA_FAN5"), Some("CHA_FAN6")]
        );
        assert_eq!(frame.headers[3].is_some(), !name.ends_with("Lite"));
        assert_eq!(frame.metrics.len(), 1);
        assert_eq!(value(&frame.metrics, Kind::VrmCelsius), Some(33.5));
        assert!(!io.reads.borrow().contains(&0x10a));
    }
    io.customer = 0x1621;
    for name in ["Z690 Taichi", "Z790 Taichi", "Z790 Taichi Lite"] {
        let frame = io.probe(0xd441, "ASRock", name).read(&io).unwrap();
        // Equal resistors and divisor 2000 give a net 16 mV per step.
        assert_eq!(value(&frame.metrics, Kind::VcoreVolts), Some(0.944));
        assert_eq!(value(&frame.metrics, Kind::Plus5Volts), Some(4.8192));
        assert_eq!(value(&frame.metrics, Kind::Plus12Volts), Some(11.904));
        assert_eq!(value(&frame.metrics, Kind::Plus3v3Volts), None);
        assert_eq!(frame.headers[5].is_some(), !name.ends_with("Lite"));
        if name == "Z690 Taichi" {
            assert_eq!(
                frame.headers[..5],
                ["CPU_FAN1", "CHA_FAN1", "CPU_FAN2", "VRM_FAN1", "CPU_FAN3"].map(Some)
            );
            assert_eq!(value(&frame.metrics, Kind::MotherboardCelsius), Some(35.));
            assert_eq!(value(&frame.metrics, Kind::VrmCelsius), Some(33.5));
        } else {
            assert_eq!(frame.headers[1], Some("CHA_FAN4"));
        }
    }
    let frame = io
        .probe(0xd441, "ASRock", "X870E Taichi")
        .read(&io)
        .unwrap();
    assert_eq!(value(&frame.metrics, Kind::DramVolts), Some(1.12));
    assert_eq!(value(&frame.metrics, Kind::VcoreVolts), None);
    assert_eq!(value(&frame.metrics, Kind::Plus5Volts), None);
}
