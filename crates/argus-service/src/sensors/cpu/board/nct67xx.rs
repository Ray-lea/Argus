//! Nuvoton banked tachometer counters (Linux nct6775, LibreHardwareMonitor
//! Nct677X). The NCT668x EC uses a different protocol and reports RPM directly.
mod fixed;
use super::{MonitorIo, Readings, banked, wiring};

const FAN_REGISTERS: [u16; 7] = [0x4b0, 0x4b2, 0x4b4, 0x4b6, 0x4b8, 0x4ba, 0x4cc];
const NCT6775_FANS: [u16; 5] = [0x630, 0x632, 0x634, 0x636, 0x638];

enum Layout {
    Nct610x,
    Nct6775,
    Nct6776,
    Bank4(usize),
}

pub(super) struct Profile {
    pub(super) id: u16,
    pub name: &'static str,
    layout: Layout,
    pins: u8,
    pub wiring: Option<wiring::Model>,
}

pub(super) fn profile(id: u16) -> Option<Profile> {
    use Layout::*;
    let (name, layout) = match id {
        // Linux nct6775-platform uses the low three bits for revisions.
        0xb470..=0xb477 => ("NCT6771F / NCT6775F", Nct6775),
        0xc330..=0xc337 => ("NCT6776F", Nct6776),
        0xc450..=0xc457 => ("NCT6102D / NCT6104D / NCT6106D", Nct610x),
        0xc560..=0xc56f => ("NCT6779D", Bank4(5)),
        0xc803 => ("NCT6791D", Bank4(6)),
        0xc911 => ("NCT6792D", Bank4(6)),
        0xc913 => ("NCT6792DA", Bank4(6)),
        0xd121 => ("NCT6793D", Bank4(6)),
        0xd352 => ("NCT6795D", Bank4(6)),
        0xd423 => ("NCT6796D", Bank4(6)),
        0xd42a => ("NCT6796DR", Bank4(7)),
        0xd451 => ("NCT6797D", Bank4(7)),
        0xd42b => ("NCT6798D", Bank4(7)),
        0xd802 => ("NCT6799D", Bank4(7)),
        0xd806 => ("NCT6701D", Bank4(7)), // #1018
        _ => return None,
    };
    Some(Profile {
        id,
        name,
        pins: if matches!(layout, Bank4(_)) { 0xff } else { 0 },
        layout,
        wiring: None,
    })
}

impl Profile {
    pub(super) fn set_wiring(&mut self, model: wiring::Model) {
        self.name = model.chip;
        if self.name == "NCT5585D" {
            // Only the documented pins are used, including on boards
            // where this is the sole Super I/O.
            self.pins = 0;
            for (i, header) in model.headers.iter().take(FAN_REGISTERS.len()).enumerate() {
                if header.is_some() {
                    self.pins |= 1 << i;
                }
            }
        }
        self.wiring = Some(model);
    }

    pub(super) fn uses_latch(&self) -> bool {
        matches!(self.layout, Layout::Bank4(_)) && self.name != "NCT5585D"
    }

