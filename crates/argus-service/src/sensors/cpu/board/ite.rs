//! ITE environment controllers. Register pairs and enable bits follow
//! Linux it87 and LibreHardwareMonitor's IT87XX.
use super::{MonitorIo, Readings, config::ConfigIo, wiring::gigabyte};

const BANK: u8 = 0x06;
const BANK_MASK: u8 = 0x60;
const VENDOR: u8 = 0x58;
const FAN_MODE: u8 = 0x0c;
// Low byte, high byte and optional enable bit in FAN_MODE.
const FANS: [(u8, u8, u8); 6] = [
    (0x0d, 0x18, 0),
    (0x0e, 0x19, 0),
    (0x0f, 0x1a, 0),
    (0x80, 0x81, 1 << 4),
    (0x82, 0x83, 1 << 5),
    (0x4c, 0x4d, 1 << 2),
];

pub(super) struct Profile {
    pub(super) id: u16,
    pub name: &'static str,
    pub wiring: Option<gigabyte::Wiring>,
    registers: &'static [(u8, u8, u8)],
    inputs: Inputs,
    banked: bool,
    pins: u8,
}

enum Inputs {
    Fixed,
    Extended,
    Three,
    It8732,
    It8613,
    It8622,
    Six,
}

pub(super) fn profile(id: u16) -> Option<Profile> {
    // Only chips with native 16-bit counters. Never switch an 8-bit input
    // to 16-bit mode or turn on a disabled tachometer.
    let (name, count, inputs, banked) = match id {
        0x8603 => ("IT8603E", 3, Inputs::Three, false),
        0x8607 => ("IT8607E", 3, Inputs::Three, false),
        0x8613 => ("IT8613E", 5, Inputs::It8613, false), // #1052
        0x8620 => ("IT8620E", 6, Inputs::Six, false),
        0x8622 => ("IT8622E", 5, Inputs::It8622, false),
        0x8628 => ("IT8628E", 6, Inputs::Six, false),
        0x8638 => ("IT8638E", 2, Inputs::Fixed, false), // #1017
        0x8686 => ("IT8686E", 6, Inputs::Six, true),    // #1128
        0x8688 => ("IT8688E", 6, Inputs::Six, true),
        0x8689 => ("IT8689E", 6, Inputs::Extended, true), // #1015
        0x8696 => ("IT8696E", 6, Inputs::Extended, true), // #1022
        0x8728 => ("IT8728F", 5, Inputs::Fixed, false),
        0x8732 => ("IT8732F", 4, Inputs::It8732, false),
        0x8771 => ("IT8771E", 3, Inputs::Three, false),
        0x8772 => ("IT8772E", 3, Inputs::Three, false),
        0x8786 => ("IT8786E", 3, Inputs::Three, false),
        _ => return None,
    };
    Some(Profile {
        id,
        name,
        wiring: None,
        registers: &FANS[..count],
        inputs,
        banked,
        pins: 0,
    })
}

impl Profile {
    /// Resolve shared pins once, while still in Super I/O configuration mode.
    pub(super) fn with_pin_mux(mut self, io: &dyn ConfigIo) -> Option<Self> {
        if !matches!(self.inputs, Inputs::Fixed | Inputs::Extended) {
            if !io.write(0x07, 0x07) {
                return None;
            }
            self.pins = self.routed_pins(|reg| io.read(reg))?;
        }
        Some(self)
    }

