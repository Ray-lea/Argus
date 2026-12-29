use super::*;

fn mux(id: u16, mask: u8) -> u8 {
    let off = |pin: u8| u8::from(mask & (1u8 << pin) == 0);
    profile(id)
        .unwrap()
        .routed_pins(|reg| {
            Some(match (id, reg) {
                (0x8665, 0x2d) => off(1) << 4,
                (0x8665, 0x26) => (1 - off(4)) << 4,
                (0x8665, 0x27) => off(2) << 7,
                (0x8665, 0xd3) => off(3) << 3 | off(5) << 1,
                (0x8625, 0x27) => off(2) << 7 | (1 - off(4)) << 1,
                (0x8625, 0x29) => off(1) << 2,
                (0x8625, 0x25) => off(3) << 6,
                (0x8625, 0xd3) => off(5) << 1,
                _ => panic!("unexpected mux register {reg:#x} on {id:#x}"),
            })
        })
        .unwrap()
}

#[test]
fn alternate_tachometers_obey_all_pin_and_monitor_combinations() {
    for id in [0x8625, 0x8665] {
        for pins in (1..64).step_by(2) {
            let mut chip = profile(id).unwrap();
            chip.pins = mux(id, pins);
            assert_eq!(chip.pins, pins);
            for active in 0..64u8 {
                let expected = active & pins;
                let io = BankedIo::new(BANK, 0xe3, |r| {
                    Some(match r {
                        0x58 => 0x90,
                        0x13 => (active & 7) << 4,
                        // Set the usual fan 6 bit in the opposite state.
                        0x0c if pins & 0x18 != 0 => (active & 0x18) << 1 | ((!active & 0x20) >> 3),
                        0x0b if pins & 0x20 != 0 => (active & 0x20) >> 2,
                        0x50 | 0x2f => 0,
                        0x4c | 0x4d => panic!("ordinary fan 6 registers"),
                        _ => {
                            let r = u8::try_from(r).unwrap();
                            let idx = ALTERNATE_FANS
                                .iter()
                                .position(|&(l, h, _)| r == l || r == h)
                                .unwrap();
                            assert_ne!(expected & (1 << idx), 0);
                            if r == ALTERNATE_FANS[idx].0 { 0xa3 } else { 2 }
                        }
                    })
                });
                let result = chip.read(&io).unwrap();
                for (i, fan) in result.fans.iter().take(6).enumerate() {
                    assert_eq!(*fan, (expected & (1 << i) != 0).then_some(1000.));
                }
                assert_eq!(io.bank.get(), 0xe3);
                assert_eq!(*io.writes.borrow(), [0x83, 0xe3]);
            }
        }
    }
}

#[test]
fn missing_divisor_or_counter_never_redirects_the_sixth_input() {
    for fail in [0x58, 0x0b, 0x93, 0x94] {
        let mut chip = profile(0x8665).unwrap();
        chip.pins = 0x21;
        let io = BankedIo::new(BANK, 0xa0, |r| match r {
            r if r == fail => None,
            0x58 => Some(0x90),
            0x13 => Some(0x10),
            0x0b => Some(8),
            0x0d | 0x93 => Some(0xa3),
            0x18 | 0x94 => Some(2),
            0x50 | 0x2f => Some(0),
            _ => panic!("unexpected register {r:#x}"),
        });
        let result = chip.read(&io);
        if fail == 0x0b {
            let frame = result.unwrap();
            assert_eq!(frame.fans[0], Some(1000.));
            assert_eq!(frame.fans[5], None);
        } else {
            assert!(result.is_none());
        }
        assert_eq!(io.bank.get(), 0xa0);
    }
}

#[test]
fn tuf_b450m_returns_from_bank_two_to_sample_the_live_counters() {
    // LHM #614, reports 7825343 / 7826198. Bank 2 reads 7Fh at the
    // vendor and tachometer high-byte locations, yielding spurious RPM.
    use argus_core::hardware::BoardMetricKind as Kind;
    let mut chip = profile(0x8655).unwrap();
    chip.pins = 7;
    chip.wiring = Some(BoardWiring::Asus(asus_ite::Wiring::TufB450M));
    for saved in [0, 0x40] {
        let io = BankedIo::new(BANK, saved, |r| {
            Some(match r {
                0x58 => 0x90,
                0x13 => 0x76,
                0x50 => 0xff,
                0x0d => 0xb7,
                0x18 => 4,
                0x0e | 0x0f | 0x19 | 0x1a => 0xff,
                0x20 => 0x75,
                0x22 => 0xb7,
                0x23 => 0xb6,
                0x27 => 0x9a,
                0x2a => 0x28,
                0x2f => 0x9b,
                _ => panic!("unexpected register {r:#x}"),
            })
        });
        let data = chip.read(&io).unwrap();
        assert_eq!(io.bank.get(), saved);
        assert_eq!(data.headers[0], Some("CPU_FAN"));
        assert!(data.headers[1..3].iter().all(Option::is_none));
        assert!((543.0..=564.0).contains(&data.fans[0].unwrap()));
        assert_eq!(data.fans[1..3], [Some(0.); 2]);
        for (kind, expected) in [
            (Kind::VcoreVolts, 1.2753),
            (Kind::Plus12Volts, 11.9682),
            (Kind::Plus5Volts, 4.9595),
            (Kind::MotherboardCelsius, 40.),
        ] {
            let value = data.metrics.iter().find(|m| m.kind == kind).unwrap().value;
            assert!((value - expected).abs() < 0.0001);
        }
    }
}

#[test]
fn internal_supplies_follow_the_adc_and_leave_vbat_untouched() {
    for (id, step) in [(0x8625, 0.011f32), (0x8655, 0.0109), (0x8665, 0.0109)] {
        let mut chip = profile(id).unwrap();
        chip.pins = 1;
        for enabled in [0, 0x80] {
            let io = BankedIo::new(BANK, 0, |r| match r {
                0x58 => Some(0x90),
                0x13 => Some(0),
                0x50 => Some(enabled),
                0x27 if enabled != 0 => Some(150),
                0x2f => Some(151),
                _ => panic!("unexpected measurement {r:#x}"),
            });
            let frame = chip.read(&io).unwrap();
            assert_eq!(frame.metrics.len(), if enabled == 0 { 1 } else { 2 });
            assert!((frame.metrics.last().unwrap().value - 302. * step).abs() < 0.0001);
            assert!(frame.headers.iter().all(Option::is_none));
            assert!(io.writes.borrow().is_empty());
        }
    }
}
