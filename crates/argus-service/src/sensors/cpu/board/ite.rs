//! ITE environment controllers. Register pairs and enable bits follow
//! Linux it87 and LibreHardwareMonitor's IT87XX.
use super::{MonitorIo, Readings};

const BANK: u8 = 0x06;
const BANK_MASK: u8 = 0x60;
const VENDOR: u8 = 0x58;
const FAN_MODE: u8 = 0x0c;
// Low byte, high byte and optional enable bit in FAN_MODE on banked chips.
const FANS: [(u8, u8, u8); 6] = [
    (0x0d, 0x18, 0),
    (0x0e, 0x19, 0),
    (0x0f, 0x1a, 0),
    (0x80, 0x81, 1 << 4),
    (0x82, 0x83, 1 << 5),
    (0x4c, 0x4d, 1 << 2),
];

pub(super) struct Profile {
    pub name: &'static str,
    registers: &'static [(u8, u8, u8)],
    banked: bool,
}

pub(super) fn profile(id: u16) -> Option<Profile> {
    let (name, count, banked) = match id {
        0x8638 => ("IT8638E", 2, false), // #1017
        0x8689 => ("IT8689E", 6, true),  // #1015
        0x8696 => ("IT8696E", 6, true),  // #1022
        0x8728 => ("IT8728F", 5, false),
        _ => return None,
    };
    Some(Profile {
        name,
        registers: &FANS[..count],
        banked,
    })
}

impl Profile {
    pub(super) fn read(&self, io: &impl MonitorIo) -> Option<Readings> {
        if !self.banked {
            return self.read_fans(io);
        }
        // These chips can resume in another bank. Preserve unrelated bits
        // and restore the previous bank even on a failed counter read.
        let saved = io.read(BANK).filter(|&v| v != 0xff)?;
        if saved & BANK_MASK == 0 {
            return self.read_fans(io);
        }
        let result = if io.select_bank(BANK, saved & !BANK_MASK) {
            self.read_fans(io)
        } else {
            None
        };
        if !io.select_bank(BANK, saved) {
            return None;
        }
        result
    }

    fn read_fans(&self, io: &impl MonitorIo) -> Option<Readings> {
        if io.read(VENDOR)? != 0x90 {
            return None;
        }
        let modes = if self.banked {
            io.read(FAN_MODE)?
        } else {
            0xff
        };
        let mut result = Readings::default();
        for (index, &(low, high, enable)) in self.registers.iter().enumerate() {
            if enable != 0 && modes & enable == 0 {
                continue;
            }
            let count = u16::from_le_bytes([io.read(low)?, io.read(high)?]);
            result.fans[index] = ite_fan_rpm(count);
        }
        Some(result)
    }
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
        assert!(profile(0x8686).is_none());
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
    fn banked_ite_restores_selector_and_skips_disabled_channels() {
        for id in [0x8689, 0x8696] {
            for fail in [None, Some(0x58), Some(0x4d)] {
                let io = BankedIo::new(BANK, 0xc3, |reg| match reg {
                    0x58 if fail == Some(reg) => Some(0),
                    0x58 => Some(0x90),
                    0x0c => Some(0x04),
                    0x0d..=0x0f | 0x18..=0x1a => Some(0xff),
                    0x4c => Some(0xa3),
                    0x4d if fail == Some(reg) => None,
                    0x4d => Some(2),
                    _ => panic!("unexpected register {reg:#x}"),
                });
                let readings = profile(id).unwrap().read(&io);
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
