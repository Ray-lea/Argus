//! MSI NCT6687D and NCT6687D-R. Linux hwmon/nct6683.c defines the EC
//! customer IDs, fan input enables and big-endian RPM pairs (#866, #976).
use super::{MonitorIo, Readings};
use argus_core::hardware::BoardProbeFailure as Failure;

const CUSTOMER: u16 = 0x602;
const FAN_INPUT: u16 = 0x1c0;
const FAN_RPM: u16 = 0x140;
const MSI_DR: u16 = 0x020d;

pub(super) fn matches(id: u16) -> bool {
    matches!(id, 0xd590 | 0xd592)
}

pub(super) struct Profile {
    customer: u16,
    enabled: u16,
}

/// EC port 1 requires the page key for each byte. Only page and index
/// are written. The data port is used exclusively for reads.
fn byte(io: &impl MonitorIo, reg: u16) -> Option<u8> {
    if !io.page(0xff) || !io.page((reg >> 8) as u8) {
        return None;
    }
    io.read(reg as u8)
}

fn word(io: &impl MonitorIo, reg: u16) -> Option<u16> {
    Some(u16::from_be_bytes([byte(io, reg)?, byte(io, reg + 1)?]))
}

pub(super) fn probe(io: &impl MonitorIo) -> Result<Profile, Failure> {
    let customer = word(io, CUSTOMER).ok_or(Failure::Read)?;
    if !matches!(customer, 0x0200 | 0x0201 | 0x0207 | MSI_DR) {
        return Err(Failure::Firmware);
    }
    let mut enabled = 0;
    for index in 0..16 {
        let config = byte(io, FAN_INPUT + index).ok_or(Failure::Read)?;
        if config != 0xff && config & 0x80 != 0 {
            enabled |= 1 << index;
        }
    }
    (enabled != 0)
        .then_some(Profile { customer, enabled })
        .ok_or(Failure::NoInputs)
}

impl Profile {
    pub(super) fn name(&self) -> &'static str {
        if self.customer == MSI_DR {
            "NCT6687D-R"
        } else {
            "NCT6687D"
        }
    }

    pub(super) fn read(&self, io: &impl MonitorIo) -> Option<Readings> {
        if word(io, CUSTOMER)? != self.customer {
            return None;
        }
        let mut result = Readings::default();
        for (index, fan) in result.fans.iter_mut().enumerate() {
            if self.enabled & (1 << index) != 0 {
                let rpm = word(io, FAN_RPM + 2 * index as u16)?;
                *fan = (rpm <= 20_000).then_some(f32::from(rpm));
            }
        }
        Some(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[derive(Default)]
    struct Ec {
        customer: Cell<u16>,
        page: Cell<Option<u8>>,
        index: Cell<Option<u8>>,
        failed: Cell<Option<u16>>,
        disabled: Cell<bool>,
    }

    impl MonitorIo for Ec {
        fn page(&self, value: u8) -> bool {
            match self.page.replace(Some(value)) {
                None => assert_eq!(value, 0xff),
                Some(key) => assert_eq!(key, 0xff),
            }
            true
        }
        fn index(&self, value: u8) -> bool {
            assert!(self.index.replace(Some(value)).is_none());
            true
        }
        fn data(&self) -> Option<u8> {
            let reg = u16::from_be_bytes([self.page.take().unwrap(), self.index.take().unwrap()]);
            if self.failed.get() == Some(reg) {
                return None;
            }
            let id = self.customer.get().to_be_bytes();
            Some(match reg {
                0x602 => id[0],
                0x603 => id[1],
                0x1c0 | 0x1c2 | 0x1cf if !self.disabled.get() => 0x81,
                0x1c0..=0x1cf => 0x01,
                0x140 => 0x04,
                0x141 => 0xb0,
                0x144 | 0x145 => 0xff,
                0x15e => 0x03,
                0x15f => 0x84,
                _ => panic!("unexpected register {reg:#x}"),
            })
        }
        fn bank(&self, _: u8) -> bool {
            panic!("EC sampling wrote the data port")
        }
    }

    #[test]
    fn msi_ec_uses_enabled_inputs_including_the_last_system_fan() {
        let io = Ec::default();
        for customer in [0x0200, 0x0201, 0x0207, 0x020d] {
            io.customer.set(customer);
            let chip = probe(&io).unwrap();
            assert_eq!(chip.enabled, 0x8005);
            let readings = chip.read(&io).unwrap();
            assert_eq!(readings.fans[0], Some(1200.));
            assert_eq!(readings.fans[1], None);
            assert_eq!(readings.fans[2], None);
            assert_eq!(readings.fans[15], Some(900.));
        }
    }

    #[test]
    fn unknown_customer_changed_device_and_short_reads_fail_closed() {
        let io = Ec::default();
        for id in [0, 0xffff, 0x0202] {
            io.customer.set(id);
            assert_eq!(probe(&io).err(), Some(Failure::Firmware));
        }
        io.customer.set(0x020d);
        io.disabled.set(true);
        assert_eq!(probe(&io).err(), Some(Failure::NoInputs));
        io.disabled.set(false);
        io.failed.set(Some(0x1cf));
        assert_eq!(probe(&io).err(), Some(Failure::Read));
        io.failed.set(None);
        let chip = probe(&io).unwrap();
        io.failed.set(Some(0x141));
        assert!(chip.read(&io).is_none());
        io.failed.set(None);
        io.customer.set(0x0200);
        assert!(chip.read(&io).is_none());
    }
}
