//! On-demand, read-only disk information. Keep device queries off the sampler:
//! only `HealthLog` is read periodically, on a disk's own worker thread.

mod ata;
mod ata_health;
#[cfg(windows)]
mod io;
mod legacy;
mod nvme;
mod pcie;
mod scsi;
mod usb;
mod usb_bridge;

#[cfg(windows)]
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize, Serializer};

#[cfg(windows)]
pub(super) use io::HealthLog;

pub use ata::{AtaAttribute, AtaIdentity};
pub use ata_health::{AtaHealth, AtaMetric, AtaMetricSource};
pub use legacy::{SmartHealth, SmartSource};
pub use scsi::{ScsiCounter, ScsiIdentity};

pub use nvme::{NvmeHealth, NvmeIdentity, NvmeTemperature, NvmeThermalManagement, NvmeVersion};
pub use pcie::{PcieLink, PcieLinkRate};
pub use usb::{UsbDevice, UsbLink, UsbSpeed};

/// NVMe counters are 128-bit. Decimal strings survive JSON and UI round trips.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(try_from = "String")]
pub struct DiskCounter(pub u128);

impl TryFrom<String> for DiskCounter {
    type Error = std::num::ParseIntError;
    fn try_from(value: String) -> Result<Self, Self::Error> {
        value.parse().map(Self)
    }
}

impl Serialize for DiskCounter {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0.to_string())
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct DiskDetails {
    pub index: u32,
    /// Unix milliseconds when this explicit query started.
    pub queried_at: u64,
    pub identity: Option<DiskIdentity>,
    pub capacity_bytes: Option<u64>,
    pub volumes: Vec<String>,
    pub solid_state: Option<bool>,
    pub logical_sector_bytes: Option<u32>,
    pub physical_sector_bytes: Option<u32>,
    /// Windows storage-stack TRIM support, independent of the NVMe capability bit.
    pub trim_enabled: Option<bool>,
    pub pcie_link: Option<PcieLink>,
    pub usb_link: Option<UsbLink>,
    /// The USB device (bridge chip) a USB disk sits on.
    pub usb_device: Option<UsbDevice>,
    /// Service name of the storage driver that serves the disk; None when PnP
    /// does not name it, or in the reply of an older service.
    pub driver: Option<String>,
    pub nvme_identity: Option<NvmeIdentity>,
    pub nvme_health: Option<NvmeHealth>,
    pub ata_identity: Option<AtaIdentity>,
    pub scsi_identity: Option<ScsiIdentity>,
    pub smart_health: Option<SmartHealth>,
    /// Derived locally from the model and raw attributes, including older service replies.
    pub ata_health: Option<AtaHealth>,
    pub via_service: bool,
    pub queries: Vec<DiskQueryStatus>,
}

