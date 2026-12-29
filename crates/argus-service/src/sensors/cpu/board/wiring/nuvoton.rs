//! Nuvoton banked monitors. The board selects physical inputs, never ports.
//! Only the selected profile is retained. The firmware is not queried again.
mod temperature;
use super::{BoardMetric, Vendor};
use argus_core::hardware::BoardMetricKind as Kind;
use serde::Deserialize;
use temperature::Temperatures;

const CATALOG: &str = include_str!("../../../../../vendor/cpu-layouts/nuvoton-boards.json");

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry<'a> {
    vendor: Vendor,
    chip: &'a str,
    #[serde(borrow)]
    models: Vec<&'a str>,
    rails: Rails,
    temperatures: Temperatures,
    #[serde(default, borrow)]
    headers: Vec<Option<&'a str>>,
    #[serde(rename = "source")]
    _source: &'a str,
}

// VIN2, 3, 7 and 8 use internal 2:1 dividers. Do not call AVSB AVCC.
// VIN1 and VIN4 can be interchanged or absent, and a few boards use
// another input for +5 V. Limit each pair to the documented combinations.
#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Rails {
    v5: Option<(u8, f32)>,
    v12: Option<(u8, f32)>,
    avcc: bool,
    v33: bool,
    standby: bool,
    battery: bool,
}

impl Rails {
    fn valid(&self) -> bool {
        self.v5.is_none_or(|(channel, scale)| match channel {
            1 => matches!(scale, 3. | 5. | 5.02 | 5.04),
            4 => matches!(scale, 3. | 5.),
            5 | 12 => scale == 3.,
            _ => false,
        }) && self.v12.is_none_or(|(channel, scale)| {
            matches!(channel, 1 | 4) && matches!(scale, 6.6 | 7. | 11.98 | 12.)
        }) && !matches!((self.v5, self.v12), (Some((a, _)), Some((b, _))) if a == b)
    }
}

pub(in super::super) struct Model {
    chip: &'static str,
    rails: Rails,
    temperatures: Temperatures,
    pub(in super::super) headers: Vec<Option<&'static str>>,
}

impl Model {
    pub(super) fn lookup(chip: &'static str, vendor: Vendor, product: &str) -> Option<Self> {
        let entries: Vec<Entry<'static>> = serde_json::from_str(CATALOG).ok()?;
        let row = entries.into_iter().find(|row| {
            row.vendor == vendor
                && row.chip == chip
                && row
                    .models
                    .iter()
                    .any(|name| name.eq_ignore_ascii_case(product.trim()))
        })?;
        if !row.rails.valid() || !row.temperatures.valid() {
            return None;
        }
        Some(Self {
            chip,
            rails: row.rails,
            temperatures: row.temperatures,
            headers: row.headers,
        })
    }

    pub(in super::super) fn metrics(&self, read: impl Fn(u16) -> Option<u8>) -> Vec<BoardMetric> {
        let mut values = Vec::with_capacity(9);
        let rails = &self.rails;
        for (kind, input) in [
            (Kind::Plus5Volts, rails.v5),
            (Kind::AvccVolts, rails.avcc.then_some((2, 2.))),
            (Kind::Plus3v3Volts, rails.v33.then_some((3, 2.))),
            (Kind::Plus12Volts, rails.v12),
            (Kind::Standby3v3Volts, rails.standby.then_some((7, 2.))),
            (Kind::BatteryVolts, rails.battery.then_some((8, 2.))),
        ] {
            let Some((channel, scale)) = input else {
                continue;
            };
            if channel == 8 && read(0x5d).is_none_or(|v| v == 0xff || v & 1 == 0) {
                continue;
            }
            let reg = match (self.chip, u16::from(channel)) {
                ("NCT6776F", n @ 0..=6) => 0x20 + n,
                ("NCT6776F", n @ 7..=8) => 0x550 + n - 7,
                ("NCT6776F", _) => continue,
                (_, n) => 0x480 + n,
            };
            if let Some(raw @ 1..=254) = read(reg) {
                let value = f32::from(raw) * 0.008 * scale;
                values.push(BoardMetric { kind, value });
            }
        }
        self.temperatures.append(self.chip, &read, &mut values);
        values
    }
}

#[cfg(test)]
mod tests;