    fn registers(&self) -> &'static [u16] {
        match self.layout {
            Layout::Nct610x => &[0x20, 0x22, 0x24],
            Layout::Nct6775 => &NCT6775_FANS[..4],
            Layout::Nct6776 => &NCT6775_FANS,
            Layout::Bank4(n) => &FAN_REGISTERS[..n],
        }
    }

    // Logical device 0x0b is already selected. Only observe the firmware's
    // pin assignments, including the alternative GPOK routing on NCT6776.
    pub(super) fn resolve_pins(&mut self, read: impl Fn(u8) -> Option<u8>) -> Option<()> {
        let enabled = read(0x30).filter(|&v| v != 0xff && v & 1 != 0)?;
        if matches!(self.layout, Layout::Bank4(_)) {
            return Some(());
        }
        self.pins = 3 | match self.layout {
            Layout::Nct610x => u8::from(read(0x24)? & 0x80 == 0) << 2,
            Layout::Nct6775 => {
                (u8::from(read(0x2c)? & 0x40 != 0) << 2) | (u8::from(read(0x2a)? & 0x80 == 0) << 3)
            }
            Layout::Nct6776 => {
                let gpok = read(0x27)? & 0x80 != 0;
                let pin = read(0x1c)?;
                let fan3 = if enabled & 0x80 != 0 {
                    gpok
                } else {
                    read(0x24)? & 0x40 == 0
                };
                let fan4 = if enabled & 0x40 != 0 {
                    gpok
                } else {
                    pin & 1 != 0
                };
                let fan5 = if enabled & 0x20 != 0 {
                    gpok
                } else {
                    pin & 2 != 0
                };
                (u8::from(fan3) << 2) | (u8::from(fan4) << 3) | (u8::from(fan5) << 4)
            }
            Layout::Bank4(_) => unreachable!(),
        };
        Some(())
    }

    pub(super) fn read(&self, io: &impl MonitorIo) -> Option<Readings> {
        let vendor = if matches!(self.layout, Layout::Nct610x) {
            0xfe
        } else {
            0x4f
        };
        banked::read(io, vendor, || self.read_banks(io))
    }

    fn read_banks(&self, io: &impl MonitorIo) -> Option<Readings> {
        let byte = |reg| banked::byte(io, reg);
        let divisors = if matches!(self.layout, Layout::Nct6775) {
            let first = byte(0x506)?;
            let second = if self.pins & 0x0c != 0 {
                byte(0x507)?
            } else {
                0
            };
            Some([first & 7, (first >> 4) & 7, second & 7, (second >> 4) & 7])
        } else {
            None
        };
        let mut result = Readings::default();
        // A valid 13-bit stopped counter is FFh:1Fh. An entire bank
        // returning FFh, including the unused upper bits, can instead be
        // an unanswered read. Preserve per-channel stop values otherwise.
        let mut all_ones = matches!(self.layout, Layout::Bank4(_)) && self.name != "NCT5585D";
        for (index, &register) in self.registers().iter().enumerate() {
            if self.pins & (1 << index) == 0 {
                continue;
            }
            // Read the word in one bank, with no intervening selector write.
            let high = byte(register)?;
            let low = io.read((register + 1) as u8)?;
            all_ones &= high == 0xff && low == 0xff;
            result.fans[index] = match divisors {
                Some(shifts) => fan_rpm16(u16::from_be_bytes([high, low]), shifts[index]),
                None => fan_rpm(high, low),
            };
        }
        if let Some(wiring) = &self.wiring {
            for (header, &name) in result.headers[..self.registers().len()]
                .iter_mut()
                .zip(&wiring.headers)
            {
                *header = name;
            }
            result.metrics = wiring.metrics(byte);
        } else {
            result.metrics = fixed::read(self, byte);
        }
        if all_ones && result.metrics.is_empty() {
            return None;
        }
        Some(result)
    }
}

fn fan_rpm16(count: u16, shift: u8) -> Option<f32> {
    if matches!(count, 0 | 0xffff) {
        return Some(0.);
    }
    super::valid(
        1_350_000. / f64::from(u32::from(count) << shift),
        0.,
        20000.,
    )
}

pub(super) fn fan_rpm(high: u8, low: u8) -> Option<f32> {
    let count = (u16::from(high) << 5) | u16::from(low & 31);
    if count == 0 || count == 0x1fff {
        return Some(0.0);
    }
    super::valid(1_350_000.0 / f64::from(count), 0.0, 20000.0)
}

#[cfg(test)]
mod tests {
    use super::super::banked::BANK;
    use super::super::tests::BankedIo;
    use super::*;

