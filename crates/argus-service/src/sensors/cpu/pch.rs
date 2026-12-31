//! Intel PCH (chipset) temperature through the read-only IntelPCHThermal
//! module. The module picks the register itself and takes no input; it
//! returns the raw register and which of its two layouts it read.
use argus_core::hardware::{BoardMetric, BoardMetricKind, CpuSensors, SensorState};

use super::{Module, valid};

const BLOB: &[u8] = include_bytes!("../../../vendor/pawnio/IntelPCHThermal.bin");

/// The thermal PCI function's BAR0 register (Linux `intel_pch_thermal`):
/// bits 8:0 in 0.5 °C steps from −50 °C.
const ROUTE_THERMAL_BAR: u64 = 1;
/// The PWRM window at `PWRMBASE + 0x1560` of recent client PCHs (Intel 500
/// series PCH datasheet 4.3.58): bit 9 marks a valid sample, bits 8:0 hold a
/// signed whole °C.
const ROUTE_PWRM: u64 = 2;

#[derive(Default)]
pub(super) struct Pch {
    module: Option<Module>,
    attempted: bool,
}

impl Pch {
    pub fn sample(&mut self, frame: &mut CpuSensors) {
        if !self.attempted {
            self.attempted = true;
            // Recorded on disk first (`guard`): it reads chipset registers.
            // It waits for no bus, so it begins at once.
            use crate::sensors::guard::{Probe, admit, begin};
            if !admit(Probe::ChipsetThermal) || !begin(Probe::ChipsetThermal) {
                return;
            }
            // The module refuses to load without a supported chipset; that is
            // final for this machine, so loading is tried once.
            self.module = Module::open(BLOB)
                .inspect_err(|state| {
                    if *state != SensorState::ModuleRejected {
                        argus_core::diagnostics::warn("PCH thermal module", format!("{state:?}"));
                    }
                })
                .ok();
        }
        let Some(module) = &self.module else { return };
        let mut out = [0u64; 2];
        if !module.call(b"ioctl_read_raw", &[], &mut out) {
            return;
        }
        if let Some(value) = celsius(out[0], out[1]) {
            publish(frame, value);
        }
    }
}

// Board sampling runs first. Prefer the direct PCH reading when available.
fn publish(frame: &mut CpuSensors, value: f32) {
    let kind = BoardMetricKind::ChipsetCelsius;
    if let Some(metric) = frame.board_metrics.iter_mut().find(|m| m.kind == kind) {
        metric.value = value;
    } else {
        frame.board_metrics.push(BoardMetric { kind, value });
    }
}

/// The temperature in `raw` as read through `route`; none for an invalid or
/// implausible sample or a layout this does not know.
fn celsius(raw: u64, route: u64) -> Option<f32> {
    let value = match route {
        ROUTE_THERMAL_BAR => f64::from((raw & 0x1ff) as u16) * 0.5 - 50.,
        ROUTE_PWRM if raw & (1 << 9) != 0 => f64::from(((raw as u16) << 7) as i16 >> 7),
        _ => return None,
    };
    // A bus fill value or an unpowered sensor reads at the ends of the scale.
    valid(value, 1., 125.)
}

#[cfg(test)]
pub(super) fn fuzz(raw: u64) {
    for route in [ROUTE_THERMAL_BAR, ROUTE_PWRM, raw] {
        std::hint::black_box(celsius(raw, route));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn direct_pch_replaces_only_the_chipset_reading() {
        let mut frame = CpuSensors::default();
        frame.board_metrics.push(BoardMetric {
            kind: BoardMetricKind::VrmCelsius,
            value: 47.,
        });
        publish(&mut frame, 38.);
        publish(&mut frame, 41.);
        assert_eq!(frame.board_metrics.len(), 2);
        assert_eq!(frame.board_metrics[0].value, 47.);
        assert_eq!(frame.board_metrics[1].value, 41.);
    }

    #[test]
    fn both_layouts_decode_and_invalid_samples_are_dropped() {
        // Thermal BAR: 0x0B4 = 180 half degrees from −50 °C.
        assert_eq!(celsius(0xb4, ROUTE_THERMAL_BAR), Some(40.));
        assert_eq!(celsius(0xfe00 | 0xb4, ROUTE_THERMAL_BAR), Some(40.));
        assert_eq!(celsius(0, ROUTE_THERMAL_BAR), None);
        // PWRM: valid bit 9 and a signed 9-bit whole °C.
        assert_eq!(celsius((1 << 9) | 48, ROUTE_PWRM), Some(48.));
        assert_eq!(celsius(48, ROUTE_PWRM), None);
        assert_eq!(celsius((1 << 9) | 0x1fb, ROUTE_PWRM), None, "−5 °C");
        assert_eq!(celsius(0xffff_ffff, ROUTE_PWRM), None);
        assert_eq!(celsius((1 << 9) | 48, 3), None);
    }
}
