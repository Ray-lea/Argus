use super::*;
use crate::sensors::cpu::board::{
    ite::{BANK, profile},
    tests::BankedIo,
};
use argus_core::hardware::BoardMetricKind as Kind;

#[test]
fn device_revision_selects_the_width_without_touching_the_mode() {
    for (id, first_word) in [(0x8705, 3), (0x8712, 8)] {
        for r in 0..=255 {
            let expected = if r == 0xff {
                None
            } else if r & 15 < first_word {
                Some(Counter::Divided)
            } else {
                Some(Counter::Configurable)
            };
            assert!(revision_mode(id, r) == expected);
        }
    }
    for divisor in 0..=255 {
        for (channel, shift) in [
            (0, divisor & 7),
            (1, (divisor >> 3) & 7),
            (2, if divisor & 64 == 0 { 1 } else { 3 }),
        ] {
            assert_eq!(
                divided_rpm(channel, 125, divisor),
                Some(10800. / f32::from(1u8 << shift))
            );
            assert_eq!(divided_rpm(channel, 0, divisor), None);
            assert_eq!(divided_rpm(channel, 0xff, divisor), Some(0.));
        }
    }
    assert_eq!(divided_rpm(0, 1, 0), None);
}

#[test]
fn byte_counters_do_not_touch_the_word_registers() {
    let mut p = profile(0x8712).unwrap();
    p.inputs = Inputs::It87(Counter::Divided);
    p.registers = &FANS[..3];
    p.pins = 7;
    let io = BankedIo::new(BANK, 0, |r| {
        Some(match r {
            0x58 => 0x90,
            0x13 => 0x70,
            0x0b => 0x53,
            0x0d..=0x0f => 125,
            _ => panic!("unexpected read {r:#x}"),
        })
    });
    let data = p.read(&io).unwrap();
    assert_eq!(data.fans[..3], [Some(1350.), Some(2700.), Some(1350.)]);
    assert!(io.writes.borrow().is_empty());
}

#[test]
fn gpios_and_firmware_each_gate_their_own_fans() {
    for id in [0x8718, 0x8720, 0x8721] {
        for bits in 0u8..16 {
            let p = routes(id, |r| {
                Some(match r {
                    0x27 => (bits & 1) << 7,
                    0x29 => (bits & 2) << 1,
                    0x26 => ((bits & 4) << 2) | ((bits & 8) << 2),
                    _ => panic!("unexpected GPIO"),
                })
            })
            .unwrap();
            assert_eq!(p & 2 != 0, bits & 2 == 0);
            assert_eq!(p & 4 != 0, bits & 1 == 0);
            assert_eq!(p & 8 != 0, (bits & 8 != 0) ^ (id == 0x8718));
            assert_eq!(p & 16 != 0, (bits & 4 != 0) ^ (id == 0x8718));
        }
    }
    assert_eq!(
        routes(0x8783, |r| match r {
            0x27 => Some(0x80),
            0x2c => Some(4),
            _ => None,
        }),
        Some(5)
    );
    assert_eq!(
        routes(0x8785, |r| match r {
            0x27 => Some(0),
            0x28 => Some(4),
            _ => None,
        }),
        Some(5)
    );
    let mut p = profile(0x8716).unwrap();
    p.pins = 31;
    for main in 0..8u8 {
        for ctl in 0..64u8 {
            let io = BankedIo::new(BANK, 0, |r| {
                Some(match r {
                    0x58 => 0x90,
                    0x13 => main << 4,
                    0x0c => ctl,
                    0x0d..=0x0f | 0x80 | 0x82 => 0xa3,
                    0x18..=0x1a | 0x81 | 0x83 => 2,
                    _ => panic!("unexpected register {r:x}"),
                })
            });
            let data = p.read(&io).unwrap();
            for (i, fan) in data.fans[..5].iter().enumerate() {
                let enabled = if i < 3 {
                    ctl & main & (1 << i) != 0
                } else {
                    ctl & (1 << (i + 1)) != 0
                };
                assert_eq!(*fan, enabled.then_some(1000.));
            }
            assert!(io.writes.borrow().is_empty());
        }
    }
}

