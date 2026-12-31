//! Supply pins with internal 1:1 dividers. Only used when there is no
//! board profile. No inference from the magnitude of a VIN or thermistor.
use super::{Layout, Profile};
use crate::sensors::cpu::board::wiring::rail_voltage;
use crate::sensors::cpu::valid;
use argus_core::hardware::{BoardMetric, BoardMetricKind as Kind};

pub(super) fn read(chip: &Profile, byte: impl Fn(u16) -> Option<u8>) -> Vec<BoardMetric> {
    // (3VCC, 3VSB, VBAT, VBAT control, optional analog supply).
    let (main, standby, battery, control, analog) = match chip.layout {
        Layout::Nct610x => (0x303, 0x307, 0x308, 0x318, Some((0x302, Kind::AvccVolts))),
        Layout::Nct6775 | Layout::Nct6776 => {
            (0x23, 0x550, 0x551, 0x5d, Some((0x22, Kind::AvccVolts)))
        }
        Layout::Bank4(_) => {
            // 0x482 has different analog supply labels across revisions.
            let analog =
                matches!(chip.id, 0xd423 | 0xd42b | 0xd802).then_some((0x482, Kind::AvsbVolts));
            (0x483, 0x487, 0x488, 0x5d, analog)
        }
    };

    let mut values = Vec::with_capacity(5);
    let mut rail = |reg, kind| {
        if let Some(raw @ 1..=254) = byte(reg)
            && let Some(value) = rail_voltage(kind, f64::from(raw) * 0.016)
        {
            values.push(BoardMetric { kind, value });
        }
    };
    rail(main, Kind::Plus3v3Volts);
    rail(standby, Kind::Standby3v3Volts);
    if let Some((reg, kind)) = analog {
        rail(reg, kind);
    }
    // Leave VBAT monitoring exactly as configured by the firmware.
    if byte(control).is_some_and(|v| v != 0xff && v & 1 != 0) {
        rail(battery, Kind::BatteryVolts);
    }

    // For these parts c29h selects the digital source of 676h. Only
    // PCH_CHIP_TEMP (19) is the chipset, not the adjacent CPU or maximum.
    let pch = match chip.id {
        0xd806 => byte(0xc29) == Some(19),
        0xc803 | 0xc911 | 0xd121 | 0xd352 | 0xd423 | 0xd42a | 0xd451 | 0xd42b | 0xd802 => {
            byte(0xc29).is_some_and(|v| v & 31 == 19)
        }
        _ => false,
    };
    if pch {
        let degrees = |v: u8| valid(f64::from(v as i8), 1., 125.);
        if let Some(value) = byte(0x676)
            .and_then(degrees)
            .or_else(|| byte(0x401).and_then(degrees))
        {
            values.push(BoardMetric {
                kind: Kind::ChipsetCelsius,
                value,
            });
        }
    }
    values
}

#[cfg(test)]
mod tests;
