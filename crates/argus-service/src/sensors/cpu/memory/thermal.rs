//! Only JEDEC DIMM temperature and identity reads. No port changes, writes,
//! EEPROM page changes, enable commands, or general-purpose bus operations.
use super::{Dram, Identity, Module, RETRY};
use crate::platform::{
    dimm,
    locks::{Bus, BusLock},
};
use argus_core::hardware::{MemoryInfo, MemoryTemperature, SensorState};
use std::time::{Duration, Instant};

const I801: &[u8] = include_bytes!("../../../../vendor/pawnio/SmbusI801.bin");
const PIIX4: &[u8] = include_bytes!("../../../../vendor/pawnio/SmbusPIIX4.bin");
const BYTE: u64 = 2;
const WORD: u64 = 3;

/// The only transfers accepted by the private module wrapper.
pub(in crate::sensors::cpu) fn allowed(input: &[u64]) -> bool {
    matches!(
        input,
        [0x18..=0x1f, 1, 0 | 1 | 5 | 6 | 7, WORD]
            | [0x50..=0x57, 1, 0 | 3 | 0x31, WORD]
            | [0x50..=0x57, 1, 2 | 5 | 0x1a, BYTE]
    )
}

trait BusRead {
    fn read(&self, address: u8, command: u8, protocol: u64) -> Option<u16>;
}
impl BusRead for Module {
    fn read(&self, address: u8, command: u8, protocol: u64) -> Option<u16> {
        let request = [address.into(), 1, command.into(), protocol];
        let mut output = [0];
        // Absence at a DIMM address is expected and should not log an error.
        self.call_once(b"ioctl_smbus_xfer", &request, &mut output)
            .ok()?;
        let v = u16::try_from(output[0]).ok()?;
        (protocol == WORD || v <= 255).then_some(v)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Sensor {
    Tsod,
    Hub,
}

impl Sensor {
    fn base(self) -> u8 {
        match self {
            Self::Tsod => dimm::DDR4_TSOD_ADDR_BASE,
            Self::Hub => dimm::DDR5_SPD5118_ADDR_BASE,
        }
    }
    fn identify(self, bus: &impl BusRead, address: u8) -> Option<()> {
        let word = |reg| bus.read(address, reg, WORD).map(u16::swap_bytes);
        match self {
            Self::Tsod => {
                // TSE2004 class, mandatory capabilities, and known manufacturer IDs.
                if word(7)? >> 8 != 0x22
                    || !matches!(
                        word(6)?,
                        0x1114 | 0x1c68 | 0x00b3 | 0x0054 | 0x1b09 | 0x1c85 | 0x104a
                    )
                {
                    return None;
                }
                (word(0)? & 0xff62 == 0x62).then_some(())
            }
            Self::Hub => {
                if word(0)? != 0x5118 {
                    return None;
                }
                let [bank, id] = bus.read(address, 3, WORD)?.to_le_bytes();
                if bank.count_ones() % 2 != 1
                    || id.count_ones() % 2 != 1
                    || matches!(id & 127, 0 | 127)
                {
                    return None;
                }
                let capability = bus.read(address, 5, BYTE)?;
                (capability & 0xfe == 2 && bus.read(address, 2, BYTE)? & 0xc1 == 0).then_some(())
            }
        }
    }
    fn temperature(self, bus: &impl BusRead, address: u8) -> Option<f32> {
        match self {
            Self::Tsod => {
                // Reject reserved config bits and shutdown.
                if bus.read(address, 1, WORD)?.swap_bytes() & 0xf920 != 0 {
                    return None;
                }
                let v = bus
                    .read(address, dimm::DDR4_TSOD_REG_TEMP, WORD)?
                    .swap_bytes();
                Some(dimm::decode_ddr4_tsod(v)?.celsius)
            }
            Self::Hub => {
                if bus.read(address, 0x1a, BYTE)? & 1 != 0 {
                    return None;
                }
                let v = bus.read(address, dimm::DDR5_SPD5118_REG_TEMP_LSB, WORD)?;
                if v & 0xe003 != 0 {
                    return None;
                }
                let [lo, hi] = v.to_le_bytes();
                dimm::decode_ddr5_spd5118_temp(lo, hi)
            }
        }
    }
}

pub(super) struct Reader {
    intel: bool,
    sensor: Sensor,
    bus: Option<Module>,
    addresses: Vec<u8>,
    next_scan: Option<Instant>,
}
impl Reader {
    pub(super) fn new(id: Identity, kind: Dram, info: &MemoryInfo) -> Option<Self> {
        if info.slots_used == 0
            || !matches!(info.form_factor.as_deref(), Some("DIMM" | "SODIMM"))
            || !matches!(
                (id.intel, id.family),
                (true, 6) | (false, 0x17 | 0x19 | 0x1a)
            )
        {
            return None;
        }
        let sensor = match kind {
            Dram::Ddr4 => Sensor::Tsod,
            Dram::Ddr5 => Sensor::Hub,
            _ => return None,
        };
        Some(Self {
            intel: id.intel,
            sensor,
            bus: None,
            addresses: Vec::new(),
            next_scan: None,
        })
    }
    fn open(&self) -> Result<Module, SensorState> {
        let _pci = super::PciGuard::acquire().ok_or(SensorState::NoData)?;
        let module = Module::open(if self.intel { I801 } else { PIIX4 })?;
        let mut identity = [0; 3];
        // I801 uses its mapped MMIO BAR. Its legacy I/O base may be zero.
        if !module.call(b"ioctl_identity", &[], &mut identity)
            || (!self.intel && identity[1] != 0x0b00)
        {
            return Err(SensorState::NoData);
        }
        let pci = identity[2] as u32;
        if (self.intel && pci & 0xffff != 0x8086) || (!self.intel && pci != 0x790b1022) {
            return Err(SensorState::Unsupported);
        }
        Ok(module)
    }
    pub(super) fn sample(&mut self, out: &mut Vec<MemoryTemperature>) -> Result<(), SensorState> {
        let now = Instant::now();
        let scan = self.next_scan.is_none_or(|at| at <= now);
        if self.addresses.is_empty() && !scan {
            return Err(SensorState::NoData);
        }
        let _bus =
            BusLock::acquire(Bus::Smbus, Duration::from_millis(10)).ok_or(SensorState::NoData)?;
        if self.bus.is_none() {
            self.next_scan = Some(now + RETRY);
            self.bus = Some(self.open()?);
        }
        let bus = self.bus.as_ref().ok_or(SensorState::NoData)?;
        // -1 is a query only. Never switch the AMD controller to another bus.
        if !self.intel && bus.read(b"ioctl_piix4_port_sel", &[u64::MAX]) != Some(0) {
            return Err(SensorState::NoData);
        }
        if scan {
            self.next_scan = Some(now + RETRY);
            self.addresses.clear();
            let base = self.sensor.base();
            for address in base..base + 8 {
                if now.elapsed() > Duration::from_millis(120) {
                    break;
                }
                if self.sensor.identify(bus, address).is_some() {
                    self.addresses.push(address)
                }
            }
        }
        for &address in &self.addresses {
            if now.elapsed() > Duration::from_millis(200) {
                break;
            }
            if let Some(celsius) = self.sensor.temperature(bus, address) {
                out.push(MemoryTemperature { address, celsius });
            }
        }
        if out.is_empty() {
            self.bus = None;
            self.addresses.clear();
            self.next_scan = Some(now + RETRY);
            return Err(SensorState::NoData);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    struct Mock(&'static [(u8, u64, u16)]);
    impl BusRead for Mock {
        fn read(&self, address: u8, command: u8, protocol: u64) -> Option<u16> {
            assert!(allowed(&[address.into(), 1, command.into(), protocol]));
            self.0
                .iter()
                .find(|&&(r, p, _)| r == command && p == protocol)
                .map(|x| x.2)
        }
    }
    #[test]
    fn fixed_transactions_and_temperature_endianness() {
        let bus = Mock(&[
            (0, WORD, 0x6200),
            (1, WORD, 0),
            (5, WORD, 0xa842),
            (6, WORD, 0x5400),
            (7, WORD, 0x0122),
        ]);
        assert!(Sensor::Tsod.identify(&bus, 0x18).is_some());
        assert_eq!(Sensor::Tsod.temperature(&bus, 0x18), Some(42.5));
        let spd = Mock(&[
            (0, WORD, 0x1851),
            (3, WORD, 0x2c80),
            (5, BYTE, 2),
            (2, BYTE, 0x10),
            (0x1a, BYTE, 0),
            (0x31, WORD, 0x02dc),
        ]);
        assert!(Sensor::Hub.identify(&spd, 0x51).is_some());
        assert_eq!(Sensor::Hub.temperature(&spd, 0x51), Some(45.75));
    }
    #[test]
    fn deny_unrelated_addresses_writes_shutdown_and_invalid_ids() {
        for bad in [
            [0x50, 0, 0x31, 3],
            [0x4f, 1, 0x31, 3],
            [0x50, 1, 0x31, 2],
            [0x18, 1, 4, 3],
            [0x18, 1, 0, 5],
        ] {
            assert!(!allowed(&bad));
        }
        assert!(
            Sensor::Hub
                .identify(&Mock(&[(0, WORD, 0xffff)]), 0x50)
                .is_none()
        );
        assert!(
            Sensor::Hub
                .temperature(&Mock(&[(0x1a, BYTE, 1)]), 0x50)
                .is_none()
        );
        assert!(
            Sensor::Tsod
                .temperature(&Mock(&[(1, WORD, 1)]), 0x18)
                .is_none()
        );
        assert!(
            Sensor::Hub
                .temperature(&Mock(&[(0x1a, BYTE, 0), (0x31, WORD, 0xffff)]), 0x50)
                .is_none()
        );
    }
}
