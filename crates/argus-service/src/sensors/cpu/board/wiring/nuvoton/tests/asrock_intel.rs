use super::*;

#[test]
fn standalone_5585_uses_the_physical_pins_and_board_input_only() {
    for (board, cpu, last, sixth) in [
        ("B860I WiFi", "CPU_FAN", "AIO_PUMP", false),
        ("Z790M-ITX WiFi", "CPU_FAN1", "CHA_FAN2", false),
        ("B760M-ITX/D4 WiFi", "CPU_FAN1", "CHA_FAN2", false),
        ("B860M-H2", "CPU_FAN1", "AIO_PUMP", true),
    ] {
        let chip = profile(0xd42a, "ASRock", board);
        assert_eq!(chip.name, "NCT5585D");
        assert!(!chip.uses_latch());
        let frame = chip
            .read(&BankedIo::new(0x4e, 0, |reg| {
                Some(match reg {
                    0x804f => 0x5c,
                    0x4f => 0xa3,
                    0x4b0 | 0x4b2 | 0x4cc => 0x15,
                    0x4b1 | 0x4b3 | 0x4cd => 3,
                    0x4ba if sixth => 0x15,
                    0x4bb if sixth => 3,
                    0x480 | 0x481 | 0x484 => 125,
                    0x483 => 207,
                    0x491 => 30,
                    _ => panic!("unexpected register {reg:x} for {board}"),
                })
            }))
            .unwrap();
        expect(&frame.metrics, Kind::MotherboardCelsius, 30.);
        expect(&frame.metrics, Kind::VcoreVolts, 1.);
        expect(&frame.metrics, Kind::Plus5Volts, 5.);
        expect(&frame.metrics, Kind::Plus12Volts, 12.);
        assert_eq!(frame.headers[1], Some(cpu));
        assert_eq!(frame.headers[6], Some(last));
        assert_eq!(frame.fans[6], Some(2000.));
        assert_eq!(frame.fans[5].is_some(), sixth);
        assert!(frame.fans[2..5].iter().all(Option::is_none));
        assert!(profile(0xd423, "ASRock", board).wiring.is_none());
        assert!(profile(0xd42b, "ASRock", board).wiring.is_none());
    }
}

#[test]
fn pg_riptide_and_lightning_keep_their_own_fan_count_and_ddr5_wiring() {
    for (model, fourth) in [
        ("B760M PG Lightning", true),
        ("B760M PG Lightning WiFi", true),
        ("B760M PG Riptide", false),
        ("B760M PG Riptide WiFi", false),
    ] {
        for id in [0xd423, 0xd42a] {
            let wiring = profile(id, "ASRock", model).wiring.unwrap();
            assert_eq!(wiring.headers[5], fourth.then_some("CHA_FAN4"));
            assert_eq!(wiring.headers[6], Some("CHA_FAN3"));
            let readings = wiring.metrics(|reg| match reg {
                0x480 | 0x484 => Some(125),
                0x481 => Some(210),
                0x486 => panic!("VDD_CPU is not the DDR5 supply"),
                0x490 => Some(32),
                _ => None,
            });
            expect(&readings, Kind::VcoreVolts, 1.);
            expect(&readings, Kind::Plus12Volts, 12.);
            expect(&readings, Kind::Plus5Volts, 5.04);
            expect(&readings, Kind::MotherboardCelsius, 32.);
            assert_eq!(value(&readings, Kind::DramVolts), None);
        }
        assert!(profile(0xd42b, "ASRock", model).wiring.is_none());
    }
}

#[test]
fn same_layout_keeps_six_and_seven_channel_variants_separate() {
    for (id, seven) in [(0xd423, false), (0xd42a, true)] {
        let chip = profile(id, "ASRock", "B760 Pro RS");
        assert!(chip.uses_latch());
        let frame = chip
            .read(&BankedIo::new(0x4e, 0, |reg| match reg {
                0x804f => Some(0x5c),
                0x4f => Some(0xa3),
                0x4b0..=0x4bb => Some(0),
                0x4cc | 0x4cd => {
                    assert!(seven);
                    Some(0)
                }
                _ => None,
            }))
            .unwrap();
        assert_eq!(frame.fans[6].is_some(), seven);
        assert_eq!(frame.headers[6], seven.then_some("CHA_FAN5"));
        assert_eq!(frame.headers[5], Some("CHA_FAN4"));
    }
    assert!(profile(0xd423, "ASRock", "Z790 LiveMixer").wiring.is_none());
    assert!(profile(0xd42b, "ASRock", "B760 Pro RS").wiring.is_none());
    assert!(
        profile(0xd42a, "ASRock", "X570 Phantom Gaming 4")
            .wiring
            .is_none()
    );
}

#[test]
fn core_input_and_memory_depend_on_the_platform_and_d4_suffix() {
    for (name, vcore, dram) in [
        ("B860 Pro RS", Some(1.12), None),
        ("B860M Pro-A WiFi", Some(1.12), None),
        ("B860M-X", None, None),
        ("B760M Pro RS", Some(1.), None),
        ("B760M Pro RS/D4", Some(1.), Some(1.36)),
        ("Z790 PG Lightning", Some(1.), None),
        ("Z790 PG Lightning/D4", Some(1.), Some(1.36)),
    ] {
        let model = profile(0xd42a, "ASRock", name).wiring.unwrap();
        let values = model.metrics(|r| match r {
            0x480 if name.starts_with("B860") => panic!("CPU input is not Vcore"),
            0x480 => Some(125),
            0x48d => Some(140),
            0x486 if dram.is_none() => panic!("VDD_CPU is not DRAM"),
            0x486 => Some(170),
            _ => None,
        });
        assert_eq!(value(&values, Kind::VcoreVolts), vcore);
        assert_eq!(value(&values, Kind::DramVolts), dram);
    }
}

#[test]
fn z790i_routes_the_mos_sensor_and_thermistor_separately() {
    let model = profile(0xd42a, "ASRock", "Z790I Lightning WiFi")
        .wiring
        .unwrap();
    assert_eq!(model.headers[0], Some("MOS_FAN"));
    let values = model.metrics(|r| match r {
        0x490 => Some(36),
        0x491 => Some(55),
        0x493 => Some(27),
        _ => None,
    });
    expect(&values, Kind::MotherboardCelsius, 36.);
    expect(&values, Kind::VrmCelsius, 55.);
    expect(&values, Kind::Probe1Celsius, 27.);
    assert_eq!(value(&values, Kind::CpuSocketCelsius), None);
}
