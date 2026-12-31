//! Physical input labels from LHM SuperIOHardware and lm-sensors configs.
//! Keep the board name and chip family together. Several MSI boards share
//! the same MS number, and the fifth fan can be the second chassis header.
use super::super::{
    BoardMetric,
    wiring::{Vendor, rail_voltage},
};
use super::{Family, MonitorIo, Profile, Readings, banked, valid};
use argus_core::hardware::BoardMetricKind as Kind;

#[derive(Clone, Copy)]
pub(super) enum Layout {
    AsusX58,
    Rampage,
    P5bE,
    P5e3,
    Aod,
    Usb3,
    G41,
    Am2,
    Neo,
    Platinum,
}

impl Profile {
    pub(super) fn configure(&mut self, manufacturer: &str, model: &str) -> bool {
        self.wiring = None;
        let Some(vendor) = Vendor::from_smbios(manufacturer) else {
            return true;
        };
        let name = model.trim().to_ascii_uppercase();
        self.wiring = Some(match (vendor, self.family, name.as_str()) {
            // lm-sensors explicitly warns that this board's ACPI firmware
            // accesses the same monitor without coordinating bank selection.
            (Vendor::Asus, _, "P5PE-VM") => return false,
            (Vendor::Asus, Family::Hg, "P6T" | "P6X58D-E" | "RAMPAGE II GENE") => Layout::AsusX58,
            (Vendor::Asus, Family::Hg, "RAMPAGE EXTREME") => Layout::Rampage,
            (Vendor::Asus, Family::Dh, "P5B-E") => Layout::P5bE,
            (Vendor::Asus, Family::Dh, "P5E3") => Layout::P5e3,
            (Vendor::Asrock, Family::Eh, "ASROCK AOD790GX/128M" | "AOD790GX/128M") => Layout::Aod,
            (Vendor::Asrock, Family::DhP, "880GMH/USB3") => Layout::Usb3,
            (Vendor::Asrock, Family::Dh, "G41C-GS") => Layout::G41,
            (Vendor::Asrock, Family::Eh, "AM2NF3-VSTA") => Layout::Am2,
            (Vendor::Msi, Family::Eh, "945P NEO2-F" | "945P NEO2-F (MS-7176)") => Layout::Neo,
            (Vendor::Msi, Family::Eh | Family::Dh, "975X PLATINUM" | "975X PLATINUM (MS-7246)") => {
                Layout::Platinum
            }
            _ => return true,
        });
        true
    }

    pub(super) fn sensors(&self, io: &impl MonitorIo, vbat: u8, data: &mut Readings) {
        let read = |reg| banked::byte(io, reg);
        let mut voltage = |kind, reg, step: f64| {
            if let Some(raw @ 1..=254) = read(reg)
                && let Some(value) = rail_voltage(kind, f64::from(raw) * step)
            {
                data.metrics.push(BoardMetric { kind, value });
            }
        };
        let battery = vbat != 0xff && vbat & 1 != 0;
        if self.family == Family::Uh {
            // W83627UHG uses 5VCC and a different VBAT divider.
            voltage(Kind::Plus5Volts, 0x23, 0.03424);
            if battery {
                voltage(Kind::BatteryVolts, 0x551, 0.034);
            }
            return;
        }
        if !matches!(self.wiring, Some(Layout::P5bE | Layout::P5e3)) {
            voltage(Kind::AvccVolts, 0x22, 0.016);
            voltage(Kind::Standby3v3Volts, 0x550, 0.016);
            if battery {
                voltage(Kind::BatteryVolts, 0x551, 0.016);
            }
        }
        let main = if matches!(self.wiring, Some(Layout::Aod)) {
            0x24
        } else {
            0x23
        };
        voltage(Kind::Plus3v3Volts, main, 0.016);
        let Some(board) = self.wiring else { return };
        voltage(Kind::VcoreVolts, 0x20, 0.008);
        if let Some([(five, m5), (twelve, m12)]) = board.atx() {
            voltage(Kind::Plus5Volts, five, 0.008 * m5);
            voltage(Kind::Plus12Volts, twelve, 0.008 * m12);
        }
        let kind = if matches!(board, Layout::G41) {
            Kind::ChipsetCelsius
        } else {
            Kind::MotherboardCelsius
        };
        if let Some(raw @ 1..=125) = read(0x27) {
            data.metrics.push(BoardMetric {
                kind,
                value: f32::from(raw),
            });
        }
        // CPUTIN is the external sensor only when it is enabled and
        // hasn't been replaced by a digital PECI source.
        if !matches!(self.family, Family::Eh) && read(0x49).is_none_or(|v| v & 7 != 0) {
            return;
        }
        if read(0x152).is_some_and(|v| v & 1 == 0)
            && let Some(raw @ 1..=125) = read(0x150)
            && let Some(bits) = io.read(0x51)
            && let Some(value) = valid(f64::from(raw) + f64::from(bits >> 7) * 0.5, 1., 125.)
        {
            data.metrics.push(BoardMetric {
                kind: Kind::CpuSocketCelsius,
                value,
            });
        }
    }
}

impl Layout {
    pub(super) fn headers(self) -> [Option<&'static str>; 5] {
        let cpu = Some("CPU_FAN");
        let chassis = Some("CHA_FAN");
        let power = Some("PWR_FAN");
        match self {
            Self::AsusX58 | Self::Rampage => [
                Some("CHA_FAN1"),
                cpu,
                power,
                Some("CHA_FAN2"),
                Some("CHA_FAN3"),
            ],
            Self::P5bE => [Some("CHA_FAN1"), cpu, None, None, Some("CHA_FAN2")],
            Self::P5e3 | Self::Am2 => [chassis, cpu, None, None, None],
            Self::Aod => [cpu, chassis, None, None, None],
            Self::Usb3 => [chassis, cpu, power, None, None],
            Self::G41 => [power, cpu, chassis, None, None],
            Self::Neo => [None, cpu, None, None, None],
            Self::Platinum => [power, cpu, Some("NB_FAN"), Some("SYS_FAN"), None],
        }
    }

    fn atx(self) -> Option<[(u16, f64); 2]> {
        Some(match self {
            Self::AsusX58 => [(0x24, 3.), (0x21, 1. + 11.5 / 1.91)],
            Self::Rampage => [(0x24, 3.), (0x21, 7.)],
            Self::P5bE => [(0x25, 3.2), (0x21, 6.6)],
            Self::P5e3 => [(0x25, 3.), (0x21, 7.)],
            Self::Aod | Self::Usb3 | Self::G41 => [(0x25, 3.), (0x26, 6.6)],
            Self::Am2 => [(0x552, 3.2), (0x26, 6.6)],
            Self::Neo => [(0x26, 3.2), (0x21, 6.6)],
            // Both external inputs are explicitly marked uncertain.
            Self::Platinum => return None,
        })
    }
}
