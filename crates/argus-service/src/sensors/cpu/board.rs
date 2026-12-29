//! Super I/O detection, sampling policy and stable hardware channel numbers.
//! Each controller owns its register map. Only the bank 4 Nuvoton counters
//! use the temporary monitoring I/O latch.
mod config;
mod ite;
mod nct668x;
mod nct67xx;
mod wiring;

use std::time::{Duration, Instant};

use argus_core::hardware::{BoardMetric, CpuFanReading, CpuSensors};

use self::config::detect;
use super::{Module, valid};
use crate::platform::locks::{Bus, BusLock};
use crate::sensors::guard::Probe;

const BLOB: &[u8] = include_bytes!("../../../vendor/pawnio/LpcIO.bin");

struct IsaGuard;
impl IsaGuard {
    fn acquire() -> Option<BusLock> {
        BusLock::acquire(Bus::IsaSuperIo, Duration::from_millis(20))
    }
}

fn write_port(module: &Module, port: u16, value: u8) -> bool {
    module.call(b"ioctl_pio_outb", &[port as u64, value as u64], &mut [])
}
fn read_port(module: &Module, port: u16) -> Option<u8> {
    module
        .read(b"ioctl_pio_inb", &[port as u64])
        .and_then(|v| u8::try_from(v).ok())
}

enum Monitor {
    Ite(ite::Profile),
    Nct67xx(nct67xx::Profile),
    Nct668x(nct668x::Profile),
}

struct Chip {
    module: Module,
    port: u16,
    base: u16,
    monitor: Monitor,
}

enum SampleError {
    /// The monitor could not be opened. Retry at the next sample.
    Setup,
    /// Reading or restoring a selector failed. Back off before retrying.
    Read,
}

/// Only the selectors and data port within the verified monitoring BAR.
trait MonitorIo {
    fn index(&self, value: u8) -> bool;
    fn data(&self) -> Option<u8>;
    fn bank(&self, value: u8) -> bool;
    fn page(&self, value: u8) -> bool;

    fn read(&self, register: u8) -> Option<u8> {
        if !self.index(register) {
            return None;
        }
        self.data()
    }

    fn select_bank(&self, register: u8, value: u8) -> bool {
        self.index(register) && self.bank(value)
    }
}

struct Ports<'a> {
    module: &'a Module,
    base: u16,
}

impl MonitorIo for Ports<'_> {
    fn index(&self, value: u8) -> bool {
        write_port(self.module, self.base + 5, value)
    }
    fn data(&self) -> Option<u8> {
        read_port(self.module, self.base + 6)
    }
    fn bank(&self, value: u8) -> bool {
        write_port(self.module, self.base + 6, value)
    }
    fn page(&self, value: u8) -> bool {
        write_port(self.module, self.base + 4, value)
    }
}

impl Chip {
    fn read(&self) -> Result<(&'static str, Readings), SampleError> {
        let io = Ports {
            module: &self.module,
            base: self.base,
        };
        Ok(match &self.monitor {
            Monitor::Ite(chip) => (chip.name, chip.read(&io).ok_or(SampleError::Read)?),
            Monitor::Nct668x(chip) => (chip.name, chip.read(&io).ok_or(SampleError::Read)?),
            Monitor::Nct67xx(chip) if chip.uses_latch() => (
                chip.name,
                config::with_monitor_access(&self.module, self.port, || chip.read(&io))?,
            ),
            Monitor::Nct67xx(chip) => (chip.name, chip.read(&io).ok_or(SampleError::Read)?),
        })
    }
}

#[derive(Default)]
struct Readings {
    fans: [Option<f32>; u16::BITS as usize],
    metrics: Vec<BoardMetric>,
}

impl Readings {
    fn publish(self, frame: &mut CpuSensors, seen: &mut u16) {
        frame.board_metrics.extend(self.metrics);
        for (index, rpm) in self.fans.into_iter().enumerate() {
            let Some(rpm) = rpm else { continue };
            if rpm > 0.0 {
                *seen |= 1 << index;
            }
            if *seen & (1 << index) != 0 {
                frame.board_fans.push(CpuFanReading {
                    channel: index as u8,
                    rpm,
                });
            }
        }
    }
}

