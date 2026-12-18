//! The fixed, read-only sensor snapshot returned by the privileged broker.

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
    Svi2,
    Svi3,
}

impl CpuSensorSource {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Msr => "msr",
            Self::Smu => "smu",
            Self::Svi2 => "svi2",
            Self::Svi3 => "svi3",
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
    pub group: u16,
    pub processor: u8,
    pub celsius: Option<f32>,
    pub distance_to_limit: Option<f32>,
    pub clock_mhz: Option<f32>,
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

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct CpuFanReading {
    pub channel: u8,
    pub rpm: f32,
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
        }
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
    pub state: SensorState,
    /// Older builds sharing this development protocol have no memory operation.
    pub memory_snapshot_available: bool,
    pub package_celsius: Option<f32>,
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
    pub thermal_throttling: Option<bool>,
    pub board_sensor: Option<String>,
    pub board_fans: Vec<CpuFanReading>,
    pub board_metrics: Vec<BoardMetric>,
    pub limits: Vec<CpuLimitStatus>,
}

/// The CPU temperature shown in the interface and written to history.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "String", into = "String")]
pub enum CpuTemperatureSource {
    /// The package sensor, with the hottest core as its fallback.
    #[default]
    Package,
    /// The mean of the reported core temperatures, with the package sensor
    /// as its fallback.
    CoreAverage,
}

impl From<String> for CpuTemperatureSource {
    fn from(name: String) -> Self {
        match name.as_str() {
            "coreAverage" => Self::CoreAverage,
            _ => Self::default(),
        }
    }
}

impl From<CpuTemperatureSource> for String {
    fn from(source: CpuTemperatureSource) -> Self {
        match source {
            CpuTemperatureSource::Package => "package",
            CpuTemperatureSource::CoreAverage => "coreAverage",
        }
        .into()
    }
}

impl CpuTemperatureSource {
    /// Whether this is the default package reading.
    pub fn is_package(&self) -> bool {
        *self == Self::Package
    }

    /// The temperature from the package reading and the available core
    /// readings, ignoring unavailable values. Core average falls back to the
    /// package reading, which itself falls back to the hottest core.
    pub fn select(self, package: Option<f32>, cores: impl Iterator<Item = f32>) -> Option<f32> {
        let package = package.filter(|value| value.is_finite());
        let mut sum = 0.0f32;
        let mut count = 0u32;
        let mut hottest: Option<f32> = None;
        for value in cores.filter(|value| value.is_finite()) {
            sum += value;
            count += 1;
            hottest = Some(hottest.map_or(value, |highest| highest.max(value)));
        }
        match self {
            Self::Package => package.or(hottest),
            Self::CoreAverage => (count > 0)
                .then(|| sum / count as f32)
                .or(package)
                .or(hottest),
        }
    }
}

impl CpuSensors {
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

    /// The temperature selected in the settings. Core average falls back to
    /// the package temperature when no core reports one.
    pub fn temperature_celsius(&self, source: CpuTemperatureSource) -> Option<f32> {
        source.select(
            self.package_celsius,
            self.core_temperatures.iter().map(|core| core.celsius),
        )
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

    fn read(package: Option<f32>, cores: &[f32]) -> CpuSensors {
        CpuSensors {
            package_celsius: package,
            core_temperatures: cores
                .iter()
                .enumerate()
                .map(|(processor, &celsius)| CoreTemperature {
                    processor: processor as u8,
                    celsius,
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        }
    }

    #[test]
    fn source_selects_package_or_core_average_with_fallbacks() {
        let both = read(Some(70.0), &[50.0, 60.0]);
        assert_eq!(
            both.temperature_celsius(CpuTemperatureSource::Package),
            Some(70.0)
        );
        assert_eq!(
            both.temperature_celsius(CpuTemperatureSource::CoreAverage),
            Some(55.0)
        );
        let cores_only = read(None, &[50.0, 62.0]);
        assert_eq!(
            cores_only.temperature_celsius(CpuTemperatureSource::Package),
            Some(62.0)
        );
        assert_eq!(
            cores_only.temperature_celsius(CpuTemperatureSource::CoreAverage),
            Some(56.0)
        );
        let partial = read(None, &[f32::NAN, 61.0]);
        assert_eq!(
            partial.temperature_celsius(CpuTemperatureSource::CoreAverage),
            Some(61.0)
        );
        let package_only = read(Some(64.0), &[]);
        assert_eq!(
            package_only.temperature_celsius(CpuTemperatureSource::CoreAverage),
            Some(64.0)
        );
        let neither = read(None, &[]);
        assert_eq!(
            neither.temperature_celsius(CpuTemperatureSource::Package),
            None
        );
        assert_eq!(
            neither.temperature_celsius(CpuTemperatureSource::CoreAverage),
            None
        );
    }

    #[test]
    fn temperature_source_round_trips_and_unknown_names_read_as_package() {
        for source in [
            CpuTemperatureSource::Package,
            CpuTemperatureSource::CoreAverage,
        ] {
            let saved = serde_json::to_string(&source).unwrap();
            assert_eq!(
                serde_json::from_str::<CpuTemperatureSource>(&saved).unwrap(),
                source
            );
        }
        let old: CpuTemperatureSource = serde_json::from_str(r#""brandNew""#).unwrap();
        assert_eq!(old, CpuTemperatureSource::Package);
    }
}
