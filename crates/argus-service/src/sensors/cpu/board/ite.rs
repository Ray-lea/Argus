//! ITE environment controllers. Register pairs and enable bits follow
//! Linux it87 and LibreHardwareMonitor's IT87XX.
mod it87;
use super::{
    MonitorIo, Readings,
    config::ConfigIo,
    wiring::{asus_ite, gigabyte},
};

const BANK: u8 = 0x06;
const BANK_MASK: u8 = 0x60;
const VENDOR: u8 = 0x58;
const FAN_MODE: u8 = 0x0c;
const FAN_DIV: u8 = 0x0b;
// Low byte, high byte and optional enable bit in FAN_MODE.
const FANS: [(u8, u8, u8); 6] = [
    (0x0d, 0x18, 0),
    (0x0e, 0x19, 0),
    (0x0f, 0x1a, 0),
    (0x80, 0x81, 1 << 4),
    (0x82, 0x83, 1 << 5),
    (0x4c, 0x4d, 1 << 2),
];

// IT8625E and IT8665E use a separate enable bit in FAN_DIV for FAN6.
const ALTERNATE_FANS: [(u8, u8, u8); 6] =
    [FANS[0], FANS[1], FANS[2], FANS[3], FANS[4], (0x93, 0x94, 0)];

enum BoardWiring {
    It87(it87::Wiring),
    Gigabyte(gigabyte::Wiring),
    Asus(asus_ite::Wiring),
}

pub(super) struct Profile {
    pub(super) id: u16,
    pub name: &'static str,
    wiring: Option<BoardWiring>,
    registers: &'static [(u8, u8, u8)],
    inputs: Inputs,
    banked: bool,
    pins: u8,
}

enum Inputs {
    It87(it87::Counter),
    Fixed,
    Extended,
    Three,
    It8732,
    It8613,
    It8622,
    It8625,
    It8665,
    Six,
}

pub(super) fn profile(id: u16) -> Option<Profile> {
    // Never switch counter widths or turn on a disabled tachometer.
    let (name, count, inputs, banked) = match id {
        0x8603 => ("IT8603E", 3, Inputs::Three, false),
        0x8607 => ("IT8607E", 3, Inputs::Three, false),
        0x8613 => ("IT8613E", 5, Inputs::It8613, false), // #1052
        0x8620 => ("IT8620E", 6, Inputs::Six, false),
        0x8622 => ("IT8622E", 5, Inputs::It8622, false),
        0x8625 => ("IT8625E", 6, Inputs::It8625, true),
        0x8628 => ("IT8628E", 6, Inputs::Six, false),
        0x8631 => ("IT8631E", 2, Inputs::Fixed, false),
        0x8638 => ("IT8638E", 2, Inputs::Fixed, false), // #1017
        0x8655 => ("IT8655E", 3, Inputs::Three, true),
        0x8665 => ("IT8665E", 6, Inputs::It8665, true),
        0x8686 => ("IT8686E", 6, Inputs::Six, true), // #1128
        0x8688 => ("IT8688E", 6, Inputs::Six, true),
        0x8689 => ("IT8689E", 6, Inputs::Extended, true), // #1015
        0x8696 => ("IT8696E", 6, Inputs::Extended, true), // #1022
        0x8728 => ("IT8728F", 5, Inputs::Fixed, false),
        0x8732 => ("IT8732F", 4, Inputs::It8732, false),
        0x8771 => ("IT8771E", 3, Inputs::Three, false),
        0x8772 => ("IT8772E", 3, Inputs::Three, false),
        0x8786 => ("IT8786E", 3, Inputs::Three, false),
        _ => it87::part(id)?,
    };
    Some(Profile {
        id,
        name,
        wiring: None,
        registers: if matches!(inputs, Inputs::It8625 | Inputs::It8665) {
            &ALTERNATE_FANS
        } else {
            &FANS[..count]
        },
        inputs,
        banked,
        pins: 0,
    })
}

/// The IT87952E next to the main ITE chip of some Gigabyte boards.
pub(super) fn companion(id: u16) -> Option<Profile> {
    (id == 0x8695).then_some(Profile {
        id,
        name: "IT87952E",
        wiring: None,
        registers: &FANS[..3],
        inputs: Inputs::Three,
        banked: false,
        pins: 0,
    })
}

impl Profile {
    pub(super) fn detect_wiring(&mut self) {
        self.wiring = match self.id {
            _ if matches!(self.inputs, Inputs::It87(_)) => {
                it87::Wiring::detect(self.id).map(BoardWiring::It87)
            }
            0x8655 | 0x8665 => asus_ite::detect(self.id).map(BoardWiring::Asus),
            _ => gigabyte::detect(self.name).map(BoardWiring::Gigabyte),
        };
    }

