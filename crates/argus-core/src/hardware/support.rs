//! Hardware whose readings Argus does not decode yet. Each gap has a code
//! that names the hardware and nothing of its owner: the pages, the log, the
//! support report and the issue title all use it, so reports of the same
//! hardware find each other.

use super::disk_details::{DiskDetails, UnsupportedDisk};
use super::{CpuInfo, CpuMetric, CpuSensorSource, CpuSensors, Hardware, SensorState, SmuState};
use serde::{Deserialize, Serialize};

/// Why no reading of a whole processor is supported.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum UnsupportedCpu {
    /// Neither Intel nor AMD.
    Vendor,
    Family,
    /// More than one processor: the readers address the first one only.
    Sockets,
}

/// Why a power table that the processor offers is not decoded.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum UnsupportedSmuTable {
    /// No layout for this table version.
    Version,
    /// The version has a layout, confirmed on other processor models only.
    Processor,
}

/// How a request for frames of a table that is not decoded ended.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum SmuSampleState {
    Sampled,
    /// Nothing is read of a table whose end is not known.
    SizeUnknown,
    /// The table is decoded, or this processor has none.
    NotNeeded,
    /// Another sample runs or has just been taken.
    Busy,
    /// The driver or the processor did not answer.
    #[default]
    Unavailable,
    ServiceUnavailable,
    ServiceOutdated,
}

impl SmuSampleState {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Sampled => "sampled",
            Self::SizeUnknown => "sizeUnknown",
            Self::NotNeeded => "notNeeded",
            Self::Busy => "busy",
            Self::Unavailable => "unavailable",
            Self::ServiceUnavailable => "serviceUnavailable",
            Self::ServiceOutdated => "serviceOutdated",
        }
    }
}

/// Outcomes of the bounded reads in a request. Failed reads have no frame.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum SmuRead {
    Read,
    Failed,
    Empty,
    BusBusy,
}

/// A known chip can fail to expose its fan inputs even after identification.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum BoardProbeFailure {
    Firmware,
    NoInputs,
    Read,
}

/// One reading of the whole table, with what the other sensors read then.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SmuTableFrame {
    /// Since the first frame was asked for.
    pub elapsed_ms: u32,
    /// Completion of the independent read relative to the table, signed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reference_offset_ms: Option<i32>,
    /// Interval over which the package energy difference was measured.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub package_interval_ms: Option<u32>,
    /// The table as 32-bit words, most of them `f32` bits.
    pub words: Vec<u32>,
    /// From MSR and SMN, independent of the table.
    pub readings: CpuSensors,
    /// Ordered exactly like readings.cores, when the physical mapping is known.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub smu_slots: Vec<u8>,
    /// Assigned by the client after the version-specific check.
    #[serde(skip)]
    pub repeated_rails: bool,
    /// What unconfirmed offsets give. Never shown as a reading.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub candidate: Vec<CpuMetric>,
}

/// Frames of a table that is not decoded, for a support report.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SmuTableSample {
    pub version: Option<u32>,
    pub state: SmuSampleState,
    /// The table's size; a frame holds its first page at most.
    pub bytes: u32,
    pub frames: Vec<SmuTableFrame>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub attempts: Vec<SmuRead>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sensor_failure: Option<SensorState>,
}

/// Hardware that Argus finds but does not decode.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SupportGap {
    Processor {
        reason: UnsupportedCpu,
        code: String,
    },
    SmuTable {
        reason: UnsupportedSmuTable,
        version: u32,
        code: String,
    },
    /// A Super I/O chip on the motherboard, by its ID.
    BoardChip {
        id: u16,
        code: String,
        failure: Option<BoardProbeFailure>,
        ec_customer: Option<u16>,
    },
    /// The memory timings: this processor's controller is not read for this
    /// type of memory.
    Memory { kind: String, code: String },
    /// A SATA SSD whose SMART attributes are not decoded.
    Disk { model: String, code: String },
    /// The bridge of a USB enclosure, by its vendor and product ID.
    UsbBridge { id: String, code: String },
}

impl SupportGap {
    pub fn code(&self) -> &str {
        match self {
            Self::Processor { code, .. }
            | Self::SmuTable { code, .. }
            | Self::BoardChip { code, .. }
            | Self::Memory { code, .. }
            | Self::Disk { code, .. }
            | Self::UsbBridge { code, .. } => code,
        }
    }

