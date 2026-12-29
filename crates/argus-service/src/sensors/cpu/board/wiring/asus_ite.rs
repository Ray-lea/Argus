//! ASUS IT8655E/IT8665E sensor wiring. Only the selected board adds
//! external voltage dividers, thermistor roles and connector names.
use super::{BoardMetric, Vendor, identity, rail_voltage, valid};
use crate::sensors::cpu::board::{MonitorIo, Readings};
use argus_core::hardware::BoardMetricKind as Kind;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in super::super) enum Wiring {
    PrimeB350,
    TufB450M,
    PrimeB450,
    PrimeX370,
    CrosshairVi,
    TufB450,
    StrixB450,
    StrixX470I,
    Zenith,
}

pub(in super::super) fn detect(id: u16) -> Option<Wiring> {
    let (vendor, model) = identity()?;
    lookup(id, &vendor, &model)
}

fn lookup(id: u16, vendor: &str, model: &str) -> Option<Wiring> {
    if Vendor::from_smbios(vendor)? != Vendor::Asus {
        return None;
    }
    // frankcrawford/it87: PRIME B350-PLUS and PRIME B450-PLUS.
    // Other layouts: LibreHardwareMonitor SuperIOHardware, ITE group B.
    match (id, model.trim().to_ascii_uppercase().as_str()) {
        (0x8655, "PRIME B350-PLUS") => Some(Wiring::PrimeB350),
        (0x8655, "TUF B450M-PRO GAMING") => Some(Wiring::TufB450M),
        (0x8665, "PRIME B450-PLUS") => Some(Wiring::PrimeB450),
        (0x8665, "PRIME X370-PRO") => Some(Wiring::PrimeX370),
        (0x8665, "CROSSHAIR VI HERO") => Some(Wiring::CrosshairVi),
        (0x8665, "TUF GAMING B450-PLUS II") => Some(Wiring::TufB450),
        (0x8665, "TUF X470-PLUS GAMING" | "ROG STRIX B450-F GAMING") => Some(Wiring::StrixB450),
        (0x8665, "ROG STRIX X470-I GAMING") => Some(Wiring::StrixX470I),
        (0x8665, "ROG ZENITH EXTREME") => Some(Wiring::Zenith),
        _ => None,
    }
}

impl Wiring {
    fn headers(self) -> &'static [Option<&'static str>] {
        use Wiring::*;
        match self {
            PrimeB350 => &[Some("CPU_FAN"), Some("CHA_FAN1"), Some("CHA_FAN2")],
            // LHM #614 identifies the CPU and two chassis speeds, but
            // not which of the chassis headers is numbered first.
            TufB450M => &[Some("CPU_FAN")],
            // The board report confirms only 1, 2, 3 and 6.
            PrimeB450 => &[
                Some("CPU_FAN"),
                Some("CHA_FAN1"),
                Some("CHA_FAN2"),
                None,
                None,
                Some("AIO_PUMP"),
            ],
            TufB450 => &[
                Some("CPU_FAN"),
                Some("CHA_FAN1"),
                Some("CHA_FAN2"),
                Some("CHA_FAN3"),
                None,
                Some("AIO_PUMP"),
            ],
            PrimeX370 => &[
                Some("CPU_FAN"),
                Some("CHA_FAN1"),
                Some("CHA_FAN2"),
                Some("AIO_PUMP"),
                Some("CPU_OPT"),
                Some("W_PUMP+"),
            ],
            Zenith => &[
                Some("CPU_FAN"),
                Some("CHA_FAN1"),
                Some("CHA_FAN2"),
                Some("H_AMP"),
            ],
            StrixX470I => &[Some("CPU_FAN"), Some("CHA_FAN")],
            CrosshairVi | StrixB450 => &[Some("CPU_FAN")],
        }
    }

    pub(in super::super) fn read(self, io: &impl MonitorIo, enabled: u8, frame: &mut Readings) {
        use Wiring::*;

        let headers = self.headers();
        frame.headers[..headers.len()].copy_from_slice(headers);
        // PRIME B450-PLUS's external voltage assignments are tentative in
        // the published config. Its two ATX inputs can both read about 2 V.
        if self == PrimeB450 {
            return;
        }
        let mut voltage = |kind, index: u8, factor: f64| {
            if enabled & (1 << index) != 0
                && let Some(raw @ 1..=254) = io.read(0x20 + index)
                && let Some(value) = rail_voltage(kind, f64::from(raw) * 0.0109 * factor)
            {
                frame.metrics.push(BoardMetric { kind, value });
            }
        };
        voltage(Kind::Plus12Volts, 2, 6.);
        voltage(Kind::Plus5Volts, 3, 2.5);
        voltage(
            Kind::VcoreVolts,
            0,
            if matches!(self, CrosshairVi | Zenith) {
                2.
            } else {
                1.
            },
        );
        if self == CrosshairVi {
            voltage(Kind::DramVolts, 1, 2.);
            voltage(Kind::SocVolts, 4, 2.);
        }

        let mut temperature = |kind, input: u8| {
            if let Some(value) = io
                .read(0x29 + input)
                .and_then(|raw| valid(f64::from(raw as i8), 1., 125.))
            {
                frame.metrics.push(BoardMetric { kind, value });
            }
        };
        temperature(Kind::MotherboardCelsius, 1);
        // IT8665E uses six direct temperature inputs. The mux in 77h
        // used on other ITE families does not describe these inputs.
        match self {
            CrosshairVi | PrimeX370 => temperature(Kind::VrmCelsius, 2),
            StrixB450 => temperature(Kind::ChipsetCelsius, 2),
            StrixX470I => {
                temperature(Kind::Probe1Celsius, 2);
                temperature(Kind::VrmCelsius, 4);
            }
            Zenith => {
                temperature(Kind::CpuSocketCelsius, 2);
                temperature(Kind::VrmCelsius, 5);
            }
            PrimeB350 | PrimeB450 | TufB450 | TufB450M => {}
        }
    }
}

#[cfg(test)]
mod tests;