    #[test]
    fn a_filled_bank_is_not_a_simultaneous_stop_of_every_fan() {
        let chip = profile(0xd806).unwrap();
        for (count, supply, valid) in [
            (0xffff, 0xff, false),
            (0xff1f, 0xff, true),
            (0, 0xff, true),
            (0xffff, 207, true),
        ] {
            let io = BankedIo::new(BANK, 2, |reg| {
                Some(match reg {
                    0x804f => 0x5c,
                    0x4f => 0xa3,
                    0x483 => supply,
                    0x4b0..=0x4bb | 0x4cc..=0x4cd => u16::to_be_bytes(count)[(reg & 1) as usize],
                    _ => 0xff,
                })
            });
            let data = chip.read(&io);
            assert_eq!(data.is_some(), valid);
            if let Some(data) = data {
                assert_eq!(data.fans[..7], [Some(0.); 7]);
            }
            assert_eq!(io.bank.get(), 2);
        }
    }

    #[test]
    fn nuvoton_fan_counter_and_chip_ids_are_bounded() {
        let existing = profile(0xd802).unwrap();
        assert_eq!((existing.name, existing.registers().len()), ("NCT6799D", 7));
        assert!(profile(0xd592).is_none());
        assert!(profile(0xd807).is_none());
        assert_eq!(fan_rpm((1125 >> 5) as u8, (1125 & 31) as u8), Some(1200.0));
        assert_eq!(fan_rpm(255, 255), Some(0.0));
        assert_eq!(fan_rpm(0, 0), Some(0.0));
        assert_eq!(fan_rpm(0, 1), None);
    }

    #[test]
    fn nct6701_checks_vendor_and_restores_bank_even_after_a_failed_read() {
        let chip = profile(0xd806).unwrap();
        assert_eq!(chip.name, "NCT6701D");
        assert!(chip.wiring.is_none());
        for failure in [None, Some(0x4cd), Some(0x004f)] {
            let io = BankedIo::new(BANK, 3, |reg| match reg {
                0x804f => Some(0x5c),
                0x004f if failure == Some(reg) => Some(0),
                0x004f => Some(0xa3),
                0x4cd if failure == Some(reg) => None,
                0x4cc => Some(35),
                0x4cd => Some(5),
                0x4b0..=0x4bb => Some(0),
                0x483 | 0x487 | 0x5d | 0xc29 => Some(0xff),
                _ => panic!("unexpected register {reg:#x}"),
            });
            let result = chip.read(&io);
            assert_eq!(io.bank.get(), 3);
            assert_eq!(result.is_some(), failure.is_none());
            if let Some(result) = result {
                assert_eq!(result.fans[6], Some(1200.));
                assert_eq!(result.fans[7], None);
                assert!(result.metrics.is_empty());
            }
        }
    }

    #[test]
    fn older_families_require_active_monitoring_and_keep_pin_numbers() {
        for base in [0xb470, 0xc330, 0xc450] {
            assert!(profile(base + 8).is_none());
            let mut chip = profile(base + 7).unwrap();
            assert!(!chip.uses_latch());
            for enabled in [None, Some(0), Some(0xff)] {
                assert!(
                    chip.resolve_pins(|reg| {
                        assert_eq!(reg, 0x30);
                        enabled
                    })
                    .is_none()
                );
            }
            assert!(
                chip.resolve_pins(|reg| (reg == 0x30).then_some(1))
                    .is_none()
            );
            chip.resolve_pins(|reg| match reg {
                0x30 => Some(1),
                0x2c | 0x2a | 0x27 => Some(0),
                0x24 => Some(0xc0),
                0x1c => Some(2),
                _ => panic!("unexpected configuration register {reg:#x}"),
            })
            .unwrap();
            assert_eq!(
                chip.pins,
                match base {
                    0xb470 => 0b01011,
                    0xc330 => 0b10011,
                    _ => 0b00011,
                }
            );
        }
        assert!(profile(0xd802).unwrap().uses_latch());
    }

