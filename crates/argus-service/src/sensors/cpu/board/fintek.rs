//! Fintek monitoring blocks. See Linux f71882fg and LibreHardwareMonitor
//! F718XX. Fan and voltage monitoring have independent start bits.
use super::{
    BoardMetric, MonitorIo, Readings, valid,
    wiring::{self, Vendor, rail_voltage},
};
use argus_core::hardware::BoardMetricKind as Kind;

pub(super) struct Profile {
    pub id: u16,
    pub name: &'static str,
    fans: usize,
    msi: bool,
}

pub(super) fn profile(id: u16) -> Option<Profile> {
    let (name, fans) = match id {
        0x0507 => ("F71858FG", 3),
        0x0903 => ("F71858AD", 3),
        0x0541 => ("F71882FG", 4),
        0x0601 => ("F71862FG", 3),
        0x0723 => ("F71889F", 3),
        0x0814 => ("F71869", 3),
        0x0901 => ("F71808E", 3),
        0x0909 => ("F71889ED", 3),
        0x1001 => ("F71808A", 3),
        0x1005 => ("F71889AD", 3),
        0x1007 => ("F71869A / F71811", 3),
        0x1106 => ("F71868A / F71878AD", 3),
        0x0581 => ("F8000", 4),
        0x0704 => ("F81865F", 2),
        0x1010 => ("F81866A", 3),
        0x1210 => ("F81768D", 3),
        0x1502 => ("F81966", 3),
        0x1806 => ("F81968", 3),
        _ => return None,
    };
    Some(Profile {
        id,
        name,
        fans,
        msi: false,
    })
}

impl Profile {
    pub(super) fn ldn(&self) -> u8 {
        if matches!(self.id, 0x0507 | 0x0903) {
            2
        } else {
            4
        }
    }

    pub(super) fn detect_wiring(&mut self) {
        if self.id == 0x1005
            && let Some((vendor, model)) = wiring::identity()
        {
            self.msi = msi_board(&vendor, &model);
        }
    }

    pub(super) fn read(&self, io: &impl MonitorIo) -> Option<Readings> {
        let start = io.read(0x01)?;
        if start & 4 != 0 || start & 3 == 0 {
            return None;
        }
        let mut result = Readings::default();
        if start & 2 != 0 {
            for (i, fan) in result.fans.iter_mut().take(self.fans).enumerate() {
                let reg = 0xa0 + i as u8 * 0x10;
                let count = u16::from_be_bytes([io.read(reg)?, io.read(reg + 1)?]);
                *fan = match count {
                    0x0fff => Some(0.),
                    1..=0x0ffe => valid(1_500_000. / f64::from(count), 0., 20_000.),
                    _ => None,
                };
            }
            if self.msi {
                result.headers[..3].copy_from_slice(&[
                    Some("CPU_FAN"),
                    Some("SYS_FAN1"),
                    Some("SYS_FAN2"),
                ]);
            }
        }
        if start & 1 != 0 {
            self.sensors(io, &mut result.metrics);
        }
        Some(result)
    }

    fn sensors(&self, io: &impl MonitorIo, out: &mut Vec<BoardMetric>) {
        // These parts use the same nine-input layout. No access to
        // reserved input 6 on the F71808E or to the fan control registers.
        if !matches!(
            self.id,
            0x0541 | 0x0601 | 0x0723 | 0x0814 | 0x0901 | 0x0909 | 0x1005 | 0x1007 | 0x1106
        ) {
            return;
        }
        let mut rail = |reg, kind, scale| {
            if let Some(raw @ 1..=254) = io.read(reg)
                && let Some(value) = rail_voltage(kind, f64::from(raw) * 0.008 * scale)
            {
                out.push(BoardMetric { kind, value });
            }
        };
        rail(0x20, Kind::Plus3v3Volts, 2.);
        rail(0x27, Kind::Standby3v3Volts, 2.);
        rail(0x28, Kind::BatteryVolts, 2.);
        if self.msi {
            rail(0x21, Kind::VcoreVolts, 1.);
            rail(0x23, Kind::Plus5Volts, 1. + 20. / 4.7);
            rail(0x24, Kind::Plus12Volts, 1. + 68. / 6.8);
            rail(0x25, Kind::DramVolts, 2.);
            if io.read(0x6f).is_some_and(|v| v & (1 << 3) == 0)
                && let Some(value) = io
                    .read(0x76)
                    .and_then(|v| valid(f64::from(v as i8), 1., 125.))
            {
                out.push(BoardMetric {
                    kind: Kind::MotherboardCelsius,
                    value,
                });
            }
        }
    }
}

// LibreHardwareMonitor's MS-7751 and MS-7672 groups. Match the whole
// product: board codes alone are shared with other products and revisions.
fn msi_board(vendor: &str, product: &str) -> bool {
    Vendor::from_smbios(vendor) == Some(Vendor::Msi)
        && matches!(
            product.trim().to_ascii_uppercase().as_str(),
            "Z77 MPOWER"
                | "Z77 MPOWER (MS-7751)"
                | "Z77A-GD65"
                | "Z77A-GD65 (MS-7751)"
                | "Z77A-GD65 GAMING"
                | "Z77A-GD65 GAMING (MS-7751)"
                | "Z77A-GD55"
                | "Z77A-GD55 (MS-7751)"
                | "Z77A-GD80"
                | "Z77A-GD80 (MS-7757)"
                | "Z68A-GD80"
                | "Z68A-GD80 (MS-7672)"
                | "P67A-GD80"
                | "P67A-GD80 (MS-7672)"
        )
}

#[cfg(test)]
mod tests;