fn wired(id: u16, vendor: &str, model: &str) -> Profile {
    let mut p = profile(id).unwrap();
    p.pins = 31;
    p.wiring = Some(BoardWiring::It87(
        Wiring::lookup(id, vendor, model).unwrap(),
    ));
    p
}

#[test]
fn voltage_and_temperature_pins_distinguish_the_boards() {
    for (id, vendor, name, five, raw5, twelve, raw12, v5, v12) in [
        (
            0x8716,
            "ASUS",
            "M2N-SLI DELUXE",
            0x23,
            187,
            0x24,
            188,
            5.02656,
            12.032,
        ),
        (
            0x8712, "ASUS", "M3A78-CM", 0x25, 98, 0x24, 197, 5.0176, 11.9776,
        ),
        (
            0x8720,
            "ASRock",
            "P55 Deluxe",
            0x25,
            187,
            0x24,
            188,
            5.02656,
            12.032,
        ),
        (
            0x8721, "ASUS", "M5A97", 0x21, 234, 0x20, 233, 5.031, 11.9995,
        ),
        (
            0x8721,
            "ASUS",
            "M5A97 PRO",
            0x21,
            234,
            0x20,
            233,
            5.031,
            11.9995,
        ),
    ] {
        let p = wired(id, vendor, name);
        let io = BankedIo::new(BANK, 0, |reg| match reg {
            0x58 => Some(0x90),
            0x50 => Some(0xff),
            0x51 => Some(0x10),
            0x2a => Some(33),
            0x13 => Some(0x70),
            0x0c => Some(0x37),
            0x0f | 0x1a | 0x80..=0x83 if name == "P55 Deluxe" => panic!("multiplexed tach"),
            0x0d..=0x0f | 0x18..=0x1a | 0x80..=0x83 => Some(255),
            r if r == five => Some(raw5),
            r if r == twelve => Some(raw12),
            _ => None,
        });
        let data = p.read(&io).unwrap();
        for (kind, expected) in [
            (Kind::Plus5Volts, v5),
            (Kind::Plus12Volts, v12),
            (Kind::MotherboardCelsius, 33.),
        ] {
            let value = data.metrics.iter().find(|m| m.kind == kind).unwrap().value;
            assert!((value - expected).abs() < 0.0001, "{name} {kind:?} {value}");
        }
        assert_eq!(data.headers[0], Some("CPU_FAN"));
        if name == "M5A97" {
            assert_eq!(data.headers[4], Some("PWR_FAN"));
        }
    }
    assert!(Wiring::lookup(0x8716, "ASUS", "M5A97").is_none());
    assert!(Wiring::lookup(0x8720, "ASUS", "P55 Deluxe").is_none());
}

#[test]
fn digital_temperature_and_disabled_adc_inputs_are_omitted() {
    let p = wired(0x8721, "ASUS", "M5A97");
    let io = BankedIo::new(BANK, 0, |r| {
        Some(match r {
            0x58 => 0x90,
            0x13 | 0x0c => 0,
            0x50 => 0x80,
            0x27 => 140,
            0x51 => 0x90,
            _ => panic!("inactive input {r:x}"),
        })
    });
    let data = p.read(&io).unwrap();
    assert_eq!(data.metrics.len(), 1);
    assert_eq!(data.metrics[0].kind, Kind::Standby3v3Volts);
    assert_eq!(data.metrics[0].value, 3.36);
    let p = profile(0x8606).unwrap();
    let io = BankedIo::new(BANK, 0, |r| {
        Some(match r {
            0x58 => 0x90,
            0x13 | 0x50 => 0,
            0x2f => 135,
            _ => panic!("unwired or writable input {r:x}"),
        })
    });
    assert_eq!(p.read(&io).unwrap().metrics[0].kind, Kind::AvccVolts);
}