    /// Whether data from this computer could bring support. Hygon's processors
    /// follow AMD's, but the signed PawnIO module that would read them refuses
    /// any vendor other than AMD: nothing a user sends can change that.
    pub fn reportable(&self) -> bool {
        !matches!(self, Self::Processor { reason: UnsupportedCpu::Vendor, code }
            if code.starts_with("cpu:HygonGenuine:"))
    }

    /// The reason in fixed English words, for the report and the log.
    pub const fn reason(&self) -> &'static str {
        match self {
            Self::Processor { reason, .. } => match reason {
                UnsupportedCpu::Vendor => "vendor",
                UnsupportedCpu::Family => "family",
                UnsupportedCpu::Sockets => "sockets",
            },
            Self::SmuTable { reason, .. } => match reason {
                UnsupportedSmuTable::Version => "tableVersion",
                UnsupportedSmuTable::Processor => "processorModel",
            },
            Self::BoardChip { failure, .. } => match failure {
                Some(BoardProbeFailure::Firmware) => "boardFirmware",
                Some(BoardProbeFailure::NoInputs) => "noFanInputs",
                Some(BoardProbeFailure::Read) => "boardReadFailed",
                None => "chipId",
            },
            Self::Memory { .. } => "memoryController",
            Self::Disk { .. } => "diskModel",
            Self::UsbBridge { .. } => "usbBridge",
        }
    }
}

/// The processor's vendor as CPUID gives it, kept to letters and digits: a
/// virtual machine may answer anything there.
fn vendor(cpu: &CpuInfo) -> String {
    let name: String = cpu
        .vendor
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .take(12)
        .collect();
    if name.is_empty() {
        "unknown".into()
    } else {
        name
    }
}

/// Everything about `hardware` that the kernel sensors found and could not
/// decode. Empty while they are off, start or fail: those say so themselves.
/// Disks are read on their own pages only: see `disk_gap`.
pub fn support_gaps(hardware: &Hardware) -> Vec<SupportGap> {
    let Some(sensors) = &hardware.cpu_sensors else {
        return Vec::new();
    };
    // A battery means a laptop: its fans belong to an embedded controller,
    // which is out of scope whatever chip answers at the same port.
    let mut found = gaps(&hardware.cpu, sensors, hardware.batteries.is_empty());
    // A processor that is not supported at all has said so.
    if !found
        .iter()
        .any(|gap| matches!(gap, SupportGap::Processor { .. }))
    {
        found.extend(memory_gap(hardware));
    }
    found
}

/// The service gives one state for every reason; the ones that are not the
/// controller's are known here: several processors, and memory whose type the
/// firmware does not name or that no supported platform uses.
fn memory_gap(hardware: &Hardware) -> Option<SupportGap> {
    const KINDS: [&str; 6] = ["DDR3", "DDR4", "DDR5", "LPDDR3", "LPDDR4", "LPDDR5"];
    let cpu = &hardware.cpu;
    let kind = hardware.memory.kind.as_deref()?;
    // ARM64 ACPI frames have no memory controller path even if a stale cache
    // carries an unsupported memory frame.
    if hardware
        .cpu_sensors
        .as_ref()
        .is_some_and(|s| s.package_source == Some(CpuSensorSource::Acpi))
    {
        return None;
    }
    let unsupported = hardware.memory_sensors.as_deref()?.timing_state == SensorState::Unsupported;
    (unsupported && cpu.sockets == 1 && KINDS.contains(&kind)).then(|| SupportGap::Memory {
        kind: kind.to_owned(),
        code: format!(
            "memory:{}:{:02X}-{:02X}:{kind}",
            vendor(cpu),
            cpu.family,
            cpu.model
        ),
    })
}

/// A disk's model as part of a code: letters, digits and dots, everything
/// else as one hyphen. None where nothing is left to tell models apart.
pub fn model_code(model: &str) -> Option<String> {
    let mut code = String::new();
    for c in model.chars() {
        if c.is_ascii_alphanumeric() || (c == '.' && !code.is_empty()) {
            code.push(c);
        } else if !code.is_empty() && !code.ends_with('-') {
            code.push('-');
        }
        if code.len() >= 48 {
            break;
        }
    }
    let code = code.trim_end_matches(['-', '.']);
    (code.len() > 1).then(|| code.to_owned())
}

