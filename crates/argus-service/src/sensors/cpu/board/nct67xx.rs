//! Nuvoton 13-bit tachometer counters (Linux nct6775, LibreHardwareMonitor
//! Nct677X). The NCT6687 EC uses a different protocol and reports RPM directly.
use super::{MonitorIo, Readings, wiring};

const FAN_REGISTERS: [u16; 7] = [0x4b0, 0x4b2, 0x4b4, 0x4b6, 0x4b8, 0x4ba, 0x4cc];
const BANK: u8 = 0x4e;

pub(super) struct Profile {
    pub name: &'static str,
    registers: &'static [u16],
    pub wiring: Option<wiring::Model>,
}

pub(super) fn profile(id: u16) -> Option<Profile> {
    let (name, fans) = match id {
        0xc560..=0xc56f => ("NCT6779D", 5),
        0xc803 => ("NCT6791D", 6),
        0xc911 => ("NCT6792D", 6),
        0xc913 => ("NCT6792DA", 6),
        0xd121 => ("NCT6793D", 6),
        0xd352 => ("NCT6795D", 6),
        0xd423 => ("NCT6796D", 6),
        0xd42a => ("NCT6796DR", 7),
        0xd451 => ("NCT6797D", 7),
        0xd42b => ("NCT6798D", 7),
        0xd802 => ("NCT6799D", 7),
        0xd806 => ("NCT6701D", 7), // #1018
        _ => return None,
    };
    Some(Profile {
        name,
        registers: &FAN_REGISTERS[..fans],
        wiring: None,
    })
}

impl Profile {
    pub(super) fn read(&self, io: &impl MonitorIo) -> Option<Readings> {
        let bank = io.read(BANK)?;
        let result = self.read_banks(io);
        if !io.select_bank(BANK, bank) {
            return None;
        }
        result
    }

    fn read_banks(&self, io: &impl MonitorIo) -> Option<Readings> {
        let byte = |register: u16| {
            if !io.select_bank(BANK, (register >> 8) as u8) {
                return None;
            }
            io.read(register as u8)
        };
        if u16::from_be_bytes([byte(0x804f)?, byte(0x004f)?]) != 0x5ca3 {
            return None;
        }
        let mut result = Readings::default();
        for (fan, &register) in result.fans.iter_mut().zip(self.registers) {
            *fan = fan_rpm(byte(register)?, byte(register + 1)?);
        }
        if let Some(wiring) = &self.wiring {
            result.metrics = wiring.metrics(byte);
        }
        Some(result)
    }
}

fn fan_rpm(high: u8, low: u8) -> Option<f32> {
    let count = (u16::from(high) << 5) | u16::from(low & 31);
    if count == 0 || count == 0x1fff {
        return Some(0.0);
    }
    super::valid(1_350_000.0 / f64::from(count), 0.0, 20000.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nuvoton_fan_counter_and_chip_ids_are_bounded() {
        let existing = profile(0xd802).unwrap();
        assert_eq!((existing.name, existing.registers.len()), ("NCT6799D", 7));
        assert!(profile(0xd592).is_none());
        assert!(profile(0xd807).is_none());
        assert_eq!(fan_rpm((1125 >> 5) as u8, (1125 & 31) as u8), Some(1200.0));
        assert_eq!(fan_rpm(255, 255), Some(0.0));
        assert_eq!(fan_rpm(0, 0), Some(0.0));
        assert_eq!(fan_rpm(0, 1), None);
    }

    #[test]
    fn nct6701_checks_vendor_and_restores_bank_even_after_a_failed_read() {
        use super::super::tests::BankedIo;
        let chip = profile(0xd806).unwrap();
        assert_eq!(chip.name, "NCT6701D");
        assert!(wiring::detect(0xd806).is_none());
        for failure in [None, Some(0x4cd), Some(0x004f)] {
            let io = BankedIo::new(BANK, 3, |reg| match reg {
                0x804f => Some(0x5c),
                0x004f if failure == Some(reg) => Some(0),
                0x004f => Some(0xa3),
                0x4cd if failure == Some(reg) => None,
                0x4cc => Some(35),
                0x4cd => Some(5),
                0x4b0..=0x4bb => Some(0),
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
}
