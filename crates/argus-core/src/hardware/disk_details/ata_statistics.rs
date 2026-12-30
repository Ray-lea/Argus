//! ATA Device Statistics, log 04h page 01h. Only logical sectors transferred
//! by the host are used. No status, model or SMART attribute is synthesized.
use super::{DiskCounter, DiskDetails, SmartSource};
use serde::{Deserialize, Serialize};

const MASK: u64 = (1 << 48) - 1;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AtaStatistics {
    written: Option<u64>,
    read: Option<u64>,
}

#[cfg(any(windows, test))]
pub(super) fn supported(identify: &[u8]) -> bool {
    // Use word 87 only when word 84 has no valid command-set information.
    // Reject a conflicting logical sector size even on a known model.
    if identify.len() != 512 {
        return false;
    }
    let word = |n: usize| u16::from_le_bytes([identify[2 * n], identify[2 * n + 1]]);
    let features = if word(84) >> 14 == 1 {
        word(84)
    } else {
        word(87)
    };
    features & 0xc020 == 0x4020 && word(106) & 0xd000 != 0x5000
}

pub(super) fn native_disk(disk: &DiskDetails) -> bool {
    disk.logical_sector_bytes == Some(512)
        && disk.usb_device.is_none()
        && disk.usb_link.is_none()
        && disk
            .driver
            .as_deref()
            .is_some_and(|v| v.eq_ignore_ascii_case("storahci"))
        && disk
            .identity
            .as_ref()
            .is_some_and(|id| matches!(id.bus.as_str(), "ata" | "sata"))
        && disk
            .smart_health
            .as_ref()
            .is_some_and(|s| matches!(s.source, SmartSource::Ata))
}

#[cfg(any(windows, test))]
pub(super) fn eligible(disk: &DiskDetails) -> bool {
    native_disk(disk) && disk.wants_ata_statistics()
}

impl AtaStatistics {
    #[cfg(any(windows, test))]
    pub(super) fn parse(page: &[u8]) -> Option<Self> {
        if page.len() != 512 || page[..3] != [1, 0, 1] {
            return None;
        }
        let counter = |offset: usize| {
            let entry = u64::from_le_bytes(page[offset..offset + 8].try_into().unwrap());
            // Supported, valid, not normalized. A zero count is meaningful.
            let sectors = entry & MASK;
            (entry >> 61 == 0b110 && sectors != MASK).then_some(sectors)
        };
        let written = counter(0x18);
        let read = counter(0x28);
        (written.is_some() || read.is_some()).then_some(Self { written, read })
    }

    fn bytes(value: Option<u64>) -> Option<DiskCounter> {
        value
            .filter(|&n| n < MASK)
            .map(|n| DiskCounter(u128::from(n) * 512))
    }

    pub(super) fn written_bytes(&self) -> Option<DiskCounter> {
        Self::bytes(self.written)
    }

