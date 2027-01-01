//! The fixed, read-only sensor snapshot returned by the privileged broker.

use super::{UnsupportedCpu, UnsupportedSmuTable};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum SensorState {
    #[default]
    Pending,
    ServiceUnavailable,
    DriverUnavailable,
    ModuleRejected,
    Unsupported,
    NoData,
    Ready,
}

impl SensorState {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::ServiceUnavailable => "serviceUnavailable",
            Self::DriverUnavailable => "driverUnavailable",
            Self::ModuleRejected => "moduleRejected",
            Self::Unsupported => "unsupported",
            Self::NoData => "noData",
            Self::Ready => "ready",
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct CoreTemperature {
    pub group: u16,
    pub processor: u8,
    pub celsius: f32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct CcdTemperature {
    pub index: u8,
    pub celsius: f32,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "camelCase")]
pub enum CpuMetricKind {
    #[default]
    RingMhz,
    RingMinMhz,
    RingMaxMhz,
    RingMultiplier,
    PptPercent,
    TdcPercent,
    EdcPercent,
    CoreSmuVoltage,
    VddioWatts,
    Vdd18Watts,
    MemoryIoVolts,
    GraphicsMhz,
    CoreVoltage,
    CoreCurrent,
    CoreRailWatts,
    CoreRailVid,
    CoreVrmCelsius,
    SecondCoreVoltage,
    SecondCoreCurrent,
    SecondCoreRailWatts,
    SecondCoreRailVid,
    SecondCoreVrmCelsius,
    SocVoltage,
    SocVoltageSetpoint,
    SocCurrent,
    SocRailWatts,
    SocVid,
    SocVrmCelsius,
    MiscVoltage,
    MiscCurrent,
    MiscRailWatts,
    MiscVid,
    MiscVrmCelsius,
    CoresWatts,
    SocWatts,
    MiscWatts,
    GraphicsWatts,
    MemoryWatts,
    PlatformWatts,
    PptWatts,
    PptLimitWatts,
    PptFastWatts,
    PptFastLimitWatts,
    PptSlowWatts,
    TdcAmps,
    TdcLimitAmps,
    EdcAmps,
    EdcLimitAmps,
    Pl1Watts,
    Pl2Watts,
    Pl1Seconds,
    Pl2Seconds,
    TdpWatts,
    ThermalLimitCelsius,
    /// ACPI `_CRT` critical trip point, not an Intel TjMax or AMD TjMax.
    CriticalTripCelsius,
    AverageMhz,
    EffectiveMhz,
    BusMhz,
    FabricMhz,
    UncoreMhz,
    MemoryMhz,
    SocCelsius,
    IoDieCelsius,
    L3Ccd1Celsius,
    L3Ccd2Celsius,
    VddpVolts,
    VddgIodVolts,
    VddgCcdVolts,
    NorthbridgeVidVolts,
}

impl CpuMetricKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::RingMhz => "ringMhz",
            Self::RingMinMhz => "ringMinMhz",
            Self::RingMaxMhz => "ringMaxMhz",
            Self::RingMultiplier => "ringMultiplier",
            Self::PptPercent => "pptPercent",
            Self::TdcPercent => "tdcPercent",
            Self::EdcPercent => "edcPercent",
            Self::CoreSmuVoltage => "coreSmuVoltage",
            Self::VddioWatts => "vddioWatts",
            Self::Vdd18Watts => "vdd18Watts",
            Self::MemoryIoVolts => "memoryIoVolts",
            Self::GraphicsMhz => "graphicsMhz",
            Self::CoreVoltage => "coreVoltage",
            Self::CoreCurrent => "coreCurrent",
            Self::CoreRailWatts => "coreRailWatts",
            Self::CoreRailVid => "coreRailVid",
            Self::CoreVrmCelsius => "coreVrmCelsius",
            Self::SecondCoreVoltage => "secondCoreVoltage",
            Self::SecondCoreCurrent => "secondCoreCurrent",
            Self::SecondCoreRailWatts => "secondCoreRailWatts",
            Self::SecondCoreRailVid => "secondCoreRailVid",
            Self::SecondCoreVrmCelsius => "secondCoreVrmCelsius",
            Self::SocVoltage => "socVoltage",
            Self::SocVoltageSetpoint => "socVoltageSetpoint",
            Self::SocCurrent => "socCurrent",
            Self::SocRailWatts => "socRailWatts",
            Self::SocVid => "socVid",
            Self::SocVrmCelsius => "socVrmCelsius",
            Self::MiscVoltage => "miscVoltage",
            Self::MiscCurrent => "miscCurrent",
            Self::MiscRailWatts => "miscRailWatts",
            Self::MiscVid => "miscVid",
            Self::MiscVrmCelsius => "miscVrmCelsius",
            Self::CoresWatts => "coresWatts",
            Self::SocWatts => "socWatts",
            Self::MiscWatts => "miscWatts",
            Self::GraphicsWatts => "graphicsWatts",
            Self::MemoryWatts => "memoryWatts",
            Self::PlatformWatts => "platformWatts",
            Self::PptWatts => "pptWatts",
            Self::PptLimitWatts => "pptLimitWatts",
            Self::PptFastWatts => "pptFastWatts",
            Self::PptFastLimitWatts => "pptFastLimitWatts",
            Self::PptSlowWatts => "pptSlowWatts",
            Self::TdcAmps => "tdcAmps",
            Self::TdcLimitAmps => "tdcLimitAmps",
            Self::EdcAmps => "edcAmps",
            Self::EdcLimitAmps => "edcLimitAmps",
            Self::Pl1Watts => "pl1Watts",
            Self::Pl2Watts => "pl2Watts",
            Self::Pl1Seconds => "pl1Seconds",
            Self::Pl2Seconds => "pl2Seconds",
            Self::TdpWatts => "tdpWatts",
            Self::ThermalLimitCelsius => "thermalLimitCelsius",
            Self::CriticalTripCelsius => "criticalTripCelsius",
            Self::AverageMhz => "averageMhz",
            Self::EffectiveMhz => "effectiveMhz",
            Self::BusMhz => "busMhz",
            Self::FabricMhz => "fabricMhz",
            Self::UncoreMhz => "uncoreMhz",
            Self::MemoryMhz => "memoryMhz",
            Self::SocCelsius => "socCelsius",
            Self::IoDieCelsius => "ioDieCelsius",
            Self::L3Ccd1Celsius => "l3Ccd1Celsius",
            Self::L3Ccd2Celsius => "l3Ccd2Celsius",
            Self::VddpVolts => "vddpVolts",
            Self::VddgIodVolts => "vddgIodVolts",
            Self::VddgCcdVolts => "vddgCcdVolts",
            Self::NorthbridgeVidVolts => "northbridgeVidVolts",
        }
    }
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "camelCase")]
pub enum CpuSensorSource {
    #[default]
    Msr,
    Smu,
    /// AMD SMN register read through the privileged service.
    Smn,
    Svi2,
    Svi3,
    /// ACPI thermal zone read by the privileged service (ARM64 QCOM path).
    Acpi,
}

