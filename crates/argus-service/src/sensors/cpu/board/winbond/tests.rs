use super::super::tests::BankedIo;
use super::*;
use argus_core::hardware::BoardMetricKind as Kind;

fn model(id: u16, vendor: &str, name: &str) -> Profile {
    let mut p = profile(id).unwrap();
    p.resolve_pins(|r| {
        Some(match r {
            0x30 => 1,
            0x27 => 0x60,
            0x29 | 0x24 => 0,
            _ => panic!("unexpected config {r:x}"),
        })
    })
    .unwrap();
    assert!(p.configure(vendor, name));
    p
}

fn value(data: &Readings, kind: Kind) -> Option<f32> {
    data.metrics
        .iter()
        .find(|m| m.kind == kind)
        .map(|m| m.value)
}

fn sample(reg: u16) -> Option<u8> {
    Some(match reg {
        0x804f => 0x5c,
        0x4f => 0xa3,
        0x40 => 1,
        0x47 => 4,
        0x4b | 0x4c | 0x59 => 0,
        0x5d => 1,
        0x28 | 0x29 | 0x2a | 0x3f | 0x553 => 100,
        0x49 | 0x152 => 0,
        0x150 => 52,
        0x151 => 0x80,
        0x27 => 34,
        0x20 => 125,
        0x22 | 0x23 | 0x550 => 207,
        0x551 => 200,
        _ => return None,
    })
}

#[test]
fn the_five_three_bit_divisors_do_not_overlap() {
    // W836XX uses a 40-bit register image in this order. Exercise
    // all 8^5 settings, including unrelated bits set in the same bytes.
    for n in 0..(1u32 << 15) {
        let mut expected = [0; 5];
        let mut image = u64::MAX;
        for (i, bits) in [
            [36, 37, 5],
            [38, 39, 6],
            [30, 31, 7],
            [8, 9, 23],
            [10, 11, 15],
        ]
        .into_iter()
        .enumerate()
        {
            let shift = (n >> (3 * i)) & 7;
            expected[i] = shift as u8;
            for (j, bit) in bits.into_iter().enumerate() {
                if shift & (1 << j) == 0 {
                    image &= !(1u64 << bit);
                }
            }
        }
        let [_, _, _, div1, div2, smi, diode, vbat] = image.to_be_bytes();
        assert_eq!(divisors(div1, div2, vbat, diode, smi), expected);
    }
    for i in 0..8 {
        assert_eq!(rpm(125, i), Some(10800. / f32::from(1u8 << i)));
        assert_eq!(rpm(0, i), Some(0.));
        assert_eq!(rpm(255, i), Some(0.));
    }
    assert!(rpm(1, 0).is_none());
}

#[test]
fn gpio_flash_and_switch_pins_are_not_tachometers() {
    for id in [0x8850, 0x8860, 0xa02f, 0xb070, 0xa230, 0xa510, 0xb35f] {
        for mux in 0..4u8 {
            let mut p = profile(id).unwrap();
            assert!(p.resolve_pins(|_| Some(0xff)).is_none());
            p.resolve_pins(|r| {
                Some(match r {
                    0x30 => 1,
                    0x27 => ((mux & 1) << 6) | ((mux & 2) << 4),
                    0x29 => {
                        if mux & 1 == 0 {
                            2
                        } else {
                            0
                        }
                    }
                    0x24 => (!mux) & 2,
                    _ => panic!("unexpected pin register"),
                })
            })
            .unwrap();
            for switch in [0, 2, 4, 6] {
                let full = id != 0xa230;
                let four = full && mux & 1 != 0 && switch & 4 != 0;
                let five = full && mux & 2 != 0 && switch & 2 == 0;
                let io = BankedIo::new(0x4e, 3, |r| match r {
                    0x47 => Some(switch),
                    0x4b | 0x2a if !full => panic!("no third fan"),
                    0x4c | 0x3f if !four => panic!("no fourth fan"),
                    0x553 if !five => panic!("no fifth fan"),
                    0x59 if !four && !five => panic!("shared pins disabled"),
                    _ => sample(r),
                });
                let data = p.read(&io).unwrap();
                for (i, present) in [true, true, full, four, five].into_iter().enumerate() {
                    assert_eq!(data.fans[i], present.then_some(13500.));
                }
                assert_eq!(io.bank.get(), 3);
            }
        }
    }
    for id in [0x884f, 0x8870, 0xa010, 0xb360, 0x5200, 0xb470, 0xd802] {
        assert!(profile(id).is_none());
    }
}