    pub(super) fn read_bytes(&self) -> Option<DiskCounter> {
        Self::bytes(self.read)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn page() -> [u8; 512] {
        let mut data = [0; 512];
        data[..3].copy_from_slice(&[1, 0, 1]);
        // #1099: the two six-byte counters in smartctl -x.
        for (offset, sectors) in [(0x18, 2_093_161_800_859u64), (0x28, 2_870_986_796_584)] {
            data[offset..offset + 8].copy_from_slice(&(sectors | (6 << 61)).to_le_bytes());
        }
        data
    }

    #[test]
    fn checks_identify_and_each_counter_independently() {
        let mut identify = [0; 512];
        assert!(!supported(&identify));
        identify[174..176].copy_from_slice(&0x4020u16.to_le_bytes());
        assert!(supported(&identify));
        identify[168..170].copy_from_slice(&0x4000u16.to_le_bytes());
        assert!(!supported(&identify));
        identify[168..170].copy_from_slice(&0x4020u16.to_le_bytes());
        assert!(supported(&identify));
        identify[213] = 0x50;
        assert!(!supported(&identify));
        let mut data = page();
        assert!(AtaStatistics::parse(&data[..511]).is_none());
        data[2] = 2;
        assert!(AtaStatistics::parse(&data).is_none());
        data[2] = 1;
        for flags in [0, 0x40, 0x80, 0xe0, 0xff] {
            data[0x1f] = flags;
            let stats = AtaStatistics::parse(&data).unwrap();
            assert!(stats.written_bytes().is_none());
            assert!(stats.read_bytes().is_some());
        }
        data[0x28..0x30].fill(0xff);
        assert!(AtaStatistics::parse(&data).is_none());
        data[0x18..0x20].fill(0);
        data[0x1f] = 0xc0;
        assert_eq!(
            AtaStatistics::parse(&data).unwrap().written_bytes(),
            Some(DiskCounter(0))
        );
    }

    #[test]
    fn phison_preserves_smart_writes_and_fills_only_missing_reads() {
        let attrs: Vec<_> = [168, 170, 173, 192, 218, 231, 241].map(|id| json!({
            "id":id, "flags":0, "current":100, "worst":100, "raw":[1,0,0,0,0,0], "failing":false
        })).into();
        let mut disk: DiskDetails = serde_json::from_value(json!({
            "driver":"storahci","logicalSectorBytes":512,"solidState":true,
            "identity":{"model":"Phison SATA SSD","firmwareRevision":"SBFMB1.2","bus":"sata","busCode":11,"removable":false},
            "smartHealth":{"source":"ata","attributes":attrs,"counters":[]}
        })).unwrap();
        assert!(eligible(&disk));
        disk.ata_statistics = AtaStatistics::parse(&page());
        disk.refresh_ata_health();
        let h = disk.ata_health.as_ref().unwrap();
        assert_eq!(h.host_written_bytes, Some(DiskCounter(1 << 30)));
        assert_eq!(
            h.host_read_bytes,
            Some(DiskCounter(2_870_986_796_584 * 512))
        );
        disk.identity.as_mut().unwrap().bus = "raid".into();
        assert!(!eligible(&disk));
        disk.refresh_ata_health();
        assert!(disk.ata_health.unwrap().host_read_bytes.is_none());
    }

    #[test]
    fn native_hpe_counters_survive_redecode_without_fabricating_smart_ids() {
        let attributes: Vec<_> = [1, 5, 9, 173, 175, 180, 194, 196].map(|id| json!({
            "id": id, "flags": 0, "current": 96, "worst": 96, "raw": [0,0,0,0,0,0], "failing": false
        })).into();
        let mut disk: DiskDetails = serde_json::from_value(json!({
            "driver":"storahci", "logicalSectorBytes":512, "solidState":true,
            "identity":{"model":"MK0800GCTZB","firmwareRevision":"5DV1HPG4","bus":"sata","busCode":11,"removable":false},
            "smartHealth":{"source":"ata","attributes":attributes,"counters":[]}
        })).unwrap();
        assert!(eligible(&disk));
        disk.ata_statistics = AtaStatistics::parse(&page());
        let mut disk: DiskDetails =
            serde_json::from_slice(&serde_json::to_vec(&disk).unwrap()).unwrap();
        disk.refresh_legacy_health();
        disk.refresh_legacy_health();
        let health = disk.ata_health.as_ref().unwrap();
        assert_eq!(
            health.host_written_bytes,
            Some(DiskCounter(2_093_161_800_859 * 512))
        );
        assert_eq!(
            health.host_read_bytes,
            Some(DiskCounter(2_870_986_796_584 * 512))
        );
        assert!(!health.attributes.iter().any(|a| matches!(a.id, 241 | 242)));
        assert!(!disk.omits_host_counter(super::super::AtaMetric::HostRead));
        disk.logical_sector_bytes = Some(4096);
        assert!(!eligible(&disk));
        disk.refresh_legacy_health();
        assert!(disk.ata_health.as_ref().unwrap().host_read_bytes.is_none());
        disk.logical_sector_bytes = Some(512);
        disk.driver = Some("iaStorVD".into());
        assert!(!eligible(&disk));
        disk.driver = Some("storahci".into());
        disk.smart_health.as_mut().unwrap().source = SmartSource::Sat;
        assert!(!eligible(&disk));
        disk.smart_health.as_mut().unwrap().source = SmartSource::Ata;
        disk.identity.as_mut().unwrap().firmware_revision = None;
        assert!(!eligible(&disk));
    }
}