impl CpuSensorSource {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Msr => "msr",
            Self::Smu => "smu",
            Self::Smn => "smn",
            Self::Svi2 => "svi2",
            Self::Svi3 => "svi3",
            Self::Acpi => "acpi",
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct CpuMetric {
    pub kind: CpuMetricKind,
    pub value: f32,
    pub source: CpuSensorSource,
}

/// One physical core; SMT siblings share energy and thermal sensors.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct CpuCoreSensors {
    pub core: u32,
    /// Service-local. Only an explicit support sample carries the verified map.
    #[serde(skip)]
    pub smu_slot: Option<u8>,
    pub group: u16,
    pub processor: u8,
    pub celsius: Option<f32>,
    pub distance_to_limit: Option<f32>,
    pub clock_mhz: Option<f32>,
    /// Client-local provenance for clocks filled from the Windows snapshot.
    #[serde(skip)]
    pub clock_from_windows: bool,
    pub effective_mhz: Option<f32>,
    pub watts: Option<f32>,
    /// Requested voltage, never presented as a measured supply voltage.
    pub vid: Option<f32>,
    pub multiplier: Option<f32>,
    pub c0_percent: Option<f32>,
    pub thermal_throttling: Option<bool>,
    pub voltage: Option<f32>,
    pub smu_c0_percent: Option<f32>,
    pub c1_percent: Option<f32>,
    pub c6_percent: Option<f32>,
    pub os_c1_percent: Option<f32>,
    pub os_c2_percent: Option<f32>,
    pub os_c3_percent: Option<f32>,
    pub efficient: bool,
    pub limits: Vec<CpuLimitStatus>,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "camelCase")]
