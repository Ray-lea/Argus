use super::*;
use crate::sensors::cpu::board::{nct67xx::profile, tests::BankedIo};
use std::cell::RefCell;

fn value(values: &[BoardMetric], kind: Kind) -> Option<f32> {
    values.iter().find(|m| m.kind == kind).map(|m| m.value)
}

#[test]
fn internal_dividers_follow_the_chip_and_battery_enable_bit() {
    for (id, regs, analog) in [
        (0xb470, [0x23, 0x550, 0x551, 0x5d, 0x22], Kind::AvccVolts),
        (0xc333, [0x23, 0x550, 0x551, 0x5d, 0x22], Kind::AvccVolts),
        (0xc452, [0x303, 0x307, 0x308, 0x318, 0x302], Kind::AvccVolts),
        (0xd423, [0x483, 0x487, 0x488, 0x5d, 0x482], Kind::AvsbVolts),
        (0xd42b, [0x483, 0x487, 0x488, 0x5d, 0x482], Kind::AvsbVolts),
        (0xd802, [0x483, 0x487, 0x488, 0x5d, 0x482], Kind::AvsbVolts),
    ] {
        let chip = profile(id).unwrap();
        let [main, standby, battery, enable, aux] = regs;
        for control in [None, Some(0), Some(0x80), Some(0xff), Some(0x81)] {
            let active = control == Some(0x81);
            let readings = read(&chip, |reg| match reg {
                r if r == main => Some(205),
                r if r == standby => Some(209),
                r if r == enable => control,
                r if r == battery && active => Some(190),
                r if r == aux => Some(207),
                0xc29 if id >= 0xd423 => Some(0),
                _ => panic!("unexpected input {reg:#x} on {id:#x}"),
            });
            assert_eq!(value(&readings, Kind::Plus3v3Volts), Some(3.28));
            assert_eq!(value(&readings, Kind::Standby3v3Volts), Some(3.344));
            assert_eq!(value(&readings, Kind::BatteryVolts), active.then_some(3.04));
            assert_eq!(value(&readings, analog), Some(3.312));
            assert_eq!(readings.len(), 3 + usize::from(active));
        }
    }
}

#[test]
fn the_chipset_needs_its_own_digital_temperature_source() {
    for (id, src, expected) in [
        (0xd802, 18, false),
        (0xd802, 20, false),
        (0xd802, 0x93, true),
        (0xd806, 0x93, false),
        (0xd806, 19, true),
        (0xc911, 19, true),
        (0xd352, 0xff, false),
    ] {
        for (direct, alternate, degrees) in [
            (Some(49), Some(54), Some(49.)),
            (Some(0xff), Some(54), Some(54.)),
            (None, Some(0), None),
            (Some(0x80), Some(126), None),
        ] {
            let readings = read(&profile(id).unwrap(), |reg| match reg {
                0xc29 => Some(src),
                0x676 if expected => direct,
                0x401 if expected && direct != Some(49) => alternate,
                0x482 | 0x483 | 0x487 | 0x5d => Some(0xff),
                _ => panic!("unexpected register {reg:#x}"),
            });
            assert_eq!(
                value(&readings, Kind::ChipsetCelsius),
                degrees.filter(|_| expected)
            );
        }
    }
}

#[test]
fn an_unlisted_board_reads_no_external_voltages_and_restores_the_bank() {
    let chip = profile(0xd451).unwrap();
    let reads = RefCell::new(Vec::new());
    let io = BankedIo::new(0x4e, 0x88, |r| {
        reads.borrow_mut().push(r);
        match r {
            0x804f => Some(0x5c),
            0x4f => Some(0xa3),
            0x4b0..=0x4bb | 0x4cc..=0x4cd => Some(0xff),
            0x483 => Some(210),
            0x487 => None,
            0x5d => Some(1),
            0x488 => Some(0xff),
            0xc29 => Some(0),
            _ => panic!("unexpected register {r:#x}"),
        }
    });
    let frame = chip.read(&io).unwrap();
    assert_eq!(io.bank.get(), 0x88);
    assert_eq!(frame.metrics.len(), 1);
    assert_eq!(value(&frame.metrics, Kind::Plus3v3Volts), Some(3.36));
    assert!(frame.headers.iter().all(Option::is_none));
    assert_eq!(reads.borrow().len(), 2 + 7 * 2 + 5);
}

#[test]
fn inactive_adc_or_filled_bus_has_no_power_or_temperature() {
    for id in [
        0xb470, 0xc330, 0xc453, 0xc560, 0xc803, 0xc911, 0xc913, 0xd121, 0xd352, 0xd423, 0xd42a,
        0xd42b, 0xd451, 0xd802, 0xd806,
    ] {
        let chip = profile(id).unwrap();
        for fill in [None, Some(0), Some(0xff)] {
            assert!(read(&chip, |_| fill).is_empty());
        }
    }
}
