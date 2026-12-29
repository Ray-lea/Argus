//! NCT668x EC port 1, read only. Each channel has a source selector at
//! 0x1a0 + slot and a big-endian word at 0x100 + 2 * slot. The high
//! selector bit is not part of the source ID (Linux nct6683).
use super::{ASROCK, MSI, MonitorIo, byte, fans, word};
use crate::sensors::cpu::board::wiring::Vendor;
use crate::sensors::cpu::valid;
use argus_core::hardware::{BoardMetric, BoardMetricKind as Kind};
use serde::Deserialize;

const BOARDS: &str = include_str!("../../../../../vendor/cpu-layouts/nct668x-boards.json");

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Group<'a> {
    profile: Wiring,
    #[serde(rename = "source")]
    _source: &'a str,
    headers: Option<fans::Spec>,
    #[serde(borrow)]
    models: Vec<&'a str>,
}

#[derive(Debug, Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(super) enum Wiring {
    Msi,
    Z790Taichi,
    X870Taichi,
    B850iLightning,
}

impl Wiring {
    pub(super) fn lookup(
        chip: u16,
        customer: u16,
        vendor: &str,
        product: &str,
    ) -> Option<(Self, fans::Layout)> {
        let vendor = Vendor::from_smbios(vendor)?;
        match (chip, vendor) {
            (0xd590 | 0xd592, Vendor::Msi) if MSI.contains(&customer) => {}
            (0xd440 | 0xd441, Vendor::Asrock) if ASROCK.contains(&customer) => {}
            _ => return None,
        }
        let groups: Vec<Group<'_>> = serde_json::from_str(BOARDS).ok()?;
        groups.into_iter().find_map(|g| {
            let belongs = matches!(g.profile, Self::Msi) == (vendor == Vendor::Msi);
            (belongs
                && g.models
                    .iter()
                    .any(|m| product.trim().eq_ignore_ascii_case(m)))
            .then(|| {
                (
                    g.profile,
                    fans::Layout::select(g.profile, customer, product, g.headers),
                )
            })
        })
    }

    pub(super) fn read(self, io: &impl MonitorIo) -> Vec<BoardMetric> {
        let mut values = Vec::with_capacity(8);
        let mut push = |kind, value: Option<f32>| {
            if let Some(value) = value {
                values.push(BoardMetric { kind, value });
            }
        };
        if matches!(self, Self::Msi | Self::B850iLightning) {
            // VIN0/1 use external dividers. VCC, VSB and VBAT are direct
            // inputs. The same ADC value on an unassigned pin is meaningless.
            push(Kind::Plus12Volts, voltage(io, 16, 0x66, 12.));
            push(Kind::Plus5Volts, voltage(io, 17, 0x67, 5.));
            push(Kind::Plus3v3Volts, voltage(io, 24, 0x60, 1.));
            push(Kind::Standby3v3Volts, voltage(io, 27, 0x61, 1.));
            push(Kind::BatteryVolts, voltage(io, 30, 0x64, 1.));
        }
        if !matches!(self, Self::X870Taichi) {
            push(Kind::MotherboardCelsius, temperature(io, 1, self));
        }
        // On B850I Lightning the second auxiliary input is T_SENSOR.
        if !matches!(self, Self::B850iLightning) {
            push(Kind::VrmCelsius, temperature(io, 2, self));
        }
        if matches!(self, Self::Msi) {
            push(Kind::ChipsetCelsius, temperature(io, 3, self));
        }
        values
    }
}

fn source(io: &impl MonitorIo, slot: u16) -> Option<u8> {
    byte(io, 0x1a0 + slot).map(|v| v & 0x7f)
}

fn voltage(io: &impl MonitorIo, slot: u16, expected: u8, multiplier: f64) -> Option<f32> {
    if source(io, slot)? != expected {
        return None;
    }
    // The top 12 bits are millivolts at the input, including the low
    // nibble omitted by the older eight-bit Linux interface.
    let mv = word(io, 0x100 + 2 * slot)? >> 4;
    if mv == 0 || mv == 0xfff {
        return None;
    }
    let volts = f64::from(mv) * multiplier / 1000.;
    // Reject grossly mismatched dividers, e.g. the reported 7 V on +5 V.
    match expected {
        0x66 => valid(volts, 8., 16.),
        0x67 => valid(volts, 3.5, 6.5),
        0x60 | 0x61 => valid(volts, 2., 4.095),
        0x64 => valid(volts, 0.1, 4.095),
        _ => None,
    }
}

fn temperature(io: &impl MonitorIo, slot: u16, wiring: Wiring) -> Option<f32> {
    // A reserved, disabled or repurposed slot must not turn into a reading.
    let id = source(io, slot)?;
    let assigned = match wiring {
        Wiring::Msi => matches!((slot, id), (1, 2) | (2, 9) | (3, 0x0c | 0x31 | 0x38)),
        _ => matches!(id, 2..=0x18),
    };
    if !assigned {
        return None;
    }
    let [high, low] = word(io, 0x100 + 2 * slot)?.to_be_bytes();
    valid(f64::from(high as i8) + 0.5 * f64::from(low >> 7), 1., 125.)
}

#[cfg(test)]
mod tests;