#[derive(Default)]
pub(super) struct Board {
    chip: Option<Chip>,
    seen: u16,
    attempted: bool,
    failed_at: Option<Instant>,
    /// The ID of a chip that answered and is not supported.
    unknown: Option<u16>,
    failure: Option<argus_core::hardware::BoardProbeFailure>,
}
impl Board {
    pub fn sample(&mut self, frame: &mut CpuSensors) {
        frame.unknown_board_chip = self.unknown;
        frame.board_probe_failure = self.failure;
        // Detection is recorded on disk (`guard`) before the bus is waited
        // for; without the record it is not tried in this process.
        if !self.attempted && !crate::sensors::guard::admit(Probe::SuperIo) {
            self.attempted = true;
        }
        let Some(_isa) = IsaGuard::acquire() else {
            return;
        };
        if self.chip.is_none() && !self.attempted {
            // The record was cleared if the bus was waited for too long:
            // recorded again with the next sample.
            if !crate::sensors::guard::begin(Probe::SuperIo) {
                return;
            }
            self.attempted = true;
            self.chip = detect(&mut self.unknown, &mut self.failure);
            if let Some(chip) = &self.chip {
                self.unknown = match &chip.monitor {
                    Monitor::Nct668x(profile) => profile.missing_fans(),
                    _ => None,
                };
                self.failure = self
                    .unknown
                    .map(|_| argus_core::hardware::BoardProbeFailure::NoInputs);
            }
            frame.unknown_board_chip = self.unknown;
            frame.board_probe_failure = self.failure;
        }
        if self
            .failed_at
            .is_some_and(|at| at.elapsed() < Duration::from_secs(30))
        {
            return;
        }
        let Some(chip) = &self.chip else { return };
        let (name, readings) = match chip.read() {
            Ok(sample) => sample,
            Err(SampleError::Setup) => return,
            Err(SampleError::Read) => {
                self.failed_at = Some(Instant::now());
                return;
            }
        };
        frame.board_sensor = Some(name.into());
        readings.publish(frame, &mut self.seen);
        self.failed_at = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};

    pub(super) struct BankedIo<F> {
        selector: u8,
        index: Cell<u8>,
        pub bank: Cell<u8>,
        pub writes: RefCell<Vec<u8>>,
        read: F,
    }

    impl<F: Fn(u16) -> Option<u8>> BankedIo<F> {
        pub fn new(selector: u8, bank: u8, read: F) -> Self {
            Self {
                selector,
                index: 0.into(),
                bank: bank.into(),
                writes: RefCell::default(),
                read,
            }
        }
    }

    impl<F: Fn(u16) -> Option<u8>> MonitorIo for BankedIo<F> {
        fn index(&self, value: u8) -> bool {
            self.index.set(value);
            true
        }
        fn data(&self) -> Option<u8> {
            let index = self.index.get();
            if index == self.selector {
                return Some(self.bank.get());
            }
            let bank = match self.selector {
                0x4e => self.bank.get(),
                0x06 => (self.bank.get() >> 5) & 3,
                _ => unreachable!(),
            };
            (self.read)(u16::from_be_bytes([bank, index]))
        }
        fn bank(&self, value: u8) -> bool {
            assert_eq!(self.index.get(), self.selector);
            self.writes.borrow_mut().push(value);
            self.bank.set(value);
            true
        }
        fn page(&self, _: u8) -> bool {
            panic!("banked chip used the EC page port")
        }
    }

    #[test]
    fn sparse_fans_keep_their_number_and_only_report_stops_after_spinning() {
        let mut seen = 0;
        for (rpm, expected) in [
            (Some(0.), None),
            (Some(900.), Some(900.)),
            (None, None),
            (Some(0.), Some(0.)),
        ] {
            let mut frame = CpuSensors::default();
            let mut readings = Readings::default();
            readings.fans[0] = Some(0.);
            readings.fans[15] = rpm;
            readings.publish(&mut frame, &mut seen);
            assert_eq!(frame.board_fans.len(), usize::from(expected.is_some()));
            assert_eq!(
                frame.board_fans.first().map(|f| (f.channel, f.rpm)),
                expected.map(|rpm| (15, rpm))
            );
        }
    }
}
