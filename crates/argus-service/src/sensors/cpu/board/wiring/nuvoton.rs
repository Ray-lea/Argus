//! Nuvoton banked monitors. The board selects physical inputs, never ports.
//! Only the selected profile is retained. The firmware is not queried again.
mod temperature;
mod voltage;
use super::{BoardMetric, Vendor};
use argus_core::hardware::BoardMetricKind as Kind;
use serde::Deserialize;
use temperature::Temperatures;
use voltage::Rails;

const CATALOG: &str = include_str!("../../../../../vendor/cpu-layouts/nuvoton-boards.json");

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry<'a> {
    vendor: Vendor,
    chip: &'a str,
    // Some diagrams give the family without a suffix. Only the listed
    // revision shares the wiring. Keep the detected tachometer count.
    also: Option<&'a str>,
    #[serde(borrow)]
    models: Vec<&'a str>,
    rails: Rails,
    temperatures: Temperatures,
    #[serde(default, borrow)]
    headers: Vec<Option<&'a str>>,
    #[serde(rename = "source")]
    _source: &'a str,
}

pub(in super::super) struct Model {
    pub(in super::super) chip: &'static str,
    rails: Rails,
    temperatures: Temperatures,
    pub(in super::super) headers: Vec<Option<&'static str>>,
}

impl Model {
    pub(super) fn lookup(chip: &'static str, vendor: Vendor, product: &str) -> Option<Self> {
        let entries: Vec<Entry<'static>> = serde_json::from_str(CATALOG).ok()?;
        let row = entries.into_iter().find(|row| {
            // The same D802h or D42Ah can denote two different parts.
            // Resolve those aliases only for an exact catalogued ASRock model.
            let matches_chip = row.chip == chip
                || row.also == Some(chip)
                || matches!(
                    (vendor, chip, row.chip),
                    (Vendor::Asrock, "NCT6799D", "NCT6796DS")
                        | (Vendor::Asrock, "NCT6796DR", "NCT6796DE" | "NCT5585D")
                );
            row.vendor == vendor
                && matches_chip
                && row
                    .models
                    .iter()
                    .any(|name| name.eq_ignore_ascii_case(product.trim()))
        })?;
        let chip = if row.also == Some(chip) {
            chip
        } else {
            row.chip
        };
        if !row.rails.valid(chip) || !row.temperatures.valid() {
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
        let mut values = Vec::with_capacity(14);
        self.rails.append(self.chip, &read, &mut values);
        self.temperatures.append(self.chip, &read, &mut values);
        values
    }
}

#[cfg(test)]
mod tests;
