//! Board inputs with fixed wiring only. ASRock's P55 Deluxe also has a
//! multiplexed third tachometer whose selection would require GPIO writes.
use crate::sensors::cpu::board::{
    BoardMetric, MonitorIo, Readings,
    wiring::{Vendor, identity, rail_voltage},
};
use argus_core::hardware::BoardMetricKind as Kind;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in super::super) enum Wiring {
    M2n,
    M3a,
    M4a,
    M5a,
    M5aPro,
    P55,
}

impl Wiring {
    pub(in super::super) fn detect(id: u16) -> Option<Self> {
        let (vendor, name) = identity()?;
        Self::lookup(id, &vendor, &name)
    }

    pub(super) fn lookup(id: u16, vendor: &str, name: &str) -> Option<Self> {
        match (
            Vendor::from_smbios(vendor)?,
            id,
            name.trim().to_ascii_uppercase().as_str(),
        ) {
            (Vendor::Asus, 0x8716, "M2N-SLI DELUXE") => Some(Self::M2n),
            (Vendor::Asus, 0x8712, "M3A78-CM") => Some(Self::M3a),
            (Vendor::Asus, 0x8720, "M4A79XTD EVO") => Some(Self::M4a),
            (Vendor::Asus, 0x8721, "M5A97") => Some(Self::M5a),
            (Vendor::Asus, 0x8721, "M5A97 PRO") => Some(Self::M5aPro),
            (Vendor::Asrock, 0x8720, "P55 DELUXE") => Some(Self::P55),
            _ => None,
        }
    }

    fn headers(self) -> &'static [Option<&'static str>] {
        match self {
            Self::M2n => &[Some("CPU_FAN"), Some("CHA_FAN1"), Some("PWR_FAN")],
            Self::M3a | Self::M5aPro => &[Some("CPU_FAN"), Some("CHA_FAN"), Some("PWR_FAN")],
            Self::M4a => &[Some("CPU_FAN"), Some("CHA_FAN1"), Some("CHA_FAN2")],
            Self::M5a => &[
                Some("CPU_FAN"),
                Some("CHA_FAN1"),
                Some("CHA_FAN2"),
                None,
                Some("PWR_FAN"),
            ],
            Self::P55 => &[Some("CPU_FAN"), Some("CHA_FAN1")],
        }
    }
}

pub(super) fn append(id: u16, board: Option<Wiring>, io: &impl MonitorIo, frame: &mut Readings) {
    let internal = matches!(id, 0x8606 | 0x8721 | 0x8785);
    if board.is_none() && !internal {
        return;
    }
    let enabled = io.read(0x50).unwrap_or_default();
    let mut rail = |kind, index: u8, step: f64| {
        if index < 8 && enabled & (1 << index) == 0 {
            return;
        }
        if let Some(raw @ 1..=254) = io.read(if index == 9 { 0x2f } else { 0x20 + index })
            && let Some(value) = rail_voltage(kind, f64::from(raw) * step)
        {
            frame.metrics.push(BoardMetric { kind, value });
        }
    };
    if internal {
        rail(Kind::Standby3v3Volts, 7, 0.024);
        if id == 0x8606 {
            rail(Kind::AvccVolts, 9, 0.024);
        }
    }
    let Some(board) = board else { return };
    let headers = board.headers();
    frame.headers[..headers.len()].copy_from_slice(headers);
    match board {
        Wiring::M2n => {
            rail(Kind::VcoreVolts, 0, 0.016);
            rail(Kind::Plus5Volts, 3, 0.016 * 1.68);
            rail(Kind::Plus12Volts, 4, 0.016 * 4.);
        }
        Wiring::M3a => {
            rail(Kind::VcoreVolts, 0, 0.016);
            rail(Kind::Plus3v3Volts, 2, 0.016);
            rail(Kind::Plus12Volts, 4, 0.016 * 3.8);
            rail(Kind::Plus5Volts, 5, 0.016 * 3.2);
        }
        Wiring::M4a => rail(Kind::Plus5Volts, 3, 0.016 * 1.68),
        Wiring::M5a | Wiring::M5aPro => {
            rail(Kind::Plus12Volts, 0, 0.012 * 515. / 120.);
            rail(Kind::Plus5Volts, 1, 0.012 * 215. / 120.);
            rail(Kind::VcoreVolts, 2, 0.012);
        }
        Wiring::P55 => {
            rail(Kind::VcoreVolts, 0, 0.016);
            rail(Kind::Plus3v3Volts, 2, 0.016);
            rail(Kind::Plus12Volts, 4, 0.016 * 4.);
            rail(Kind::Plus5Volts, 5, 0.016 * 1.68);
        }
    }
    // Temperature input 2 must be a diode or thermistor, not a
    // reassigned digital temperature from the processor.
    if let Some(select) = io.read(0x51)
        && select != 0xff
        && select & 0x12 != 0
        && !(id == 0x8721 && select >> 6 == 2)
        && let Some(raw @ 1..=125) = io.read(0x2a)
    {
        frame.metrics.push(BoardMetric {
            kind: Kind::MotherboardCelsius,
            value: f32::from(raw),
        });
    }
}