pub enum CpuLimitReason {
    #[default]
    Thermal,
    Prochot,
    CriticalTemperature,
    Power,
    Current,
    CrossDomain,
    // From Intel's core performance limit reasons register.
    PowerLimit1,
    PowerLimit2,
    MaxTurbo,
    TurboAttenuation,
    VrThermal,
    AverageThermal,
    Residency,
    Other,
}

impl CpuLimitReason {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Thermal => "thermal",
            Self::Prochot => "prochot",
            Self::CriticalTemperature => "criticalTemperature",
            Self::Power => "power",
            Self::Current => "current",
            Self::CrossDomain => "crossDomain",
            Self::PowerLimit1 => "powerLimit1",
            Self::PowerLimit2 => "powerLimit2",
            Self::MaxTurbo => "maxTurbo",
            Self::TurboAttenuation => "turboAttenuation",
            Self::VrThermal => "vrThermal",
            Self::AverageThermal => "averageThermal",
            Self::Residency => "residency",
            Self::Other => "other",
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct CpuLimitStatus {
    pub reason: CpuLimitReason,
    pub active: bool,
    /// Hardware latch since the last external reset; never cleared by Argus.
    pub occurred: bool,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum SmuState {
    #[default]
    Pending,
    Unavailable,
    UnsupportedTable,
    Ready,
}

impl SmuState {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Unavailable => "unavailable",
            Self::UnsupportedTable => "unsupportedTable",
            Self::Ready => "ready",
        }
    }
}

/// A probe the service leaves out, as it stopped uncleanly during or soon
/// after the probe's last run.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum SkippedProbe {
    Board,
    Chipset,
    Memory,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct CpuFanReading {
    pub channel: u8,
    pub rpm: f32,
    /// Board connector identifier. The channel remains the stable device ID.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub header: Option<String>,
}

