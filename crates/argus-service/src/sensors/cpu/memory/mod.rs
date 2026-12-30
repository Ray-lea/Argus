//! Fixed memory diagnostics. Nothing from the caller
//! selects a bus, DIMM, register, transfer size or access mode.
mod amd;
mod intel;
mod intel_server;
pub(super) mod thermal;

use super::{Identity, Module, PciGuard};
use argus_core::hardware::{MemorySensors, MemoryTiming, SensorState};
use std::time::{Duration, Instant};

const INTEL: &[u8] = include_bytes!("../../../../vendor/pawnio/IntelMCHBAR.bin");
// Bind only after the signed IntelServerIMC module is available upstream.
const INTEL_SERVER: Option<&[u8]> = None;
const RETRY: Duration = Duration::from_secs(60);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Dram {
    Ddr3,
    Ddr4,
    Ddr5,
    Lp3,
    Lp4,
    Lp5,
}
impl Dram {
    fn from_name(s: &str) -> Option<Self> {
        Some(match s {
            "DDR3" => Self::Ddr3,
            "DDR4" => Self::Ddr4,
            "DDR5" => Self::Ddr5,
            "LPDDR3" => Self::Lp3,
            "LPDDR4" => Self::Lp4,
            "LPDDR5" => Self::Lp5,
            _ => return None,
        })
    }
}