/// Why the health of a disk that answers is not read: what Argus would have to
/// know of its model or of its bridge.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnsupportedDisk {
    /// A SATA SSD of a family whose SMART attributes are not decoded.
    SolidState,
    /// A USB bridge that refuses the standard queries and has no entry in the
    /// table of those with commands of their own.
    UsbBridge,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct DiskIdentity {
    pub model: Option<String>,
    /// Returned only by this detail API; never added to periodic snapshots/logs.
    pub serial_number: Option<String>,
    pub firmware_revision: Option<String>,
    pub bus: String,
    pub bus_code: u32,
    pub removable: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DiskQuery {
    Open,
    Identity,
    Capacity,
    SeekPenalty,
    Alignment,
    Trim,
    PcieLink,
    NvmeIdentity,
    NvmeHealth,
    FailurePrediction,
    SmartAccess,
    AtaIdentity,
    AtaAttributes,
    AtaThresholds,
    AtaStatus,
    ScsiIdentity,
    ScsiHealth,
    ScsiTemperature,
    ScsiReadErrors,
    ScsiWriteErrors,
    /// NVMe Identify and health log through a USB bridge's vendor commands.
    UsbBridgeIdentity,
    UsbBridgeHealth,
    Service,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DiskQueryState {
    Ready,
    Unsupported,
    AccessDenied,
    Unavailable,
    InvalidData,
    ServiceOutdated,
    ServiceUnavailable,
}

impl DiskQueryState {
    /// The state's name, as it is serialized.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Ready => "ready",
            Self::Unsupported => "unsupported",
            Self::AccessDenied => "accessDenied",
            Self::Unavailable => "unavailable",
            Self::InvalidData => "invalidData",
            Self::ServiceOutdated => "serviceOutdated",
            Self::ServiceUnavailable => "serviceUnavailable",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiskQueryStatus {
    pub query: DiskQuery,
    pub state: DiskQueryState,
    #[serde(default)]
    pub win32_error: Option<u32>,
}

#[cfg(any(windows, test))]
#[derive(Debug)]
pub(super) struct Failure {
    pub state: DiskQueryState,
    pub code: Option<u32>,
}

#[cfg(any(windows, test))]
impl Failure {
    #[cfg(windows)]
    pub fn native(error: windows::core::Error) -> Self {
        let hresult = error.code().0 as u32;
        let code = if hresult >> 16 == 0x8007 {
            hresult & 0xffff
        } else {
            hresult
        };
        Self {
            state: match code {
                1 | 50 => DiskQueryState::Unsupported,
                5 | 1314 => DiskQueryState::AccessDenied,
                _ => DiskQueryState::Unavailable,
            },
            code: Some(code),
        }
    }

    pub fn invalid() -> Self {
        Self {
            state: DiskQueryState::InvalidData,
            code: None,
        }
    }
}

#[cfg(any(windows, test))]
pub(super) type DiskResult<T> = std::result::Result<T, Failure>;

impl DiskDetails {
    #[cfg(windows)]
    fn empty(index: u32) -> Self {
        Self {
            index,
            queried_at: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis() as u64,
            identity: None,
            capacity_bytes: None,
            volumes: Vec::new(),
            solid_state: None,
            logical_sector_bytes: None,
            physical_sector_bytes: None,
            trim_enabled: None,
            pcie_link: None,
            usb_link: None,
            usb_device: None,
            driver: None,
            nvme_identity: None,
            nvme_health: None,
            ata_identity: None,
            scsi_identity: None,
            smart_health: None,
            ata_health: None,
            via_service: false,
            queries: Vec::new(),
        }
    }
}

/// Queries one PhysicalDrive by number with a zero-access device handle.
/// Missing devices and unsupported properties are represented in `queries`.
/// Each call reads fresh data exactly once and closes every handle on return.
/// Call on a worker. No cache, polling thread, timer, or sampler integration.
#[cfg(windows)]
pub fn query(index: u32) -> DiskDetails {
    let mut details = io::query(index);
    details.refresh_ata_health();
    details
}

/// Fixed read-only ATA/SAT/SCSI queries, called by the existing service.
/// Opening the device with read/write access grants IOCTL access only: every
/// command below is an identity or health read. No settings or media are written.
#[cfg(windows)]
pub fn query_privileged(index: u32) -> DiskDetails {
    let mut details = query(index);
    legacy::supplement(&mut details);
    details.refresh_ata_health();
    details
}

impl DiskDetails {
    /// Decode existing attributes without querying hardware or changing the service protocol.
    pub fn refresh_ata_health(&mut self) {
        self.ata_health = ata_health::decode(self);
    }

    /// The drive's model. An ATA identity belongs to the device behind a
    /// bridge, so it wins.
    pub fn drive_model(&self) -> Option<&str> {
        self.ata_identity
            .as_ref()
            .and_then(|i| i.model.as_deref())
            .or_else(|| self.identity.as_ref().and_then(|i| i.model.as_deref()))
    }

    pub fn drive_firmware(&self) -> Option<&str> {
        self.ata_identity
            .as_ref()
            .and_then(|i| i.firmware_revision.as_deref())
            .or_else(|| {
                self.identity
                    .as_ref()
                    .and_then(|i| i.firmware_revision.as_deref())
            })
    }

    fn is_solid_state(&self) -> Option<bool> {
        self.ata_identity
            .as_ref()
            .and_then(|i| i.solid_state)
            .or(self.solid_state)
    }

    /// Whether support for this disk is what is missing. Queries that were
    /// not allowed, not answered in time or not sent do not count: they say
    /// nothing about the hardware.
    pub fn unsupported(&self) -> Option<UnsupportedDisk> {
        if self.nvme_identity.is_some() || self.nvme_health.is_some() {
            return None;
        }
        if let Some(health) = &self.smart_health {
            return (self.is_solid_state() == Some(true)
                && !health.attributes.is_empty()
                && self.ata_health.is_none())
            .then_some(UnsupportedDisk::SolidState);
        }
        // Memory sticks and card readers have no health to read.
        let fixed = self
            .identity
            .as_ref()
            .is_some_and(|i| i.bus == "usb" && !i.removable)
            && self.capacity_bytes.is_some_and(|bytes| bytes > 0);
        let refused = self.queries.iter().any(|status| {
            status.query == DiskQuery::AtaIdentity
                && matches!(
                    status.state,
                    DiskQueryState::Unsupported | DiskQueryState::InvalidData
                )
        });
        let unlisted = self
            .usb_device
            .is_some_and(|device| usb_bridge::plan(device).is_none());
        (fixed && refused && unlisted).then_some(UnsupportedDisk::UsbBridge)
    }

    /// The vendor's driver that keeps this disk's health from being read:
    /// only Windows' own NVMe driver is asked for it (see `io::probe_nvme`).
    /// RAID is what such drivers often call the bus of the NVMe disks they
    /// serve. None where the health came from elsewhere.
    pub fn unasked_driver(&self) -> Option<&str> {
        const WINDOWS: [&str; 5] = ["stornvme", "storahci", "atapi", "storvsc", "spaceport"];
        let bus = self.identity.as_ref()?.bus.as_str();
        (self.nvme_health.is_none()
            && self.smart_health.is_none()
            && matches!(bus, "nvme" | "raid"))
        .then_some(self.driver.as_deref())?
        .filter(|driver| !WINDOWS.iter().any(|own| own.eq_ignore_ascii_case(driver)))
    }

    /// Whether the privileged service should send SCSI / ATA health queries.
    /// A disk whose vendor driver keeps its health from being read is not
    /// sent them: on a RAID bus, the SCSI LOG SENSE and failure-prediction
    /// replies come back from the driver, not the drive, and read as 1 °C
    /// with a false "good" status.
    pub fn needs_smart_supplement(&self) -> bool {
        self.nvme_identity.is_none()
            && self.nvme_health.is_none()
            && self.unasked_driver().is_none()
            && self.identity.as_ref().is_some_and(|i| {
                matches!(
                    i.bus.as_str(),
                    "ata" | "sata" | "usb" | "scsi" | "sas" | "raid"
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counters_remain_exact_in_json_values() {
        let value = DiskCounter(u128::MAX);
        assert_eq!(serde_json::to_value(value).unwrap(), u128::MAX.to_string());
        assert_eq!(serde_json::to_value(DiskCounter(0)).unwrap(), "0");
        assert_eq!(
            serde_json::from_value::<DiskCounter>(serde_json::to_value(value).unwrap())
                .unwrap()
                .0,
            u128::MAX
        );
    }

    #[test]
    fn a_vendor_driver_explains_only_health_that_nothing_else_told() {
        let disk = |bus: &str, driver: Option<&str>| -> DiskDetails {
            serde_json::from_value(serde_json::json!({
                "identity": {"model": "Contoso SSD", "bus": bus},
                "driver": driver,
            }))
            .unwrap()
        };
        for (bus, driver, unasked) in [
            ("nvme", Some("secnvme"), true),
            ("nvme", Some("iaStorVD"), true),
            ("raid", Some("iaStorAC"), true),
            ("nvme", Some("StorNVMe"), false),
            ("raid", Some("storahci"), false),
            ("nvme", None, false),
            // These answer the queries for SATA and USB disks, or decline them.
            ("sata", Some("iaStorAC"), false),
            ("usb", Some("RTSPER"), false),
        ] {
            let details = disk(bus, driver);
            assert_eq!(
                details.unasked_driver(),
                driver.filter(|_| unasked),
                "{bus} {driver:?}"
            );
            assert!(details.unsupported().is_none());
        }
        let mut answered = disk("nvme", Some("secnvme"));
        answered.smart_health = Some(
            serde_json::from_value(serde_json::json!({
                "source": "ata", "predictFailure": false, "attributes": [], "counters": [],
            }))
            .unwrap(),
        );
        assert_eq!(answered.unasked_driver(), None);
        assert_eq!(DiskDetails::default().unasked_driver(), None);
    }

    #[test]
    fn vendor_raid_disks_are_not_asked_for_scsi_or_ata_health() {
        let disk = |bus: &str, driver: Option<&str>| -> DiskDetails {
            serde_json::from_value(serde_json::json!({
                "identity": {"model": "Contoso SSD", "bus": bus},
                "driver": driver,
            }))
            .unwrap()
        };
        // A vendor RAID driver serves these disks; SCSI/ATA replies would come from it.
        for (bus, driver) in [
            ("raid", "iaStorVD"),
            ("raid", "iaStorAC"),
            ("nvme", "iaStorVD"),
        ] {
            let details = disk(bus, Some(driver));
            assert!(!details.needs_smart_supplement(), "{bus} {driver}");
            assert_eq!(details.unasked_driver(), Some(driver), "{bus} {driver}");
        }
        // Windows' own drivers, and disks whose driver PnP does not name, keep the supplement.
        for (bus, driver) in [
            ("raid", Some("storahci")),
            ("raid", None),
            ("sata", Some("iaStorAC")),
        ] {
            let details = disk(bus, driver);
            assert!(details.needs_smart_supplement(), "{bus} {driver:?}");
        }
    }
}

#[cfg(all(test, windows))]
mod fuzz {
    use super::*;
    use std::hint::black_box;

    /// Pages a drive, its USB bridge or its driver fill in.
    #[test]
    fn fuzz_disk_pages() {
        let mut page = vec![0u8; 4097];
        for (at, byte) in page.iter_mut().enumerate() {
            *byte = (at * 7 % 251) as u8;
        }
        // An attribute sector with a right checksum, and names of known drives.
        let mut smart = vec![0u8; 513];
        smart[0] = 1;
        smart[1] = 16;
        for (slot, id) in [5u8, 9, 12, 169, 177, 190, 194, 202, 230, 231, 233, 241, 242]
            .iter()
            .enumerate()
        {
            let at = 3 + slot * 12;
            smart[at] = *id;
            smart[at + 3] = 97;
            smart[at + 4] = 95;
            smart[at + 5] = 42;
        }
        let sum = smart[1..512]
            .iter()
            .fold(0u8, |sum, byte| sum.wrapping_add(*byte));
        smart[512] = 0u8.wrapping_sub(sum);
        let mut text = vec![2u8];
        text.extend(b"Samsung SSD 860 EVO 1TB\0RVT01B6Q\0INTEL SSDSC2KB\0ST2000DM008\0USB\\VID_0BDA&PID_9210&REV_F001");
        let mut sense = vec![3u8];
        sense.extend([
            0x72, 1, 0, 0x1d, 0, 0, 0, 14, 9, 12, 0, 0, 0, 1, 0, 1, 0, 0, 0, 0, 0xa0, 0x50,
        ]);
        let mut usb = vec![4u8];
        usb.extend([0u8; 80]);
        usb[5..7].copy_from_slice(&[18, 1]);
        usb[24] = 3;
        usb[32] = 1;
        page[0] = 0;
        argus_fuzz::Fuzz::new("core-disk-pages", [page, smart, text, sense, usb])
            .words(&["Samsung", "INTEL ", "CT500MX500", "KINGSTON SA400", "WDC WDS", "ADATA SU800", "KIOXIA", "USB\\", "VID_", "PID_"])
            .longest(8 << 10)
            .run(|input| {
                let Some((kind, data)) = input.split_first() else {
                    return;
                };
                let version = nvme::NvmeVersion { major: 1, minor: 4, tertiary: 0 };
                black_box((nvme::identify(data), nvme::health(data, Some(version))));
                black_box((nvme::composite_kelvin(data), nvme::warning_kelvin(data), nvme::text(data)));
                black_box(ata::identify(data));
                black_box((scsi::serial(data), scsi::health(data), scsi::temperatures(data)));
                black_box((scsi::counters(data, false), scsi::counters(data, true)));
                black_box(usb_bridge::jmicron_status(data));
                io::fuzz(data);
                legacy::fuzz(*kind, data);
                usb::fuzz(data);
                let Some(mut attributes) = ata::attributes(data) else {
                    return;
                };
                let _ = ata::thresholds(data, &mut attributes);
                for model in [
                    "Samsung SSD 860 EVO 1TB", "INTEL SSDSC2KB480G8", "CT500MX500SSD1", "KINGSTON SA400S37240G",
                    "WDC WDS500G2B0A", "ADATA SU800", "KIOXIA EXCERIA", "ST2000DM008-2FR102", "SK hynix SC401",
                    "TOSHIBA THNSNK128GVN8", "PLEXTOR PX-128M8VC", "Seagate BarraCuda SSD", "KINGSTON SKC600",
                    "Hitachi HDS721010", "Maxtor 6Y080", "SAMSUNG MZ7LH480",
                ] {
                    let details: DiskDetails = serde_json::from_value(serde_json::json!({
                        "solidState": (!model.contains("ST2000") && !model.contains("Maxtor")).then_some(true),
                        "logicalSectorBytes": 512,
                        "identity": {"model": model, "firmwareRevision": "SBFKB1D1", "bus": "sata",
                            "busCode": 11, "removable": false},
                        "smartHealth": {"source": "ata", "attributes": attributes, "counters": []},
                    }))
                    .unwrap();
                    let mut details = details;
                    details.refresh_ata_health();
                    black_box((details.unsupported(), details.ata_health.is_some()));
                }
            });
    }
}
