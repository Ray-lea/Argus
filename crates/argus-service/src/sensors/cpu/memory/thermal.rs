//! Only JEDEC DIMM temperature and identity reads. No port changes, writes,
//! EEPROM page changes, enable commands, or general-purpose bus operations.
use super::{Dram, Identity, Module, RETRY};
use crate::platform::{
    dimm,
    locks::{Bus, BusLock},
};
use crate::sensors::guard::Probe;
use argus_core::hardware::{MemoryInfo, MemoryTemperature, SensorState};
use std::time::{Duration, Instant};

const I801: &[u8] = include_bytes!("../../../../vendor/pawnio/SmbusI801.bin");
const PIIX4: &[u8] = include_bytes!("../../../../vendor/pawnio/SmbusPIIX4.bin");
const BYTE: u64 = 2;
const WORD: u64 = 3;
/// How long a module's last temperature stands in for reads that fail:
/// another monitor holding the bus past our wait, the AMD controller on
/// another port, or a failed transfer. The CPU's readings ride out PCI
/// contention the same way, and a module's temperature changes slowly.
/// Transfers failing for longer close the bus until the next scan.
const HOLD: Duration = Duration::from_secs(10);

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

/// Intel processors of the server and HEDT platforms (X99, X299, W790 and
/// their Xeons): their memory modules hang off the memory controller's own
/// SMBus in the processor, not the chipset bus read here, so a scan of the
/// chipset bus finds none and is not made.
fn server_memory(model: u32) -> bool {
    matches!(
        model,
        // Haswell-E/EP, Broadwell-E/EP, Skylake-X/SP through Cooper Lake,
        // Xeon Phi, Ice Lake-SP, Sapphire, Emerald and Granite Rapids.
        0x3f | 0x4f | 0x55 | 0x57 | 0x85 | 0x6a | 0x6c | 0x8f | 0xcf | 0xad | 0xae
    )
}

/// Each module's last temperature, by address, and when it was read.
#[derive(Default)]
struct Held(Vec<(u8, Instant, f32)>);

impl Held {
    /// Records this sample's readings in `out`, then adds the last of the
    /// modules that gave none now and were read within `HOLD`.
    fn merge(&mut self, now: Instant, out: &mut Vec<MemoryTemperature>) {
        for reading in out.iter() {
            let held = (reading.address, now, reading.celsius);
            match self
                .0
                .iter_mut()
                .find(|(address, ..)| *address == reading.address)
            {
                Some(entry) => *entry = held,
                None => self.0.push(held),
            }
        }
        self.0
            .retain(|&(_, at, _)| now.saturating_duration_since(at) < HOLD);
        for &(address, _, celsius) in &self.0 {
            if !out.iter().any(|reading| reading.address == address) {
                out.push(MemoryTemperature { address, celsius });
            }
        }
        out.sort_by_key(|reading| reading.address);
    }
}

