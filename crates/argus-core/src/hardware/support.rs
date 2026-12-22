//! Hardware whose readings Argus does not decode yet. Each gap has a code
//! that names the hardware and nothing of its owner: the pages, the log, the
//! support report and the issue title all use it, so reports of the same
//! hardware find each other.

use super::{CpuInfo, CpuMetric, CpuSensors, Hardware, SensorState, SmuState};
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

/// One reading of the whole table, with what the other sensors read then.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SmuTableFrame {
    /// Since the first frame was asked for.
    pub elapsed_ms: u32,
    /// The table as 32-bit words, most of them `f32` bits.
    pub words: Vec<u32>,
    /// From MSR and SMN, independent of the table.
    pub readings: CpuSensors,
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
    BoardChip { id: u16, code: String },
}

impl SupportGap {
    pub fn code(&self) -> &str {
        match self {
            Self::Processor { code, .. }
            | Self::SmuTable { code, .. }
            | Self::BoardChip { code, .. } => code,
        }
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
            Self::BoardChip { .. } => "chipId",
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
pub fn support_gaps(hardware: &Hardware) -> Vec<SupportGap> {
    let Some(sensors) = &hardware.cpu_sensors else {
        return Vec::new();
    };
    // A battery means a laptop: its fans belong to an embedded controller,
    // which is out of scope whatever chip answers at the same port.
    gaps(&hardware.cpu, sensors, hardware.batteries.is_empty())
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

    fn admit(&mut self, code: &str) -> bool {
        // Bounded: a chip that answers something else each time is not a gap.
        self.written.len() < 16 && self.written.insert(code.to_owned())
    }
}

#[cfg(test)]
mod tests {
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
        hardware.batteries.push(Default::default());
        assert!(support_gaps(&hardware).is_empty());
        hardware.cpu_sensors = None;
        assert!(support_gaps(&hardware).is_empty());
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