impl CpuFanReading {
    /// Only use short hardware identifiers in captions and public reports.
    pub fn header_name(&self) -> Option<&str> {
        let name = self.header.as_deref()?;
        (name.len() <= 16
            && name.as_bytes().first().is_some_and(u8::is_ascii_uppercase)
            && name.contains('_')
            && name.bytes().all(|b| {
                b.is_ascii_uppercase() || b.is_ascii_digit() || matches!(b, b'_' | b'+' | b'.')
            }))
        .then_some(name)
    }
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum BoardMetricKind {
    #[default]
    Plus5Volts,
    Plus12Volts,
    Plus3v3Volts,
    AvccVolts,
    Standby3v3Volts,
    BatteryVolts,
    VrmCelsius,
    MotherboardCelsius,
    ChipsetCelsius,
    AvsbVolts,
    VcoreVolts,
    SocVolts,
    VddioVolts,
    DramVolts,
    CpuSocketCelsius,
    Probe1Celsius,
    Probe2Celsius,
    Probe3Celsius,
    ChipsetBCelsius,
    #[serde(other)]
    Unknown,
}

impl BoardMetricKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Plus5Volts => "plus5Volts",
            Self::Plus12Volts => "plus12Volts",
            Self::Plus3v3Volts => "plus3v3Volts",
            Self::AvccVolts => "avccVolts",
            Self::Standby3v3Volts => "standby3v3Volts",
            Self::BatteryVolts => "batteryVolts",
            Self::VrmCelsius => "vrmCelsius",
            Self::MotherboardCelsius => "motherboardCelsius",
            Self::ChipsetCelsius => "chipsetCelsius",
            Self::AvsbVolts => "avsbVolts",
            Self::VcoreVolts => "vcoreVolts",
            Self::SocVolts => "socVolts",
            Self::VddioVolts => "vddioVolts",
            Self::DramVolts => "dramVolts",
            Self::CpuSocketCelsius => "cpuSocketCelsius",
            Self::Probe1Celsius => "probe1Celsius",
            Self::Probe2Celsius => "probe2Celsius",
            Self::Probe3Celsius => "probe3Celsius",
            Self::ChipsetBCelsius => "chipsetBCelsius",
            Self::Unknown => "unknown",
        }
    }

    /// The original sensor array is decoded as a closed enum by older clients.
    fn in_original_array(self) -> bool {
        matches!(
            self,
            Self::Plus5Volts
                | Self::Plus12Volts
                | Self::Plus3v3Volts
                | Self::AvccVolts
                | Self::Standby3v3Volts
                | Self::BatteryVolts
                | Self::VrmCelsius
                | Self::MotherboardCelsius
                | Self::ChipsetCelsius
        )
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct BoardMetric {
    pub kind: BoardMetricKind,
    pub value: f32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct IntegratedGpuSensors {
    pub state: SensorState,
    pub temperature_celsius: Option<f32>,
    pub clock_mhz: Option<f32>,
    /// Requested SVID voltage, not a measured supply voltage.
    pub vid_volts: Option<f32>,
    pub slice_clock_stopped: Option<bool>,
    pub unslice_clock_mhz: Option<f32>,
    pub reference_clock_mhz: Option<f32>,
    pub minimum_clock_mhz: Option<f32>,
    pub maximum_clock_mhz: Option<f32>,
    pub memory_clock_mhz: Option<f32>,
    /// Hardware activity counters, distinct from Windows engine busy time.
    pub gt_activity_percent: Option<f32>,
    pub media_activity_percent: Option<f32>,
    pub limits: Vec<IntegratedGpuLimit>,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum IntegratedGpuLimitReason {
    #[default]
    Power,
    Thermal,
    Prochot,
    Current,
    Other,
    Inefficient,
}

impl IntegratedGpuLimitReason {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Power => "power",
            Self::Thermal => "thermal",
            Self::Prochot => "prochot",
            Self::Current => "current",
            Self::Other => "other",
            Self::Inefficient => "inefficient",
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct IntegratedGpuLimit {
    pub reason: IntegratedGpuLimitReason,
    pub active: bool,
    pub occurred: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct CpuSensors {
    /// Service-local timing of a potential SMU reference. Only relative
    /// durations of an explicit sample cross the service boundary.
    #[serde(skip)]
    pub reference_started: Option<std::time::Instant>,
    #[serde(skip)]
    pub package_interval_ms: Option<u32>,
    #[serde(skip)]
    pub held_control: bool,
    #[serde(skip)]
    pub held_ccd: bool,
    pub state: SensorState,
    /// Why the state is `Unsupported`; older services do not say.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unsupported_cpu: Option<UnsupportedCpu>,
    /// Older builds sharing this development protocol have no memory operation.
    pub memory_snapshot_available: bool,
    pub package_celsius: Option<f32>,
    /// Where `package_celsius` came from; older services leave it unset.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub package_source: Option<CpuSensorSource>,
    /// One entry per physical package in CpuInfo::core_sockets order.
    /// A missed reading keeps its position. Single-socket replies omit it.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub socket_celsius: Vec<Option<f32>>,
    /// AMD control temperature; do not silently present Tctl as Tdie.
    pub control_celsius: Option<f32>,
    pub core_temperatures: Vec<CoreTemperature>,
    pub ccd_temperatures: Vec<CcdTemperature>,
    /// Measured SVI2/SVI3 core rail voltage, not the requested VID.
    pub core_voltage: Option<f32>,
    /// Requested voltage, where the processor documents a VID encoding.
    pub core_vid: Option<f32>,
    pub package_watts: Option<f32>,
    pub integrated_gpu: Option<IntegratedGpuSensors>,
    pub metrics: Vec<CpuMetric>,
    pub cores: Vec<CpuCoreSensors>,
    pub smu_state: Option<SmuState>,
    pub smu_table_version: Option<u32>,
    /// Why the table is not decoded; older services do not say.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unsupported_smu_table: Option<UnsupportedSmuTable>,
    pub thermal_throttling: Option<bool>,
    pub board_sensor: Option<String>,
    /// The ID of a Super I/O chip that is found but not supported.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unknown_board_chip: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub board_probe_failure: Option<super::BoardProbeFailure>,
    /// Firmware customer ID of the EC in the compatibility report, if read.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub board_ec_customer: Option<u16>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub skipped_probes: Vec<SkippedProbe>,
    pub board_fans: Vec<CpuFanReading>,
    pub board_metrics: Vec<BoardMetric>,
    /// Separate optional array so clients predating these inputs keep all
    /// their original readings when using a newer service.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub additional_board_metrics: Vec<BoardMetric>,
    pub limits: Vec<CpuLimitStatus>,
}

impl CpuSensors {
    pub fn add_board_reading(&mut self, metric: BoardMetric) {
        let list = if metric.kind.in_original_array() {
            &mut self.board_metrics
        } else {
            &mut self.additional_board_metrics
        };
        // Two controllers on the same board can see the same supply.
        if metric.kind != BoardMetricKind::Unknown && !list.iter().any(|m| m.kind == metric.kind) {
            list.push(metric);
        }
    }

    pub fn board_readings(&self) -> impl Iterator<Item = &BoardMetric> {
        let items = self
            .board_metrics
            .iter()
            .chain(&self.additional_board_metrics)
            .filter(|m| m.kind != BoardMetricKind::Unknown);
        items
            .clone()
            .filter(|m| m.kind.as_str().ends_with("Volts"))
            .chain(items.filter(|m| m.kind.as_str().ends_with("Celsius")))
    }

    pub fn unavailable(state: SensorState) -> Self {
        Self {
            state,
            ..Self::default()
        }
    }

    pub fn metric(&mut self, kind: CpuMetricKind, value: Option<f32>, source: CpuSensorSource) {
        if let Some(value) = value.filter(|v| v.is_finite()) {
            if let Some(existing) = self.metrics.iter_mut().find(|m| m.kind == kind) {
                *existing = CpuMetric {
                    kind,
                    value,
                    source,
                };
            } else {
                self.metrics.push(CpuMetric {
                    kind,
                    value,
                    source,
                });
            }
        }
    }

    pub fn value(&self, kind: CpuMetricKind) -> Option<f32> {
        self.metrics
            .iter()
            .find(|m| m.kind == kind)
            .map(|m| m.value)
    }

    /// Package temperature for history: package sensor first, else the hottest core.
    pub fn history_celsius(&self) -> Option<f32> {
        self.package_celsius.filter(|v| v.is_finite()).or_else(|| {
            self.core_temperatures
                .iter()
                .map(|c| c.celsius)
                .filter(|v| v.is_finite())
                .reduce(f32::max)
        })
    }

    /// Core voltage for history: measured SVI2/SVI3 rail voltage, else average
    /// SMU core voltage, else requested core VID.
    pub fn history_voltage(&self) -> Option<f32> {
        self.core_voltage
            .filter(|v| v.is_finite())
            .or_else(|| {
                self.value(CpuMetricKind::CoreSmuVoltage)
                    .filter(|v| v.is_finite())
            })
            .or_else(|| self.core_vid.filter(|v| v.is_finite()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn newer_board_inputs_leave_the_previous_sensor_array_decodable() {
        use BoardMetricKind as Kind;
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        enum PreviousKind {
            Plus5Volts,
            MotherboardCelsius,
        }
        #[derive(Deserialize)]
        struct PreviousMetric {
            kind: PreviousKind,
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct PreviousFrame {
            board_metrics: Vec<PreviousMetric>,
        }
        let mut frame: CpuSensors = serde_json::from_value(serde_json::json!({
            "boardMetrics":[{"kind":"plus5Volts","value":5.04},{"kind":"motherboardCelsius","value":36.}]
        })).unwrap();
        assert!(frame.additional_board_metrics.is_empty());
        assert!(
            serde_json::to_value(&frame)
                .unwrap()
                .get("additionalBoardMetrics")
                .is_none()
        );
        for kind in [
            Kind::VcoreVolts,
            Kind::CpuSocketCelsius,
            Kind::VcoreVolts,
            Kind::MotherboardCelsius,
        ] {
            frame.add_board_reading(BoardMetric { kind, value: 1.25 });
        }
        let mut wire = serde_json::to_value(&frame).unwrap();
        let previous: PreviousFrame = serde_json::from_value(wire.clone()).unwrap();
        assert_eq!(previous.board_metrics.len(), 2);
        assert!(matches!(
            previous.board_metrics[1].kind,
            PreviousKind::MotherboardCelsius
        ));
        wire["additionalBoardMetrics"]
            .as_array_mut()
            .unwrap()
            .push(serde_json::json!({"kind":"futureInput","value":15.}));
        let next: CpuSensors = serde_json::from_value(wire).unwrap();
        assert_eq!(
            next.board_readings().map(|m| m.kind).collect::<Vec<_>>(),
            [
                Kind::Plus5Volts,
                Kind::VcoreVolts,
                Kind::MotherboardCelsius,
                Kind::CpuSocketCelsius
            ]
        );
    }

    #[test]
    fn board_fan_header_is_optional_in_both_service_directions() {
        #[derive(Deserialize)]
        struct Previous {
            channel: u8,
            rpm: f32,
        }
        let old = serde_json::json!({"channel": 15, "rpm": 814.0});
        let mut fan: CpuFanReading = serde_json::from_value(old.clone()).unwrap();
        assert!(fan.header_name().is_none());
        assert_eq!(serde_json::to_value(&fan).unwrap(), old);
        fan.header = Some("SYS_FAN1".into());
        let current = serde_json::to_vec(&fan).unwrap();
        let previous: Previous = serde_json::from_slice(&current).unwrap();
        assert_eq!(previous.channel, 15);
        assert_eq!(previous.rpm, 814.);
        let roundtrip: CpuFanReading = serde_json::from_slice(&current).unwrap();
        assert_eq!(roundtrip.header_name(), fan.header_name());
        for invalid in ["", "_", "CPU_FAN\n", "CPU_FAN/2", "SYS_FAN1234567890"] {
            fan.header = Some(invalid.into());
            assert_eq!(fan.header_name(), None);
        }
    }

    #[test]
    fn package_temperature_source_is_optional_and_new_source_roundtrips() {
        let legacy: CpuSensors =
            serde_json::from_str(r#"{"packageCelsius":61.5,"state":"ready"}"#).unwrap();
        assert_eq!(legacy.package_source, None);
        assert!(
            serde_json::to_value(&legacy)
                .unwrap()
                .get("packageSource")
                .is_none()
        );
        let frame = CpuSensors {
            state: SensorState::Ready,
            package_celsius: Some(54.25),
            package_source: Some(CpuSensorSource::Acpi),
            metrics: vec![CpuMetric {
                kind: CpuMetricKind::CriticalTripCelsius,
                value: 115.0,
                source: CpuSensorSource::Acpi,
            }],
            ..Default::default()
        };
        let bytes = serde_json::to_vec(&frame).unwrap();
        let decoded: CpuSensors = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(decoded.package_source, Some(CpuSensorSource::Acpi));
        assert_eq!(decoded.package_celsius, Some(54.25));
        assert_eq!(
            decoded.value(CpuMetricKind::CriticalTripCelsius),
            Some(115.0)
        );
        let wire = serde_json::to_value(&frame).unwrap();
        assert_eq!(wire["packageSource"], "acpi");
        assert_eq!(wire["metrics"][0]["kind"], "criticalTripCelsius");
        assert_eq!(wire["metrics"][0]["source"], "acpi");

        let amd = CpuSensors {
            state: SensorState::Ready,
            package_celsius: Some(61.0),
            package_source: Some(CpuSensorSource::Smn),
            ..Default::default()
        };
        let decoded: CpuSensors =
            serde_json::from_slice(&serde_json::to_vec(&amd).unwrap()).unwrap();
        assert_eq!(decoded.package_source, Some(CpuSensorSource::Smn));
        assert_eq!(serde_json::to_value(&amd).unwrap()["packageSource"], "smn");
    }
}