    // Linux it87: FAN2 and FAN3 use the same pins on these parts. FAN4
    // and FAN5 differ even between chips with the same number of counters.
    fn routed_pins(&self, read: impl Fn(u8) -> Option<u8>) -> Option<u8> {
        let gpio3 = read(0x27)?;
        let gpio5 = read(0x29)?;
        let common = (u8::from(gpio5 & 0x04 == 0) << 1) | (u8::from(gpio3 & 0x80 == 0) << 2);
        let other = match self.inputs {
            Inputs::Three => 1,
            Inputs::It8732 => 1 | (u8::from(gpio3 & 0x20 == 0) << 3),
            // There is no FAN1 on IT8613E.
            Inputs::It8613 => {
                (u8::from(read(0x2a)? & 1 != 0 && gpio5 & 0x80 == 0) << 3)
                    | (u8::from(gpio3 & 0x02 != 0) << 4)
            }
            Inputs::It8622 => {
                1 | (u8::from(read(0x25)? & 0x40 == 0) << 3) | (u8::from(gpio3 & 0x02 == 0) << 4)
            }
            Inputs::Six => {
                let gpio2 = read(0x26)?;
                1 | (u8::from(gpio2 & 0x20 != 0) << 3)
                    | (u8::from(gpio2 & 0x10 != 0) << 4)
                    | (u8::from(gpio5 & 0x80 != 0) << 5)
            }
            Inputs::Fixed | Inputs::Extended => return None,
        };
        Some(common | other)
    }

    pub(super) fn read(&self, io: &impl MonitorIo) -> Option<Readings> {
        if !self.banked {
            return self.read_fans(io);
        }
        // These chips can resume in another bank. Preserve unrelated bits
        // and restore the previous bank even on a failed counter read.
        let saved = io.read(BANK).filter(|&v| v != 0xff)?;
        let zero = saved & !BANK_MASK;
        in_bank(io, saved, zero, || {
            let mut result = self.read_fans(io)?;
            if let Some(wiring) = &self.wiring {
                // Bank 2 holds the two low bits of VIN1..3 in a single byte.
                // Failure of that byte leaves only the affected rails missing.
                let low = if matches!(self.name, "IT8689E" | "IT8696E") {
                    in_bank(io, zero, zero | (2 << 5), || Some(io.read(0x2d)))?
                } else {
                    Some(0)
                };
                result.metrics = wiring.metrics(|reg| io.read(reg), low);
            }
            Some(result)
        })
    }

    fn read_fans(&self, io: &impl MonitorIo) -> Option<Readings> {
        if io.read(VENDOR)? != 0x90 {
            return None;
        }
        let (pins, modes) = match self.inputs {
            Inputs::Fixed => (0xff, 0xff),
            Inputs::Extended => (0xff, io.read(FAN_MODE)?),
            _ => {
                // FAN_MAIN_CTRL gates FAN1..3 and FAN_MODE gates FAN4..6.
                let main = (io.read(0x13)? >> 4) & 7;
                let modes = if self.pins & 0x38 != 0 {
                    io.read(FAN_MODE)?
                } else {
                    0
                };
                (self.pins & (main | 0x38), modes)
            }
        };
        let mut result = Readings::default();
        for (index, &(low, high, enable)) in self.registers.iter().enumerate() {
            if pins & (1 << index) == 0 || (enable != 0 && modes & enable == 0) {
                continue;
            }
            let count = u16::from_le_bytes([io.read(low)?, io.read(high)?]);
            result.fans[index] = ite_fan_rpm(count);
        }
        Some(result)
    }
}

fn in_bank<T>(
    io: &impl MonitorIo,
    saved: u8,
    selected: u8,
    read: impl FnOnce() -> Option<T>,
) -> Option<T> {
    if saved == selected {
        return read();
    }
    let result = if io.select_bank(BANK, selected) {
        read()
    } else {
        None
    };
    if !io.select_bank(BANK, saved) {
        return None;
    }
    result
}