#[test]
fn failures_and_disabled_hardware_always_restore_the_selected_bank() {
    let p = model(0xa510, "ASUS", "P6T");
    for (reg, raw) in [
        (0x804f, Some(0)),
        (0x4f, None),
        (0x40, Some(0)),
        (0x40, Some(0xff)),
        (0x5d, None),
        (0x553, None),
    ] {
        let io = BankedIo::new(0x4e, 0x82, |r| if r == reg { raw } else { sample(r) });
        assert!(p.read(&io).is_none());
        assert_eq!(io.bank.get(), 0x82);
        assert_eq!(io.writes.borrow().last(), Some(&0x82));
    }
    let mut p = profile(0xa020).unwrap();
    assert!(!p.configure("ASUSTeK COMPUTER INC.", "P5PE-VM"));
}

#[test]
fn motherboard_socket_and_atx_layouts_are_selected_by_both_chip_and_name() {
    for (id, vendor, name, five, m5, twelve, m12, cpu) in [
        (0xa510, "ASUS", "P6T", 0x24, 3., 0x21, 1. + 11.5 / 1.91, 1),
        (0xa511, "ASUS", "Rampage Extreme", 0x24, 3., 0x21, 7., 1),
        (0xa020, "ASUS", "P5B-E", 0x25, 3.2, 0x21, 6.6, 1),
        (0xa020, "ASUS", "P5E3", 0x25, 3., 0x21, 7., 1),
        (0xb071, "ASRock", "880GMH/USB3", 0x25, 3., 0x26, 6.6, 1),
        (
            0x8850,
            "ASRock",
            "ASRock AOD790GX/128M",
            0x25,
            3.,
            0x26,
            6.6,
            0,
        ),
        (0x8850, "ASRock", "AM2NF3-VSTA", 0x552, 3.2, 0x26, 6.6, 1),
        (
            0x8850,
            "MSI",
            "945P Neo2-F (MS-7176)",
            0x26,
            3.2,
            0x21,
            6.6,
            1,
        ),
    ] {
        let p = model(id, vendor, name);
        let io = BankedIo::new(0x4e, 3, |r| match r {
            r if r == five => Some(200),
            r if r == twelve => Some(220),
            0x24 if cpu == 0 => Some(201),
            _ => sample(r),
        });
        let data = p.read(&io).unwrap();
        assert_eq!(io.bank.get(), 3);
        assert_eq!(data.headers[cpu], Some("CPU_FAN"));
        if name == "P5B-E" {
            assert_eq!(data.headers[4], Some("CHA_FAN2"));
        }
        assert_eq!(value(&data, Kind::VcoreVolts), Some(1.));
        assert_eq!(value(&data, Kind::Plus5Volts), Some((1.6 * m5) as f32));
        assert_eq!(value(&data, Kind::Plus12Volts), Some((1.76 * m12) as f32));
        assert_eq!(
            value(&data, Kind::Plus3v3Volts),
            Some(if cpu == 0 { 3.216 } else { 3.312 })
        );
        assert_eq!(value(&data, Kind::MotherboardCelsius), Some(34.));
        assert_eq!(value(&data, Kind::CpuSocketCelsius), Some(52.5));
    }
    for (id, vendor, name) in [
        (0x8850, "MSI", "MS-7176"),
        (0xa510, "MSI", "P6T"),
        (0xb350, "ASUS", "P6T"),
        (0xa510, "ASUS", "P6T SE"),
    ] {
        assert!(model(id, vendor, name).wiring.is_none());
    }
}

#[test]
fn peci_shutdown_and_vbat_enable_bits_gate_only_their_inputs() {
    let p = model(0xa510, "ASUS", "P6X58D-E");
    for (source, shutdown) in [(4, 0), (0, 1), (0xff, 0)] {
        let io = BankedIo::new(0x4e, 5, |r| match r {
            0x49 => Some(source),
            0x152 => Some(shutdown),
            0x5d => Some(0),
            0x150 | 0x151 | 0x551 => panic!("unavailable channel"),
            _ => sample(r),
        });
        let data = p.read(&io).unwrap();
        assert_eq!(value(&data, Kind::CpuSocketCelsius), None);
        assert_eq!(value(&data, Kind::BatteryVolts), None);
        assert_eq!(value(&data, Kind::MotherboardCelsius), Some(34.));
    }
    let p = model(0xa230, "ASUS", "P6T");
    let data = p
        .read(&BankedIo::new(0x4e, 0, |r| match r {
            0x23 => Some(150),
            0x551 => Some(90),
            0x20 | 0x22 | 0x550 => panic!("different divider"),
            _ => sample(r),
        }))
        .unwrap();
    assert_eq!(value(&data, Kind::Plus5Volts), Some(5.136));
    assert_eq!(value(&data, Kind::BatteryVolts), Some(3.06));
    assert_eq!(value(&data, Kind::Plus3v3Volts), None);
}