    #[test]
    fn nct6775_applies_each_divisor_and_restores_bank_on_failure() {
        let mut chip = profile(0xb472).unwrap();
        chip.resolve_pins(|reg| match reg {
            0x30 => Some(1),
            0x2c => Some(0x40),
            0x2a => Some(0),
            _ => panic!("unexpected configuration register {reg:#x}"),
        })
        .unwrap();
        for failure in [None, Some(0x506), Some(0x635), Some(0x804f)] {
            let io = BankedIo::new(BANK, 5, |reg| match reg {
                _ if failure == Some(reg) => None,
                0x804f => Some(0x5c),
                0x4f => Some(0xa3),
                0x506 => Some(0x98),
                0x507 => Some(0xba),
                0x22 | 0x23 | 0x550 | 0x5d => Some(0),
                0x630 | 0x632 | 0x634 | 0x636 => Some(2),
                0x631 | 0x633 | 0x635 | 0x637 => Some(0xa3),
                _ => panic!("unexpected register {reg:#x}"),
            });
            let result = chip.read(&io);
            assert_eq!(io.bank.get(), 5);
            assert_eq!(result.is_some(), failure.is_none());
            if let Some(frame) = result {
                assert_eq!(
                    frame.fans[..5],
                    [Some(2000.), Some(1000.), Some(500.), Some(250.), None]
                );
            }
        }
        assert_eq!(fan_rpm16(0, 0), Some(0.));
        assert_eq!(fan_rpm16(0xffff, 7), Some(0.));
        assert_eq!(fan_rpm16(1, 0), None);
        assert!(fan_rpm16(0xfffe, 7).unwrap() < 1.);
    }

    #[test]
    fn nct6776_routes_auxiliary_inputs_through_gpok_only_if_selected() {
        for (enabled, gpok, expected) in [
            (0xe1, 0x80, 0b11111),
            (0xe1, 0, 0b00011),
            (0x81, 0, 0b10011),
            (0x41, 0x80, 0b11011),
        ] {
            let mut chip = profile(0xc333).unwrap();
            chip.resolve_pins(|reg| match reg {
                0x30 => Some(enabled),
                0x27 => Some(gpok),
                0x24 => Some(0x40),
                0x1c => Some(2),
                _ => panic!("unexpected configuration register {reg:#x}"),
            })
            .unwrap();
            let io = BankedIo::new(BANK, 1, |reg| match reg {
                0x804f => Some(0x5c),
                0x4f => Some(0xa3),
                0x22 | 0x23 | 0x550 | 0x5d => Some(0),
                0x630..=0x639 => {
                    assert_ne!(expected & (1 << ((reg - 0x630) / 2)), 0);
                    Some(if reg & 1 == 0 { 35 } else { 0xe5 })
                }
                _ => panic!("unexpected register {reg:#x}"),
            });
            let frame = chip.read(&io).unwrap();
            for (i, rpm) in frame.fans.iter().enumerate() {
                assert_eq!(*rpm, (expected & (1 << i) != 0).then_some(1200.));
            }
            assert_eq!(io.bank.get(), 1);
        }
    }

    #[test]
    fn nct610x_has_its_own_vendor_register_and_three_counters() {
        let mut chip = profile(0xc452).unwrap();
        chip.resolve_pins(|reg| match reg {
            0x30 => Some(1),
            0x24 => Some(0),
            _ => panic!("unexpected configuration register {reg:#x}"),
        })
        .unwrap();
        for vendor in [0xa3, 0] {
            let io = BankedIo::new(BANK, 6, |reg| match reg {
                0x80fe => Some(0x5c),
                0xfe => Some(vendor),
                0x302 | 0x303 | 0x307 | 0x318 if vendor == 0xa3 => Some(0),
                0x20..=0x23 if vendor == 0xa3 => Some(0xff),
                0x24 if vendor == 0xa3 => Some(35),
                0x25 if vendor == 0xa3 => Some(5),
                _ => panic!("unexpected register {reg:#x}"),
            });
            let result = chip.read(&io);
            assert_eq!(io.bank.get(), 6);
            assert_eq!(result.is_some(), vendor == 0xa3);
            if let Some(frame) = result {
                assert_eq!(frame.fans[..4], [Some(0.), Some(0.), Some(1200.), None]);
            }
        }
    }
}