/// What support for this disk is missing, from the details its page reads.
pub fn disk_gap(details: &DiskDetails) -> Option<SupportGap> {
    match details.unsupported()? {
        UnsupportedDisk::SolidState => {
            let model = details.drive_model()?.trim();
            Some(SupportGap::Disk {
                model: model.to_owned(),
                code: format!("disk:{}", model_code(model)?),
            })
        }
        UnsupportedDisk::UsbBridge => {
            let device = details.usb_device?;
            let id = format!("{:04X}:{:04X}", device.vendor_id, device.product_id);
            Some(SupportGap::UsbBridge {
                code: format!("usb-bridge:{id}"),
                id,
            })
        }
    }
}

fn gaps(cpu: &CpuInfo, sensors: &CpuSensors, board: bool) -> Vec<SupportGap> {
    let mut found = Vec::new();
    if sensors.state == SensorState::Unsupported
        && let Some(reason) = sensors.unsupported_cpu
    {
        let mut code = format!("cpu:{}:{:02X}-{:02X}", vendor(cpu), cpu.family, cpu.model);
        if reason == UnsupportedCpu::Sockets {
            code.push_str(&format!(":{}S", cpu.sockets));
        }
        found.push(SupportGap::Processor { reason, code });
    }
    if sensors.smu_state == Some(SmuState::UnsupportedTable)
        && let Some(version) = sensors.smu_table_version
    {
        let reason = sensors
            .unsupported_smu_table
            .unwrap_or(UnsupportedSmuTable::Version);
        let mut code = format!("amd-smu:{version:08X}");
        if reason == UnsupportedSmuTable::Processor {
            code.push_str(&format!(":{:02X}-{:02X}", cpu.family, cpu.model));
        }
        found.push(SupportGap::SmuTable {
            reason,
            version,
            code,
        });
    }
    if board && let Some(id) = sensors.unknown_board_chip {
        found.push(SupportGap::BoardChip {
            id,
            failure: sensors.board_probe_failure,
            ec_customer: sensors
                .board_ec_customer
                .filter(|v| !matches!(v, 0 | 0xffff)),
            code: format!("superio:{id:04X}"),
        });
    }
    found
}

/// Writes each gap to the log once per start, so a log attached to any issue
/// names the hardware.
#[derive(Default)]
pub struct SupportLog {
    written: std::collections::BTreeSet<String>,
}

impl SupportLog {
    pub fn note(&mut self, hardware: &Hardware) {
        for gap in support_gaps(hardware) {
            if self.admit(gap.code()) {
                log::info!(
                    target: "argus_diagnostics",
                    "hardware support; item={}; reason={}; cpu={} {:02X}h/{:02X}h/{:X}",
                    gap.code(),
                    gap.reason(),
                    vendor(&hardware.cpu),
                    hardware.cpu.family,
                    hardware.cpu.model,
                    hardware.cpu.stepping,
                );
            }
        }
    }

    /// The same for a disk, with what tells its variants apart.
    pub fn note_disk(&mut self, details: &DiskDetails) {
        let Some(gap) = disk_gap(details) else {
            return;
        };
        if self.admit(gap.code()) {
            let firmware = details.drive_firmware().and_then(model_code);
            let revision = details.usb_device.and_then(|device| device.revision);
            log::info!(
                target: "argus_diagnostics",
                "hardware support; item={}; reason={}; firmware={}; usb revision={}",
                gap.code(),
                gap.reason(),
                firmware.as_deref().unwrap_or("unknown"),
                revision.map_or_else(|| "n/a".to_owned(), |r| format!("{r:04X}")),
            );
        }
    }

