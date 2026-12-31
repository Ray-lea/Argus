//! Model and firmware matching. Keep the attribute IDs, life encoding and
//! counter unit of each drive together in its profile.
mod oem;
mod retail;
mod samsung;
mod smi;
mod wd_sandisk;

use super::{AtaAttribute, normalized, raw};

const GIB: u64 = 1 << 30;
const MIB_32: u64 = 32 << 20;

/// ID lists are ordered by preference. An empty list disables that field.
pub(super) struct Profile {
    pub life_ids: &'static [u8],
    pub life: fn(&AtaAttribute) -> Option<u8>,
    pub shutdown_ids: &'static [u8],
    /// Low bytes of attribute 9. Some controllers pack sub-hour data above them.
    pub hours_bytes: usize,
    pub error_ids: &'static [u8],
    pub spare_id: Option<u8>,
    pub write_ids: &'static [u8],
    pub read_ids: &'static [u8],
    /// Bytes per host counter increment. Unknown units keep both counts raw.
    pub unit: Option<u64>,
    /// Read the general statistics page for missing host counters.
    pub statistics: bool,
    pub sandisk_marvell: bool,
}

impl Profile {
    fn standard(unit: Option<u64>) -> Self {
        Self {
            life_ids: &[231],
            life: normalized,
            shutdown_ids: &[192],
            hours_bytes: 4,
            error_ids: &[187],
            spare_id: None,
            write_ids: &[241],
            read_ids: &[242],
            unit,
            statistics: false,
            sandisk_marvell: false,
        }
    }
}

fn raw_life(attribute: &AtaAttribute) -> Option<u8> {
    raw(attribute, 1)
        .filter(|value| *value <= 100)
        .map(|value| value as u8)
}

struct Drive<'a> {
    model: &'a str,
    firmware: &'a str,
    attributes: &'a [AtaAttribute],
}

impl Drive<'_> {
    fn matches(&self, model: &str, firmware: &str, ids: &[u8]) -> bool {
        self.model == model && self.firmware.eq_ignore_ascii_case(firmware) && self.has(ids)
    }

    fn has(&self, ids: &[u8]) -> bool {
        ids.iter()
            .all(|id| self.attributes.iter().any(|a| a.id == *id))
    }
}

pub(super) fn profile(model: &str, firmware: &str, attributes: &[AtaAttribute]) -> Option<Profile> {
    let model = model
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_ascii_uppercase();
    let drive = Drive {
        model: &model,
        firmware: firmware.trim(),
        attributes,
    };
    samsung::profile(&drive)
        .or_else(|| retail::micron(&model))
        .or_else(|| retail::intel(&drive))
        .or_else(|| retail::kingston(&model, firmware))
        .or_else(|| wd_sandisk::profile(&drive))
        .or_else(|| smi::profile(&drive))
        .or_else(|| retail::other_brands(&drive))
        .or_else(|| oem::profile(&drive))
}