/// A 16-bit ITE fan count: all ones for a stopped fan, and counts this low
/// are noise rather than a fan past 20 000 rpm.
fn ite_fan_rpm(count: u16) -> Option<f32> {
    match count {
        0xffff => Some(0.0),
        0..=0x3f => None,
        _ => super::valid(1_350_000.0 / (f64::from(count) * 2.0), 0.0, 20000.0),
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::BankedIo;
    use super::*;

    #[test]
    fn ite_fan_counts_and_chip_ids_are_bounded() {
        let chip = profile(0x8728).unwrap();
        assert_eq!((chip.name, chip.registers.len()), ("IT8728F", 5));
        assert!(profile(0x8687).is_none());
        assert_eq!(ite_fan_rpm(562), Some(1_350_000.0 / 1124.0));
        assert_eq!(ite_fan_rpm(0xffff), Some(0.0));
        assert_eq!(ite_fan_rpm(0x3f), None);
        assert_eq!(ite_fan_rpm(0), None);
    }

    #[test]
    fn two_channel_ite_never_selects_a_bank_or_reads_a_third_fan() {
        let io = BankedIo::new(BANK, 0, |reg| match reg {
            0x58 => Some(0x90),
            0x0d => Some(0xa3),
            0x18 => Some(0x02),
            0x0e | 0x19 => Some(0xff),
            _ => panic!("unexpected register {reg:#x}"),
        });
        let readings = profile(0x8638).unwrap().read(&io).unwrap();
        assert_eq!(readings.fans[..3], [Some(1000.), Some(0.), None]);
        assert!(io.writes.borrow().is_empty());
    }

    #[test]
    fn only_reads_routed_and_enabled_inputs_without_changing_modes() {
        // GPIO3, GPIO5 and the model-specific mux (PINX1, GPIO1 or GPIO2).
        for (id, mux, main, modes, expected) in [
            (0x8613, [2, 0, 1], 0x70, 0x30, 0b11110),
            (0x8613, [2, 0, 1], 0x20, 0x10, 0b01010),
            (0x8613, [0, 4, 0], 0x70, 0x30, 0b00100),
            (0x8613, [0x82, 0x80, 1], 0x70, 0x30, 0b10010),
            (0x8613, [0x80, 4, 0], 0x70, 0x30, 0),
            (0x8603, [0, 0, 0], 0x70, 0, 0b111),
            (0x8607, [0x80, 0, 0], 0x70, 0, 0b011),
            (0x8771, [0, 4, 0], 0x70, 0, 0b101),
            (0x8772, [0, 0, 0], 0x40, 0, 0b100),
            (0x8786, [0, 0, 0], 0x10, 0, 0b001),
            (0x8732, [0, 0, 0], 0x70, 0x10, 0b1111),
            (0x8732, [0x20, 0, 0], 0x70, 0x10, 0b0111),
            (0x8622, [0, 0, 0], 0x70, 0x30, 0b11111),
            (0x8622, [2, 0, 0x40], 0x70, 0x30, 0b00111),
            (0x8620, [0, 0x80, 0x30], 0x70, 0x34, 0b111111),
            (0x8628, [0, 0x80, 0x10], 0x30, 0x34, 0b110011),
            (0x8686, [0, 0, 0x20], 0x70, 0x34, 0b001111),
            (0x8688, [0, 0x80, 0x30], 0x70, 4, 0b100111),
        ] {
            let mut chip = profile(id).unwrap();
            chip.pins = chip
                .routed_pins(|reg| match reg {
                    0x27 => Some(mux[0]),
                    0x29 => Some(mux[1]),
                    0x2a if id == 0x8613 => Some(mux[2]),
                    0x25 if id == 0x8622 => Some(mux[2]),
                    0x26 if matches!(id, 0x8620 | 0x8628 | 0x8686 | 0x8688) => Some(mux[2]),
                    _ => panic!("unexpected GPIO register {reg:#x}"),
                })
                .unwrap();
            let io = BankedIo::new(BANK, 0, |reg| match u8::try_from(reg).unwrap() {
                VENDOR => Some(0x90),
                0x13 => Some(main),
                FAN_MODE if chip.registers.len() > 3 => Some(modes),
                reg => {
                    let index = FANS
                        .iter()
                        .position(|&(lo, hi, _)| reg == lo || reg == hi)
                        .unwrap();
                    assert_ne!(expected & (1 << index), 0, "unexpected input {index}");
                    Some(if reg == FANS[index].0 { 0xa3 } else { 2 })
                }
            });
            let readings = chip.read(&io).unwrap();
            for (i, rpm) in readings.fans.iter().take(6).enumerate() {
                assert_eq!(
                    *rpm,
                    (expected & (1 << i) != 0).then_some(1000.),
                    "{id:x} fan {i}"
                );
            }
            assert!(io.writes.borrow().is_empty());
        }
    }

    #[test]
    fn voltage_bits_use_bank_two_only_on_matched_ten_bit_boards() {
        use argus_core::hardware::BoardMetricKind as Kind;
        for (id, model, low) in [
            (0x8686, "B450M S2H", Some(0)),
            (0x8689, "B760M D DDR4", Some(0xe4)),
            (0x8696, "X870 AORUS ELITE WIFI7", None),
        ] {
            let mut chip = profile(id).unwrap();
            chip.pins = 1;
            chip.wiring = gigabyte::lookup(chip.name, "Gigabyte Technology Co., Ltd.", model);
            let io = BankedIo::new(BANK, 0xa3, |reg| match reg {
                0x58 => Some(0x90),
                0x13 => Some(0x10),
                0x0c => Some(0),
                0x0d => Some(0xa3),
                0x18 => Some(2),
                0x0e..=0x0f | 0x19..=0x1a => Some(0xff),
                0x22d if id != 0x8686 => low,
                0x21..=0x23 if low.is_some() => Some(165),
                0x27 => Some(137),
                0x77 => Some(0),
                0x29 | 0x2a => Some(35),
                _ => panic!("unexpected register {reg:#x}"),
            });
            let readings = chip.read(&io).unwrap();
            assert_eq!(io.bank.get(), 0xa3);
            assert_eq!(readings.fans[0], Some(1000.));
            let value = |kind| {
                readings
                    .metrics
                    .iter()
                    .find(|m| m.kind == kind)
                    .map(|m| m.value)
            };
            assert_eq!(value(Kind::MotherboardCelsius), Some(35.));
            assert!((value(Kind::Standby3v3Volts).unwrap() - 3.288).abs() < 0.00001);
            if id == 0x8686 {
                assert_eq!(&*io.writes.borrow(), &[0x83, 0xa3]);
                assert!((value(Kind::Plus12Volts).unwrap() - 11.88).abs() < 0.00001);
            } else {
                assert_eq!(&*io.writes.borrow(), &[0x83, 0xc3, 0x83, 0xa3]);
                if low.is_some() {
                    assert!((value(Kind::Plus12Volts).unwrap() - 11.916).abs() < 0.00001);
                    assert!((value(Kind::Plus5Volts).unwrap() - 4.9725).abs() < 0.00001);
                    assert!((value(Kind::Plus3v3Volts).unwrap() - 1.983 * 1.649).abs() < 0.00001);
                } else {
                    assert!(value(Kind::Plus12Volts).is_none());
                    assert!(value(Kind::Plus5Volts).is_none());
                    assert!(value(Kind::Plus3v3Volts).is_none());
                }
            }
        }
    }

    #[test]
    fn banked_ite_restores_selector_and_skips_disabled_channels() {
        for id in [0x8686, 0x8688, 0x8689, 0x8696] {
            for fail in [None, Some(0x58), Some(0x4d)] {
                let io = BankedIo::new(BANK, 0xc3, |reg| match reg {
                    0x58 if fail == Some(reg) => Some(0),
                    0x58 => Some(0x90),
                    0x13 => Some(0x70),
                    0x0c => Some(0x04),
                    0x0d..=0x0f | 0x18..=0x1a => Some(0xff),
                    0x4c => Some(0xa3),
                    0x4d if fail == Some(reg) => None,
                    0x4d => Some(2),
                    _ => panic!("unexpected register {reg:#x}"),
                });
                let mut chip = profile(id).unwrap();
                chip.pins = 0x3f;
                let readings = chip.read(&io);
                assert_eq!(&*io.writes.borrow(), &[0x83, 0xc3]);
                assert_eq!(io.bank.get(), 0xc3);
                assert_eq!(readings.is_some(), fail.is_none());
                if let Some(readings) = readings {
                    assert_eq!(readings.fans[3..6], [None, None, Some(1000.)]);
                }
            }
        }
    }
}
