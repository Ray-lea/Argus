//! Decode an existing ATA SMART reply. Drive matching and vendor-specific
//! attribute meanings live in the hdd and ssd modules.
use serde::{Deserialize, Serialize};

use super::{AtaAttribute, DiskCounter, DiskDetails};
mod hdd;
mod ssd;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AtaHealth {
    #[serde(default)]
    pub rotational: bool,
    /// Rebuilt when decoding locally, including after receiving a service reply.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub sandisk_marvell: bool,
    pub remaining_life_percent: Option<u8>,
    pub available_spare_percent: Option<u8>,
    pub spare_threshold_percent: Option<u8>,
    pub temperature_celsius: Option<f32>,
    pub host_read_bytes: Option<DiskCounter>,
    pub host_written_bytes: Option<DiskCounter>,
    pub power_on_hours: Option<DiskCounter>,
    pub power_cycles: Option<DiskCounter>,
    pub unsafe_shutdowns: Option<DiskCounter>,
    pub uncorrectable_errors: Option<DiskCounter>,
    pub start_stop_count: Option<DiskCounter>,
    pub load_cycle_count: Option<DiskCounter>,
    pub reallocated_sectors: Option<DiskCounter>,
    pub pending_sectors: Option<DiskCounter>,
    pub offline_uncorrectable: Option<DiskCounter>,
    pub interface_crc_errors: Option<DiskCounter>,
    /// Attribute roles let the UI name the same source it used for a reading.
    pub attributes: Vec<AtaMetricSource>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AtaMetricSource {
    pub id: u8,
    pub metric: AtaMetric,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AtaMetric {
    RemainingLife,
    AvailableSpare,
    Temperature,
    HostRead,
    HostWritten,
    PowerOnHours,
    PowerCycles,
    UnsafeShutdowns,
    UncorrectableErrors,
    StartStopCount,
    LoadCycleCount,
    ReallocatedSectors,
    PendingSectors,
    OfflineUncorrectable,
    InterfaceCrcErrors,
}

fn raw(attribute: &AtaAttribute, bytes: usize) -> Option<u128> {
    if attribute.raw == [255; 6] {
        return None;
    }
    Some(
        attribute.raw[..bytes]
            .iter()
            .enumerate()
            .map(|(index, byte)| u128::from(*byte) << (index * 8))
            .sum(),
    )
}

fn normalized(attribute: &AtaAttribute) -> Option<u8> {
    (attribute.current <= 100).then_some(attribute.current)
}

impl DiskDetails {
    #[cfg(any(windows, test))]
    pub(super) fn wants_ata_statistics(&self) -> bool {
        let Some((model, health)) = self.drive_model().zip(self.smart_health.as_ref()) else {
            return false;
        };
        self.is_solid_state() != Some(false)
            && self.nvme_health.is_none()
            && ssd::profile(
                model,
                self.drive_firmware().unwrap_or(""),
                &health.attributes,
            )
            .is_some_and(|p| p.statistics)
    }

    /// An explicit omission in the matched profile, as distinct from a counter
    /// whose unit is unknown or a read that happened to fail.
    pub fn omits_host_counter(&self, metric: AtaMetric) -> bool {
        let Some((model, raw)) = self.drive_model().zip(self.smart_health.as_ref()) else {
            return false;
        };
        if self.ata_health.as_ref().is_none_or(|h| {
            h.rotational
                || match metric {
                    AtaMetric::HostRead => h.host_read_bytes.is_some(),
                    AtaMetric::HostWritten => h.host_written_bytes.is_some(),
                    _ => false,
                }
        }) {
            return false;
        }
        ssd::profile(model, self.drive_firmware().unwrap_or(""), &raw.attributes).is_some_and(
            |profile| match metric {
                AtaMetric::HostRead => profile.read_ids.is_empty(),
                AtaMetric::HostWritten => profile.write_ids.is_empty(),
                _ => false,
            },
        )
    }
}

pub(super) fn decode(details: &DiskDetails) -> Option<AtaHealth> {
    let health = details.smart_health.as_ref()?;
    if details.nvme_health.is_some() || health.attributes.is_empty() {
        return None;
    }
    let model = details.drive_model()?;
    let firmware = details.drive_firmware().unwrap_or("");
    let solid_state = details.is_solid_state();
    if solid_state != Some(true)
        && let Some(summary) = hdd::decode(details, model)
    {
        return Some(summary);
    }
    if solid_state == Some(false) {
        return None;
    }
    let profile = ssd::profile(model, firmware, &health.attributes)?;
    let mut result = AtaHealth {
        sandisk_marvell: profile.sandisk_marvell,
        ..Default::default()
    };
    let mut find = |ids: &[u8], metric| {
        let attribute = ids
            .iter()
            .find_map(|id| health.attributes.iter().find(|a| a.id == *id))?;
        result.attributes.push(AtaMetricSource {
            id: attribute.id,
            metric,
        });
        Some(attribute)
    };
    result.remaining_life_percent =
        find(profile.life_ids, AtaMetric::RemainingLife).and_then(profile.life);
    if let Some(id) = profile.spare_id
        && let Some(spare) = find(&[id], AtaMetric::AvailableSpare)
    {
        result.available_spare_percent = normalized(spare);
        result.spare_threshold_percent = spare.threshold.filter(|value| *value <= 100);
    }
    // Drives without a sensor leave the attribute at zero (#1332).
    result.temperature_celsius = find(&[194, 190], AtaMetric::Temperature)
        .and_then(|attribute| raw(attribute, 1))
        .filter(|value| (1..=125).contains(value))
        .map(|value| value as f32);
    result.power_on_hours = find(&[9], AtaMetric::PowerOnHours)
        .and_then(|attribute| raw(attribute, profile.hours_bytes))
        .map(DiskCounter);
    result.power_cycles = find(&[12], AtaMetric::PowerCycles)
        .and_then(|attribute| raw(attribute, 6))
        .map(DiskCounter);
    result.unsafe_shutdowns = find(profile.shutdown_ids, AtaMetric::UnsafeShutdowns)
        .and_then(|attribute| raw(attribute, 6))
        .map(DiskCounter);
    result.uncorrectable_errors = find(profile.error_ids, AtaMetric::UncorrectableErrors)
        .and_then(|attribute| raw(attribute, 6))
        .map(DiskCounter);
    if let Some(unit) = profile.unit {
        let bytes = |attribute: &AtaAttribute| {
            raw(attribute, 6).map(|value| DiskCounter(value * u128::from(unit)))
        };
        result.host_written_bytes = find(profile.write_ids, AtaMetric::HostWritten).and_then(bytes);
        result.host_read_bytes = find(profile.read_ids, AtaMetric::HostRead).and_then(bytes);
    }
    if profile.statistics
        && let Some(stats) = &details.ata_statistics
        && super::ata_statistics::native_disk(details)
    {
        if profile.write_ids.is_empty() {
            result.host_written_bytes = stats.written_bytes();
        }
        if profile.read_ids.is_empty() {
            result.host_read_bytes = stats.read_bytes();
        }
    }
    Some(result)
}

#[cfg(test)]
mod tests;