    /// Resolve shared pins once, while still in Super I/O configuration mode.
    pub(super) fn with_pin_mux(mut self, io: &dyn ConfigIo) -> Option<Self> {
        if matches!(self.inputs, Inputs::It87(_)) {
            return it87::configure(self, io);
        }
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
        if matches!(self.inputs, Inputs::It8665) {
            let gpio9 = read(0xd3)?;
            // FAN2 uses PINX4 instead of GPIO5. FAN5 is routed when
            // GPIO2 bit 4 is set (it87, confirmed by board reports).
            return Some(
                1 | (u8::from(read(0x2d)? & 0x10 == 0) << 1)
                    | (u8::from(gpio3 & 0x80 == 0) << 2)
                    | (u8::from(gpio9 & 0x08 == 0) << 3)
                    | (u8::from(read(0x26)? & 0x10 != 0) << 4)
                    | (u8::from(gpio9 & 0x02 == 0) << 5),
            );
        }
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
            Inputs::It8625 => {
                1 | (u8::from(read(0x25)? & 0x40 == 0) << 3)
                    | (u8::from(gpio3 & 0x02 != 0) << 4)
                    | (u8::from(read(0xd3)? & 0x02 == 0) << 5)
            }
            Inputs::Six => {
                let gpio2 = read(0x26)?;
                1 | (u8::from(gpio2 & 0x20 != 0) << 3)
                    | (u8::from(gpio2 & 0x10 != 0) << 4)
                    | (u8::from(gpio5 & 0x80 != 0) << 5)
            }
            Inputs::Fixed | Inputs::Extended | Inputs::It8665 | Inputs::It87(_) => return None,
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
            if let Some(BoardWiring::Gigabyte(wiring)) = &self.wiring {
                result.headers[..wiring.fan_headers.len()].copy_from_slice(&wiring.fan_headers);
                // Bank 2 holds the two low bits of VIN1..3 in a single byte.
                // Failure of that byte leaves only the affected rails missing.
                let low = if matches!(self.name, "IT8689E" | "IT8696E") {
                    in_bank(io, zero, zero | (2 << 5), || Some(io.read(0x2d)))?
                } else {
                    Some(0)
                };
                result.metrics = wiring.metrics(|reg| io.read(reg), low);
            } else if matches!(self.id, 0x8625 | 0x8655 | 0x8665) {
                let enabled = io.read(0x50).unwrap_or_default();
                self.internal_supplies(io, enabled, &mut result);
                if let Some(BoardWiring::Asus(board)) = &self.wiring {
                    board.read(io, enabled, &mut result);
                }
            }
            Some(result)
        })
    }

    fn internal_supplies(&self, io: &impl MonitorIo, enabled: u8, result: &mut Readings) {
        use super::wiring::rail_voltage;
        use argus_core::hardware::{BoardMetric, BoardMetricKind as Kind};

        // it87: VSB and AVCC3 have internal dividers. Leave VBAT alone
        // because refreshing it requires writing the configuration register.
        let step = if self.id == 0x8625 { 0.011 } else { 0.0109 };
        for (kind, reg) in [(Kind::Standby3v3Volts, 0x27), (Kind::AvccVolts, 0x2f)] {
            if reg == 0x27 && enabled & 0x80 == 0 {
                continue;
            }
            if let Some(raw @ 1..=254) = io.read(reg)
                && let Some(value) = rail_voltage(kind, f64::from(raw) * step * 2.)
            {
                result.metrics.push(BoardMetric { kind, value });
            }
        }
    }

    fn read_fans(&self, io: &impl MonitorIo) -> Option<Readings> {
        if io.read(VENDOR)? != 0x90 {
            return None;
        }
        let (mut pins, modes) = match self.inputs {
            Inputs::It87(mode) => return it87::sample(self, mode, io),
            Inputs::Fixed => (0xff, 0xff),
            Inputs::Extended => (0xff, io.read(FAN_MODE)?),
            _ => {
                // FAN_MAIN_CTRL gates FAN1..3 and FAN_MODE gates FAN4..6.
                let main = (io.read(0x13)? >> 4) & 7;
                let mode_pins = if matches!(self.inputs, Inputs::It8625 | Inputs::It8665) {
                    0x18
                } else {
                    0x38
                };
                let modes = if self.pins & mode_pins != 0 {
                    io.read(FAN_MODE)?
                } else {
                    0
                };
                (self.pins & (main | 0x38), modes)
            }
        };
        if matches!(self.inputs, Inputs::It8625 | Inputs::It8665)
            && pins & 0x20 != 0
            && io.read(FAN_DIV).is_none_or(|v| v & 0x08 == 0)
        {
            pins &= !0x20;
        }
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
    mod alternate;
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
    fn it87952e_reads_its_three_fans_without_selecting_a_bank() {
        // From an X870E AORUS MASTER, LibreHardwareMonitor #2659.
        let io = BankedIo::new(BANK, 0, |reg| match reg {
            0x58 => Some(0x90),
            0x13 => Some(0x77),
            0x0d => Some(0x40),
            0x18 => Some(0x06),
            0x0e | 0x19 => Some(0xff),
            0x0f => Some(0x5a),
            0x1a => Some(0x06),
            _ => panic!("unexpected register {reg:#x}"),
        });
        let mut chip = companion(0x8695).unwrap();
        chip.pins = chip.routed_pins(|_| Some(0)).unwrap();
        let fans = chip.read(&io).unwrap().fans;
        assert_eq!(
            fans[..4],
            [Some(421.875), Some(0.), Some(675_000. / 1626.), None]
        );
        assert!(io.writes.borrow().is_empty());
        assert!(companion(0x8733).is_none() && profile(0x8695).is_none());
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
            chip.wiring = gigabyte::lookup(chip.name, "Gigabyte Technology Co., Ltd.", model)
                .map(BoardWiring::Gigabyte);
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