    fn admit(&mut self, code: &str) -> bool {
        // Bounded: a chip that answers something else each time is not a gap.
        self.written.len() < 16 && self.written.insert(code.to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::super::{MemoryInfo, MemorySensors};
    use super::*;

    fn cpu(vendor: &str, family: u32, model: u32, sockets: u32) -> CpuInfo {
        CpuInfo {
            vendor: vendor.into(),
            family,
            model,
            sockets,
            ..Default::default()
        }
    }

    fn codes(cpu: &CpuInfo, sensors: &CpuSensors) -> Vec<String> {
        gaps(cpu, sensors, true)
            .iter()
            .map(|gap| gap.code().to_owned())
            .collect()
    }

    #[test]
    fn a_table_is_named_by_version_and_by_processor_where_that_is_the_reason() {
        let phoenix = cpu("AuthenticAMD", 0x19, 0x74, 1);
        let mut sensors = CpuSensors {
            state: SensorState::Ready,
            smu_state: Some(SmuState::UnsupportedTable),
            smu_table_version: Some(0x4c0007),
            unsupported_smu_table: Some(UnsupportedSmuTable::Version),
            ..Default::default()
        };
        assert_eq!(codes(&phoenix, &sensors), ["amd-smu:004C0007"]);
        sensors.unsupported_smu_table = Some(UnsupportedSmuTable::Processor);
        assert_eq!(codes(&phoenix, &sensors), ["amd-smu:004C0007:19-74"]);
        // A service from before the reason existed.
        sensors.unsupported_smu_table = None;
        assert_eq!(codes(&phoenix, &sensors), ["amd-smu:004C0007"]);
        for state in [SmuState::Pending, SmuState::Unavailable, SmuState::Ready] {
            sensors.smu_state = Some(state);
            assert!(codes(&phoenix, &sensors).is_empty());
        }
    }

    #[test]
    fn an_unsupported_processor_says_why_and_only_when_the_service_does() {
        let mut sensors = CpuSensors::unavailable(SensorState::Unsupported);
        let server = cpu("GenuineIntel", 6, 0x3f, 2);
        assert!(codes(&server, &sensors).is_empty());
        sensors.unsupported_cpu = Some(UnsupportedCpu::Sockets);
        assert_eq!(codes(&server, &sensors), ["cpu:GenuineIntel:06-3F:2S"]);
        sensors.unsupported_cpu = Some(UnsupportedCpu::Vendor);
        assert_eq!(
            codes(&cpu("HygonGenuine", 0x18, 1, 1), &sensors),
            ["cpu:HygonGenuine:18-01"]
        );
        for (vendor, reportable) in [("HygonGenuine", false), ("CentaurHauls", true)] {
            let found = gaps(&cpu(vendor, 7, 0x3b, 1), &sensors, true);
            assert_eq!(found[0].reportable(), reportable, "{vendor}");
        }
        assert_eq!(
            codes(&cpu(" \n`x` ", 0, 0, 1), &sensors),
            ["cpu:x:00-00"],
            "nothing else of the vendor string gets into the code"
        );
        // A driver or service at fault is no gap in support.
        for state in [
            SensorState::Pending,
            SensorState::ServiceUnavailable,
            SensorState::DriverUnavailable,
        ] {
            sensors.state = state;
            assert!(codes(&server, &sensors).is_empty());
        }
    }

    #[test]
    fn an_unknown_board_chip_counts_only_without_a_battery() {
        let mut hardware = Hardware {
            cpu_sensors: Some(CpuSensors {
                state: SensorState::Ready,
                unknown_board_chip: Some(0x8689),
                ..Default::default()
            }),
            ..Default::default()
        };
        assert_eq!(support_gaps(&hardware)[0].code(), "superio:8689");
        for (failure, reason) in [
            (None, "chipId"),
            (Some(BoardProbeFailure::Firmware), "boardFirmware"),
            (Some(BoardProbeFailure::NoInputs), "noFanInputs"),
            (Some(BoardProbeFailure::Read), "boardReadFailed"),
        ] {
            hardware.cpu_sensors.as_mut().unwrap().board_probe_failure = failure;
            assert_eq!(support_gaps(&hardware)[0].reason(), reason);
        }
        hardware.batteries.push(Default::default());
        assert!(support_gaps(&hardware).is_empty());
        hardware.cpu_sensors = None;
        assert!(support_gaps(&hardware).is_empty());
    }

    fn with_memory(state: SensorState, kind: Option<&str>) -> Hardware {
        Hardware {
            cpu: std::sync::Arc::new(cpu("GenuineIntel", 6, 0x55, 1)),
            cpu_sensors: Some(CpuSensors {
                state: SensorState::Ready,
                ..Default::default()
            }),
            memory_sensors: Some(std::sync::Arc::new(MemorySensors {
                timing_state: state,
                ..Default::default()
            })),
            memory: std::sync::Arc::new(MemoryInfo {
                kind: kind.map(Into::into),
                ..Default::default()
            }),
            ..Default::default()
        }
    }

    #[test]
    fn memory_is_named_by_its_controller_and_type() {
        let codes = |hardware: &Hardware| -> Vec<String> {
            support_gaps(hardware)
                .iter()
                .map(|gap| gap.code().to_owned())
                .collect()
        };
        let unsupported = SensorState::Unsupported;
        assert_eq!(
            codes(&with_memory(unsupported, Some("DDR4"))),
            ["memory:GenuineIntel:06-55:DDR4"]
        );
        // The firmware does not say what it is, as in a virtual machine.
        for kind in [None, Some("DRAM"), Some("DDR2")] {
            assert!(
                codes(&with_memory(unsupported, kind)).is_empty(),
                "{kind:?}"
            );
        }
        // A processor that is not supported is the one gap to report.
        let mut hardware = with_memory(unsupported, Some("DDR4"));
        hardware.cpu_sensors = Some(CpuSensors {
            unsupported_cpu: Some(UnsupportedCpu::Family),
            ..CpuSensors::unavailable(SensorState::Unsupported)
        });
        assert_eq!(codes(&hardware), ["cpu:GenuineIntel:06-55"]);
        for state in [
            SensorState::Ready,
            SensorState::NoData,
            SensorState::ServiceUnavailable,
        ] {
            assert!(
                codes(&with_memory(state, Some("DDR4"))).is_empty(),
                "{state:?}"
            );
        }
    }

    #[test]
    fn arm64_qualcomm_without_a_supported_thermal_zone_reports_processor_not_memory() {
        let mut hardware = with_memory(SensorState::Unsupported, Some("LPDDR5"));
        hardware.cpu = std::sync::Arc::new(cpu("Qualcomm", 0, 0, 1));
        hardware.cpu_sensors = Some(CpuSensors {
            unsupported_cpu: Some(UnsupportedCpu::Family),
            ..CpuSensors::unavailable(SensorState::Unsupported)
        });
        let gaps = support_gaps(&hardware);
        assert_eq!(gaps.len(), 1);
        assert!(gaps[0].reportable());
        match &gaps[0] {
            SupportGap::Processor {
                reason: UnsupportedCpu::Family,
                code,
            } => assert!(code.starts_with("cpu:Qualcomm:"), "{code}"),
            other => panic!("expected a reportable processor family gap, got {other:?}"),
        }
    }

    #[test]
    fn arm64_non_qualcomm_without_a_supported_thermal_zone_reports_vendor() {
        let mut hardware = with_memory(SensorState::Unsupported, Some("LPDDR5"));
        hardware.cpu = std::sync::Arc::new(cpu("MediaTek", 0, 0, 1));
        hardware.cpu_sensors = Some(CpuSensors {
            unsupported_cpu: Some(UnsupportedCpu::Vendor),
            ..CpuSensors::unavailable(SensorState::Unsupported)
        });
        let gaps = support_gaps(&hardware);
        assert_eq!(gaps.len(), 1);
        assert!(gaps[0].reportable());
        match &gaps[0] {
            SupportGap::Processor {
                reason: UnsupportedCpu::Vendor,
                code,
            } => assert!(code.starts_with("cpu:MediaTek:"), "{code}"),
            other => panic!("expected a reportable processor vendor gap, got {other:?}"),
        }
    }

    #[test]
    fn acpi_package_temperature_suppresses_stale_memory_gap() {
        let mut hardware = with_memory(SensorState::Unsupported, Some("LPDDR5"));
        hardware.cpu = std::sync::Arc::new(cpu("Qualcomm", 0, 0, 1));
        hardware.cpu_sensors = Some(CpuSensors {
            state: SensorState::Ready,
            package_celsius: Some(55.0),
            package_source: Some(CpuSensorSource::Acpi),
            ..Default::default()
        });
        let gaps = support_gaps(&hardware);
        assert!(
            gaps.iter()
                .all(|gap| !matches!(gap, SupportGap::Memory { .. })),
            "{gaps:?}"
        );
    }

    fn disk(value: serde_json::Value) -> DiskDetails {
        let mut details = serde_json::json!({
            "index": 1, "queriedAt": 0, "volumes": [], "viaService": true, "queries": [],
            "capacityBytes": 1_000_204_886_016_u64, "solidState": true,
            "identity": {"model": "Contoso  SSD_1TB", "bus": "sata", "busCode": 11, "removable": false},
        });
        for (key, value) in value.as_object().unwrap() {
            details[key] = value.clone();
        }
        let mut details: DiskDetails = serde_json::from_value(details).unwrap();
        details.refresh_ata_health();
        details
    }

    fn disk_code(value: serde_json::Value) -> Option<String> {
        disk_gap(&disk(value)).map(|gap| gap.code().to_owned())
    }

    #[test]
    fn an_ssd_counts_once_its_attributes_are_read_and_not_decoded() {
        use serde_json::json;
        let smart = json!({
            "source": "ata", "counters": [],
            "attributes": [{"id": 9, "flags": 50, "current": 100, "worst": 100, "threshold": 0, "raw": [1, 0, 0, 0, 0, 0], "failing": false}]
        });
        assert_eq!(
            disk_code(json!({"smartHealth": smart})).as_deref(),
            Some("disk:Contoso-SSD-1TB")
        );
        // The model behind a USB adapter, not the adapter's.
        assert_eq!(
            disk_code(json!({"smartHealth": smart, "ataIdentity": {"model": "Contoso S500"}}))
                .as_deref(),
            Some("disk:Contoso-S500")
        );
        // A decoded family, a hard disk, and attributes that were not read.
        for other in [
            json!({"smartHealth": smart, "ataIdentity": {"model": "Samsung SSD 860 EVO 1TB"}}),
            json!({"smartHealth": smart, "solidState": false}),
            json!({"smartHealth": smart, "solidState": null}),
            json!({"smartHealth": {"source": "windows", "attributes": [], "counters": []}}),
            json!({}),
        ] {
            assert_eq!(disk_code(other.clone()), None, "{other}");
        }
    }

    #[test]
    fn a_bridge_counts_when_it_refused_and_no_table_lists_it() {
        use serde_json::{Value, json};
        let usb = |vendor: u16, product: u16, state: &str, change: Value| {
            let mut value = json!({
                "identity": {"model": "Contoso Enclosure", "bus": "usb", "busCode": 7, "removable": false},
                "usbDevice": {"vendorId": vendor, "productId": product, "revision": 0x0214},
                "queries": [{"query": "ataIdentity", "state": state}],
            });
            for (key, item) in change.as_object().unwrap() {
                value[key] = item.clone();
            }
            disk_code(value)
        };
        let code = Some("usb-bridge:152D:0580".to_owned());
        assert_eq!(usb(0x152d, 0x0580, "unsupported", json!({})), code);
        assert_eq!(usb(0x152d, 0x0580, "invalidData", json!({})), code);
        // Listed: the bridge or the drive refused commands of its own.
        assert_eq!(usb(0x0bda, 0x9210, "unsupported", json!({})), None);
        // Nothing was learned about the bridge.
        for state in ["accessDenied", "unavailable", "ready"] {
            assert_eq!(usb(0x152d, 0x0580, state, json!({})), None, "{state}");
        }
        // Memory sticks, empty readers, and a disk that says how it is.
        for change in [
            json!({"identity": {"model": "Stick", "bus": "usb", "busCode": 7, "removable": true}}),
            json!({"capacityBytes": 0}),
            json!({"queries": []}),
            json!({"smartHealth": {"source": "scsi", "temperatureCelsius": 30.0, "attributes": [], "counters": []}}),
        ] {
            assert_eq!(
                usb(0x152d, 0x0580, "unsupported", change.clone()),
                None,
                "{change}"
            );
        }
    }

    #[test]
    fn a_model_keeps_to_what_a_code_may_hold() {
        let code = |model: &str| model_code(model);
        assert_eq!(
            code(" SPCC Solid State Disk ").as_deref(),
            Some("SPCC-Solid-State-Disk")
        );
        assert_eq!(code("..A/B..").as_deref(), Some("A-B"));
        assert_eq!(code("中文"), None);
        assert!(code(&"x".repeat(200)).unwrap().len() <= 48);
    }

    #[test]
    fn each_code_is_logged_once() {
        let mut log = SupportLog::default();
        assert!(log.admit("amd-smu:004C0007"));
        assert!(!log.admit("amd-smu:004C0007"));
        assert!(log.admit("superio:8689"));
        for index in 0..100 {
            log.admit(&format!("superio:{index:04X}"));
        }
        assert_eq!(log.written.len(), 16);
    }
}