#[derive(Clone, Copy)]
enum Controller {
    IntelServer(&'static [u8]),
    Intel(intel::Layout),
    Amd,
}
impl Controller {
    fn detect(id: Identity, kind: Dram) -> Option<Self> {
        if id.intel && id.family == 6 {
            if id.model == 0x3f && kind == Dram::Ddr3 {
                return INTEL_SERVER.map(Self::IntelServer);
            }
            return intel::Layout::detect(id.model, kind).map(Self::Intel);
        }
        if !id.intel && amd::supported(id.family, id.model, kind) {
            Some(Self::Amd)
        } else {
            None
        }
    }
}

fn valid(v: u16, min: u16, max: u16) -> Option<u16> {
    (min..=max).contains(&v).then_some(v)
}
fn checked(mut t: MemoryTiming, kind: Dram) -> Option<MemoryTiming> {
    let floor = match kind {
        Dram::Ddr3 | Dram::Lp3 => 4,
        Dram::Ddr4 => 6,
        Dram::Ddr5 => 16,
        Dram::Lp4 | Dram::Lp5 => 4,
    };
    valid(t.cl, floor, 128)?;
    valid(t.rp, 4, 128)?;
    valid(t.rcd, 4, 128)?;
    valid(t.ras, 10, 256)?;
    t.cwl = t.cwl.and_then(|v| valid(v, 3, 128));
    t.rcd_wr = t.rcd_wr.and_then(|v| valid(v, 4, 128));
    t.faw = t.faw.and_then(|v| valid(v, 4, 192));
    t.rrd_s = t.rrd_s.and_then(|v| valid(v, 2, 64));
    t.rrd_l = t.rrd_l.and_then(|v| valid(v, 2, 64));
    t.rfc = t.rfc.and_then(|v| valid(v, 16, 8190));
    t.refi = t.refi.filter(|&v| (64..=262143).contains(&v));
    t.rc = t.rc.filter(|&v| v >= t.ras && v < 255);
    Some(t)
}

struct Reader {
    controller: Option<Controller>,
    kind: Dram,
    module: Option<Module>,
    retry_at: Option<Instant>,
    temperatures: Option<thermal::Reader>,
}
impl Reader {
    fn new() -> Option<Self> {
        let id = Identity::current()?;
        let cpu = argus_core::hardware::cpu_info();
        if cpu.sockets != 1 {
            return None;
        }
        let info = argus_core::hardware::memory_info();
        let kind = Dram::from_name(info.kind.as_deref()?)?;
        let controller = Controller::detect(id, kind);
        let temperatures = thermal::Reader::new(id, kind, &info);
        Some(Self {
            controller,
            kind,
            module: None,
            retry_at: None,
            temperatures,
        })
    }
    fn controller_sample(&mut self, frame: &mut MemorySensors) -> Result<(), SensorState> {
        let c = self.controller.ok_or(SensorState::Unsupported)?;
        if self.retry_at.is_some_and(|at| Instant::now() < at) {
            return Err(SensorState::NoData);
        }
        // Serialize opening (which reads PCI configuration) and each SMN
        // selector/data transaction with the other hardware readers.
        let _pci = PciGuard::acquire().ok_or(SensorState::NoData)?;
        if self.module.is_none() {
            let blob = match c {
                Controller::IntelServer(blob) => blob,
                Controller::Intel(_) => INTEL,
                Controller::Amd => super::AMD_ZEN,
            };
            self.module = Some(
                Module::open(blob).inspect_err(|_| self.retry_at = Some(Instant::now() + RETRY))?,
            );
        }
        let module = self.module.as_ref().ok_or(SensorState::NoData)?;
        match c {
            Controller::IntelServer(_) => intel_server::sample(frame, |name, input, output| {
                module.call(name, input, output)
            }),
            Controller::Intel(layout) => {
                frame.timings = intel::sample(layout, self.kind, |offset, wide| {
                    let name: &[u8] = if wide {
                        b"ioctl_read_qword"
                    } else {
                        b"ioctl_read_dword"
                    };
                    module.read(name, &[offset.into()])
                })
            }
            Controller::Amd => frame.timings = amd::sample(self.kind, |offset| module.smn(offset)),
        };
        if frame.timings.is_empty() && frame.temperatures.is_empty() {
            self.module = None;
            self.retry_at = Some(Instant::now() + Duration::from_secs(10));
            return Err(SensorState::NoData);
        }
        Ok(())
    }
    fn sample(&mut self) -> MemorySensors {
        let mut frame = MemorySensors::default();
        let result = self.controller_sample(&mut frame);
        if let (Some(Controller::IntelServer(_)), Some(module)) = (self.controller, &self.module) {
            intel_server::tsod::update(module, &mut frame.temperatures);
        }
        frame.timing_state = if frame.timings.is_empty() {
            result.err().unwrap_or(SensorState::NoData)
        } else {
            SensorState::Ready
        };
        frame.temperature_state = match self.temperatures.as_mut() {
            None if matches!(self.controller, Some(Controller::IntelServer(_))) => {
                if frame.temperatures.is_empty() {
                    result.err().unwrap_or(SensorState::NoData)
                } else {
                    SensorState::Ready
                }
            }
            Some(t) => t
                .sample(&mut frame.temperatures)
                .err()
                .unwrap_or(SensorState::Ready),
            None => SensorState::Unsupported,
        };
        frame
    }
}

#[derive(Default)]
pub(in crate::sensors) struct Source {
    reader: Option<Reader>,
    attempted: bool,
}
impl crate::snapshot::Source for Source {
    type Value = MemorySensors;
    fn read(&mut self) -> MemorySensors {
        if !self.attempted {
            self.attempted = true;
            self.reader = Reader::new();
        }
        self.reader
            .as_mut()
            .map(Reader::sample)
            .unwrap_or_else(|| MemorySensors {
                timing_state: SensorState::Unsupported,
                temperature_state: SensorState::Unsupported,
                ..Default::default()
            })
    }
    fn idle(&mut self) {
        *self = Self::default()
    }
}

/// Memory controllers that answer any register with anything.
#[cfg(test)]
pub(super) fn fuzz(model: u32, mut next: impl FnMut() -> Option<u64>) {
    for kind in [
        Dram::Ddr3,
        Dram::Ddr4,
        Dram::Ddr5,
        Dram::Lp3,
        Dram::Lp4,
        Dram::Lp5,
    ] {
        let mut kept = std::collections::BTreeMap::new();
        std::hint::black_box(amd::sample(kind, |at| {
            *kept.entry(at).or_insert_with(|| next().map(|v| v as u32))
        }));
        if let Some(layout) = intel::Layout::detect(model, kind) {
            std::hint::black_box(intel::sample(layout, kind, |_, wide| {
                next().map(|v| if wide { v } else { v & 0xffff_ffff })
            }));
        }
    }
}