pub(super) struct Reader {
    intel: bool,
    sensor: Sensor,
    bus: Option<Module>,
    addresses: Vec<u8>,
    next_scan: Option<Instant>,
    /// Why there are no sensors to read until the next scan.
    absent: SensorState,
    /// Since when every transfer to the sensors found has failed.
    failing_since: Option<Instant>,
    held: Held,
}
impl Reader {
    pub(super) fn new(id: Identity, kind: Dram, info: &MemoryInfo) -> Option<Self> {
        if info.slots_used == 0
            || !matches!(
                (id.intel, id.family),
                (true, 6) | (false, 0x17 | 0x19 | 0x1a)
            )
            || (id.intel && server_memory(id.model))
        {
            return None;
        }
        // Clocked DIMMs and DDR5 CAMMs use the same SPD hub. Still verify
        // its exact ID, vendor, capabilities and revision before sampling.
        let sensor = match (kind, info.form_factor.as_deref()?) {
            (Dram::Ddr4, "DIMM" | "SODIMM") => Sensor::Tsod,
            (Dram::Ddr5, "DIMM" | "SODIMM" | "CUDIMM" | "CSODIMM" | "CAMM") => Sensor::Hub,
            _ => return None,
        };
        Some(Self {
            intel: id.intel,
            sensor,
            bus: None,
            addresses: Vec::new(),
            next_scan: None,
            absent: SensorState::NoData,
            failing_since: None,
            held: Held::default(),
        })
    }
    /// Opens the controller's module. The caller holds the PCI lock.
    fn open(&self) -> Result<Module, SensorState> {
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
    /// This sample's module temperatures, and those of modules read within
    /// `HOLD` that gave none now. Brief contention for the bus left the
    /// memory page and the monitors without one for a sample, and a single
    /// sample without any closed the bus for a minute.
    pub(super) fn sample(&mut self, out: &mut Vec<MemoryTemperature>) -> Result<(), SensorState> {
        let now = Instant::now();
        let read = self.read(now, out);
        self.finish(now, read, out)
    }

    /// Adds the readings that stand in (`Held`) to this sample's `read`.
    fn finish(
        &mut self,
        now: Instant,
        read: Result<(), SensorState>,
        out: &mut Vec<MemoryTemperature>,
    ) -> Result<(), SensorState> {
        self.held.merge(now, out);
        if out.is_empty() {
            read.and(Err(SensorState::NoData))
        } else {
            Ok(())
        }
    }

    /// Whether to scan for sensors now; why there are none to read until
    /// the next scan.
    fn due(&self, now: Instant) -> Result<bool, SensorState> {
        let scan = self.next_scan.is_none_or(|at| at <= now);
        if self.addresses.is_empty() && !scan {
            return Err(self.absent);
        }
        Ok(scan)
    }

    fn read(&mut self, now: Instant, out: &mut Vec<MemoryTemperature>) -> Result<(), SensorState> {
        let scan = self.due(now)?;
        // Opening the bus is recorded on disk (`guard`) before it is waited
        // for; without the record it is tried again at the next scan.
        if self.bus.is_none() && !crate::sensors::guard::admit(Probe::MemoryBus) {
            self.next_scan = Some(now + RETRY);
            self.absent = SensorState::Unsupported;
            return Err(self.absent);
        }
        let _bus =
            BusLock::acquire(Bus::Smbus, Duration::from_millis(10)).ok_or(SensorState::NoData)?;
        let bus = match self.bus.take() {
            Some(bus) => bus,
            None => {
                // A busy PCI lock only puts the opening off to the next sample.
                let _pci = super::PciGuard::acquire().ok_or(SensorState::NoData)?;
                // The record was cleared if the bus was waited for too long:
                // recorded again with the next sample.
                if !crate::sensors::guard::begin(Probe::MemoryBus) {
                    return Err(SensorState::NoData);
                }
                self.next_scan = Some(now + RETRY);
                self.open().inspect_err(|&state| self.absent = state)?
            }
        };
        // -1 is a query only. Never switch the AMD controller to another bus.
        if !self.intel && bus.read(b"ioctl_piix4_port_sel", &[u64::MAX]) != Some(0) {
            self.bus = Some(bus);
            return Err(SensorState::NoData);
        }
        let read = self.transfer(&bus, now, scan, out);
        // Without sensors to read the bus closes until the next scan.
        if !self.addresses.is_empty() {
            self.bus = Some(bus);
        }
        read
    }

    /// Scans for sensors when due, keeping those already found, then reads
    /// each. `now` is the sample's time; the budgets run from the call.
    fn transfer(
        &mut self,
        bus: &impl BusRead,
        now: Instant,
        scan: bool,
        out: &mut Vec<MemoryTemperature>,
    ) -> Result<(), SensorState> {
        let started = Instant::now();
        if scan {
            self.next_scan = Some(now + RETRY);
            let base = self.sensor.base();
            let mut complete = true;
            for address in base..base + 8 {
                if self.addresses.contains(&address) {
                    continue;
                }
                if started.elapsed() > Duration::from_millis(120) {
                    complete = false;
                    break;
                }
                if self.sensor.identify(bus, address).is_some() {
                    self.addresses.push(address)
                }
            }
            self.addresses.sort_unstable();
            if self.addresses.is_empty() {
                // No module answered as a sensor: none fitted, or the
                // firmware keeps them off the bus. A scan cut short may
                // find them next time.
                self.absent = if complete {
                    SensorState::Unsupported
                } else {
                    SensorState::NoData
                };
                return Err(self.absent);
            }
        }
        let before = out.len();
        for &address in &self.addresses {
            if started.elapsed() > Duration::from_millis(200) {
                break;
            }
            if let Some(celsius) = self.sensor.temperature(bus, address) {
                out.push(MemoryTemperature { address, celsius });
            }
        }
        if out.len() > before {
            self.failing_since = None;
            return Ok(());
        }
        let since = *self.failing_since.get_or_insert(now);
        if now.saturating_duration_since(since) >= HOLD {
            // Failing for longer than a reading stands in: drop the sensors,
            // and the bus with them, until the next scan.
            self.failing_since = None;
            self.addresses.clear();
            self.next_scan = Some(now + RETRY);
            self.absent = SensorState::NoData;
        }
        Err(SensorState::NoData)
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

    /// A DDR5 hub at 45.75 °C.
    const HUB: &[(u8, u64, u16)] = &[
        (0, WORD, 0x1851),
        (3, WORD, 0x2c80),
        (5, BYTE, 2),
        (2, BYTE, 0x10),
        (0x1a, BYTE, 0),
        (0x31, WORD, 0x02dc),
    ];

    /// Hubs at the addresses that answer now.
    struct Hubs(std::cell::Cell<&'static [u8]>);
    impl BusRead for Hubs {
        fn read(&self, address: u8, command: u8, protocol: u64) -> Option<u16> {
            self.0
                .get()
                .contains(&address)
                .then(|| Mock(HUB).read(address, command, protocol))?
        }
    }

    fn hub_reader() -> Reader {
        Reader {
            intel: false,
            sensor: Sensor::Hub,
            bus: None,
            addresses: Vec::new(),
            next_scan: None,
            absent: SensorState::NoData,
            failing_since: None,
            held: Held::default(),
        }
    }

    /// `Reader::sample` with `bus` in place of the controller, at `now`:
    /// the state and the addresses given.
    fn sample(reader: &mut Reader, bus: &Hubs, now: Instant) -> (Result<(), SensorState>, Vec<u8>) {
        let mut out = Vec::new();
        let read = reader
            .due(now)
            .and_then(|scan| reader.transfer(bus, now, scan, &mut out));
        let state = reader.finish(now, read, &mut out);
        (state, out.iter().map(|reading| reading.address).collect())
    }

    #[test]
    fn readings_stand_in_through_brief_failures_and_the_bus_closes_after_long_ones() {
        let both: &[u8] = &[0x51, 0x53];
        let bus = Hubs(both.into());
        let mut reader = hub_reader();
        let start = Instant::now();
        let mut at = |seconds, answer: &'static [u8]| {
            bus.0.set(answer);
            sample(&mut reader, &bus, start + Duration::from_secs(seconds))
        };
        assert_eq!(at(0, both), (Ok(()), both.to_vec()));
        // Another monitor's turn on the bus: the last readings stand in.
        assert_eq!(at(2, &[]), (Ok(()), both.to_vec()));
        assert_eq!(at(4, both), (Ok(()), both.to_vec()));
        // One module failing this time keeps its place too.
        assert_eq!(at(6, &[0x51]), (Ok(()), both.to_vec()));
        assert_eq!(at(7, &[]), (Ok(()), both.to_vec()));
        // Readings expire, but the modules found stay for a while longer,
        // and read at once when the bus answers again.
        assert_eq!(at(16, &[]), (Err(SensorState::NoData), vec![]));
        assert_eq!(at(17, both), (Ok(()), both.to_vec()));
        // Failing for longer than a reading stands in closes the bus until
        // the next scan, a minute on.
        assert_eq!(at(18, &[]), (Ok(()), both.to_vec()));
        assert_eq!(at(28, &[]), (Err(SensorState::NoData), vec![]));
        assert_eq!(at(29, both), (Err(SensorState::NoData), vec![]));
        assert_eq!(at(28 + 60, both), (Ok(()), both.to_vec()));
    }

    #[test]
    fn a_new_scan_keeps_the_modules_found_and_none_at_all_is_unsupported() {
        let bus = Hubs((&[0x51u8, 0x53][..]).into());
        let mut reader = hub_reader();
        let start = Instant::now();
        assert!(sample(&mut reader, &bus, start).0.is_ok());
        // A module not answering when the minute's scan comes round is
        // still read once it answers.
        bus.0.set(&[0x51]);
        assert_eq!(
            sample(&mut reader, &bus, start + RETRY),
            (Ok(()), vec![0x51])
        );
        bus.0.set(&[0x51, 0x53]);
        assert_eq!(reader.addresses, [0x51, 0x53]);
        let later = start + RETRY + Duration::from_secs(30);
        assert_eq!(sample(&mut reader, &bus, later).1, [0x51, 0x53]);

        // A whole scan without a sensor: there is none to read.
        let none = Hubs((&[][..]).into());
        let mut reader = hub_reader();
        let unsupported = Err(SensorState::Unsupported);
        assert_eq!(sample(&mut reader, &none, start).0, unsupported);
        let soon = start + Duration::from_secs(5);
        assert_eq!(sample(&mut reader, &none, soon).0, unsupported);
    }

    #[test]
    fn server_platforms_are_not_scanned_on_the_chipset_bus() {
        let info = MemoryInfo {
            slots_used: 4,
            form_factor: Some("DIMM".into()),
            ..Default::default()
        };
        let intel = |model| Identity {
            intel: true,
            family: 6,
            model,
            thermal: 0,
        };
        // Broadwell-E (X99), Skylake-X (X299), Sapphire Rapids (W790).
        for model in [0x4f, 0x55, 0x8f] {
            assert!(Reader::new(intel(model), Dram::Ddr4, &info).is_none());
        }
        // Coffee Lake and Raptor Lake desktops keep their scan.
        for model in [0x9e, 0xb7] {
            assert!(Reader::new(intel(model), Dram::Ddr4, &info).is_some());
        }
    }

    #[test]
    fn clocked_and_compression_modules_use_only_the_ddr5_hub() {
        let mut id = Identity {
            intel: true,
            family: 6,
            model: 0xc6,
            thermal: 0,
        };
        for form in ["CUDIMM", "CSODIMM", "CAMM"] {
            let mut info = MemoryInfo {
                slots_used: 1,
                form_factor: Some(form.into()),
                ..Default::default()
            };
            assert!(matches!(
                Reader::new(id, Dram::Ddr5, &info).unwrap().sensor,
                Sensor::Hub
            ));
            assert!(Reader::new(id, Dram::Ddr4, &info).is_none());
            assert!(Reader::new(id, Dram::Lp5, &info).is_none());
            info.slots_used = 0;
            assert!(Reader::new(id, Dram::Ddr5, &info).is_none());
        }
        let mut info = MemoryInfo {
            slots_used: 1,
            form_factor: Some("onboard".into()),
            ..Default::default()
        };
        assert!(Reader::new(id, Dram::Ddr5, &info).is_none());
        info.form_factor = Some("CUDIMM".into());
        id.model = 0x8f;
        assert!(Reader::new(id, Dram::Ddr5, &info).is_none());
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
