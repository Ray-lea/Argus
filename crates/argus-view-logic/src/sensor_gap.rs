//! Why a reading that only the kernel sensors give is missing, and what the
//! monitors, the reading card and the pages show in its place. A bare "—"
//! for the CPU's temperature reads as a fault of Argus's own, when the
//! sensors are only off, as they are until turned on (#448).

use argus_core::hardware::{
    BoardMetricKind, CpuSensorSource, CpuSensors, SensorState, SkippedProbe,
};

/// Why the kernel sensors give no reading.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SensorGap {
    /// Off in Settings → Permissions, as they are until turned on.
    Off,
    /// On, but the privileged service, the driver or its module stands in
    /// the way, or nothing valid was read yet.
    Failing(SensorState),
    /// This build or this processor gives no such reading.
    Unsupported,
}

fn acpi_package_temporarily_missing(sensors: &CpuSensors) -> bool {
    sensors.state == SensorState::Ready
        && sensors.package_source == Some(CpuSensorSource::Acpi)
        && sensors.package_celsius.is_none()
}

impl SensorGap {
    /// The gap as the kernel sensors stand: whether this build reads them
    /// at all, whether they are turned on, and what the last sample found
    /// of them. None while they start (or before the first sample), and
    /// once they read: a value still missing then is one this processor
    /// does not give, which `for_missing` tells.
    pub fn of(supported: bool, enabled: bool, sensors: Option<&CpuSensors>) -> Option<Self> {
        if !supported {
            return Some(Self::Unsupported);
        }
        if !enabled {
            return Some(Self::Off);
        }
        match sensors?.state {
            SensorState::Pending | SensorState::Ready => None,
            SensorState::Unsupported => Some(Self::Unsupported),
            state @ (SensorState::ServiceUnavailable
            | SensorState::DriverUnavailable
            | SensorState::ModuleRejected
            | SensorState::NoData) => Some(Self::Failing(state)),
        }
    }

    /// Why a value that only the kernel sensors give is missing, as they
    /// stand (`of`): sensors that read and still give none read nothing of
    /// it on this processor. None while they start.
    pub fn for_missing(
        supported: bool,
        enabled: bool,
        sensors: Option<&CpuSensors>,
    ) -> Option<Self> {
        match Self::of(supported, enabled, sensors) {
            // An ARM64 protection zone can fail for one round while the
            // fan-control zone still reports SoC temperature. The package
            // reading is then temporarily missing, not unsupported hardware.
            None if sensors.is_some_and(acpi_package_temporarily_missing) => {
                Some(Self::Failing(SensorState::NoData))
            }
            None if sensors.is_some_and(|s| s.state == SensorState::Ready) => {
                Some(Self::Unsupported)
            }
            gap => gap,
        }
    }

    /// The short word that stands in for the value: its text's key.
    pub fn word(self) -> &'static str {
        match self {
            Self::Off => "common.sensorGap.off",
            Self::Failing(_) => "common.sensorGap.failing",
            Self::Unsupported => "common.sensorGap.unsupported",
        }
    }

    /// What going to the kernel sensors' setting does about it, as its
    /// button says: turning them on, or mending what stands in the way.
    /// None where the setting cannot help: an unsupported processor, or
    /// sensors that are on and only read nothing valid yet.
    pub fn remedy(self) -> Option<&'static str> {
        match self {
            Self::Off => Some("common.sensorGap.enable"),
            Self::Failing(
                SensorState::ServiceUnavailable
                | SensorState::DriverUnavailable
                | SensorState::ModuleRejected,
            ) => Some("common.sensorGap.repair"),
            Self::Failing(_) | Self::Unsupported => None,
        }
    }

    /// Whether it says something is wrong (sensors on that cannot read),
    /// rather than only off or not there.
    pub fn failing(self) -> bool {
        matches!(self, Self::Failing(_))
    }

    /// Why, in a sentence: the sensors' state as the performance page says
    /// it, or where to turn them on.
    pub fn reason(self) -> String {
        let state = match self {
            Self::Off => return argus_core::i18n::text("common.sensorGap.offReason"),
            Self::Failing(state) => state,
            Self::Unsupported => SensorState::Unsupported,
        };
        argus_core::i18n::text(&format!("performance.cpu.sensorState.{}", state.as_str()))
    }

    /// What a bar or a card says of it in a few words: its title's key.
    pub fn title(self) -> &'static str {
        match self {
            Self::Off => "common.sensorGap.offTitle",
            Self::Failing(_) => "common.sensorGap.failingTitle",
            Self::Unsupported => "common.sensorGap.unsupportedTitle",
        }
    }
}

/// What the CPU page says of the probes the service leaves out. The board's
/// own chip can still give the chipset temperature.
pub fn skipped_probes(sensors: &CpuSensors) -> Vec<&'static str> {
    let skipped = |probe| sensors.skipped_probes.contains(&probe);
    let chipset = sensors
        .board_metrics
        .iter()
        .any(|m| m.kind == BoardMetricKind::ChipsetCelsius);
    let mut texts = Vec::new();
    if skipped(SkippedProbe::Board) {
        texts.push("performance.cpu.boardSkipped");
    }
    if skipped(SkippedProbe::Chipset) && !chipset {
        texts.push("performance.cpu.chipsetSkipped");
    }
    texts
}

#[cfg(test)]
mod tests {
    use super::*;
    use argus_core::hardware::BoardMetric;

    fn read(state: SensorState) -> CpuSensors {
        CpuSensors::unavailable(state)
    }

    #[test]
    fn a_skipped_chipset_probe_does_not_speak_for_the_whole_board() {
        use SkippedProbe::{Board, Chipset, Memory};
        let board = "performance.cpu.boardSkipped";
        let chipset = "performance.cpu.chipsetSkipped";
        let mut sensors = CpuSensors::default();
        for (skipped, texts) in [
            (vec![], vec![]),
            (vec![Memory], vec![]),
            (vec![Board, Memory], vec![board]),
            (vec![Chipset], vec![chipset]),
            (vec![Board, Chipset], vec![board, chipset]),
        ] {
            sensors.skipped_probes = skipped;
            assert_eq!(skipped_probes(&sensors), texts);
        }
        // The board's own chip still reads it.
        sensors.skipped_probes = vec![Chipset];
        sensors.board_metrics.push(BoardMetric {
            kind: BoardMetricKind::ChipsetCelsius,
            value: 48.,
        });
        assert!(skipped_probes(&sensors).is_empty());
    }

    #[test]
    fn sensors_turned_off_or_not_built_tell_why() {
        assert_eq!(SensorGap::of(true, false, None), Some(SensorGap::Off));
        // Turned off, whatever the last sample still held.
        assert_eq!(
            SensorGap::of(true, false, Some(&read(SensorState::Ready))),
            Some(SensorGap::Off)
        );
        assert_eq!(
            SensorGap::of(false, true, Some(&read(SensorState::Ready))),
            Some(SensorGap::Unsupported)
        );
    }

    #[test]
    fn starting_sensors_keep_the_dash() {
        assert_eq!(SensorGap::of(true, true, None), None);
        assert_eq!(
            SensorGap::of(true, true, Some(&read(SensorState::Pending))),
            None
        );
        assert_eq!(
            SensorGap::for_missing(true, true, Some(&read(SensorState::Pending))),
            None
        );
    }

    #[test]
    fn what_stands_in_the_way_is_failing() {
        for state in [
            SensorState::ServiceUnavailable,
            SensorState::DriverUnavailable,
            SensorState::ModuleRejected,
        ] {
            let gap = SensorGap::of(true, true, Some(&read(state)));
            assert_eq!(gap, Some(SensorGap::Failing(state)));
            assert!(gap.unwrap().failing());
            assert!(gap.unwrap().remedy().is_some());
        }
        // Nothing valid yet: the setting cannot help.
        let gap = SensorGap::of(true, true, Some(&read(SensorState::NoData))).unwrap();
        assert!(gap.failing());
        assert_eq!(gap.remedy(), None);
        assert_eq!(gap.word(), "common.sensorGap.failing");
        assert_eq!(
            SensorGap::for_missing(true, true, Some(&read(SensorState::NoData))),
            Some(SensorGap::Failing(SensorState::NoData))
        );
    }

    #[test]
    fn a_reading_sensors_do_not_give_is_unsupported() {
        assert_eq!(
            SensorGap::of(true, true, Some(&read(SensorState::Ready))),
            None
        );
        assert_eq!(
            SensorGap::for_missing(true, true, Some(&read(SensorState::Ready))),
            Some(SensorGap::Unsupported)
        );
        assert_eq!(
            SensorGap::of(true, true, Some(&read(SensorState::Unsupported))),
            Some(SensorGap::Unsupported)
        );
        assert_eq!(SensorGap::Unsupported.remedy(), None);
        assert!(!SensorGap::Unsupported.failing());
    }

    #[test]
    fn a_failed_acpi_package_zone_while_soc_reads_is_temporarily_missing() {
        use argus_core::hardware::CpuMetricKind;
        let mut sensors = CpuSensors {
            state: SensorState::Ready,
            package_source: Some(CpuSensorSource::Acpi),
            ..Default::default()
        };
        sensors.metric(CpuMetricKind::SocCelsius, Some(52.0), CpuSensorSource::Acpi);
        assert_eq!(SensorGap::of(true, true, Some(&sensors)), None);
        let gap = SensorGap::for_missing(true, true, Some(&sensors)).unwrap();
        assert_eq!(gap, SensorGap::Failing(SensorState::NoData));
        assert_eq!(gap.word(), "common.sensorGap.failing");
        assert_eq!(gap.remedy(), None);
        assert!(gap.failing());
        assert_eq!(sensors.value(CpuMetricKind::SocCelsius), Some(52.0));
        let package_only_missing = CpuSensors {
            state: SensorState::Ready,
            package_source: Some(CpuSensorSource::Acpi),
            ..Default::default()
        };
        assert_eq!(
            SensorGap::for_missing(true, true, Some(&package_only_missing)),
            Some(SensorGap::Failing(SensorState::NoData))
        );

        // A ready ACPI frame that still provides package temperature keeps
        // other missing readings classified as unsupported.
        let ready = CpuSensors {
            state: SensorState::Ready,
            package_celsius: Some(55.0),
            package_source: Some(CpuSensorSource::Acpi),
            ..Default::default()
        };
        assert_eq!(
            SensorGap::for_missing(true, true, Some(&ready)),
            Some(SensorGap::Unsupported)
        );

        // Intel/AMD and legacy frames without the ACPI backend keep their
        // existing unsupported classification.
        for source in [
            None,
            Some(CpuSensorSource::Msr),
            Some(CpuSensorSource::Smn),
            Some(CpuSensorSource::Smu),
        ] {
            let sensors = CpuSensors {
                state: SensorState::Ready,
                package_source: source,
                ..Default::default()
            };
            assert_eq!(
                SensorGap::for_missing(true, true, Some(&sensors)),
                Some(SensorGap::Unsupported),
                "{source:?}"
            );
        }

        // An entirely unavailable ACPI frame still reports temporary failure.
        let unavailable = CpuSensors {
            package_source: Some(CpuSensorSource::Acpi),
            ..read(SensorState::NoData)
        };
        assert_eq!(
            SensorGap::for_missing(true, true, Some(&unavailable)),
            Some(SensorGap::Failing(SensorState::NoData))
        );
    }

    #[test]
    fn turning_on_is_the_remedy_for_sensors_off() {
        assert!(SensorGap::Off.remedy().is_some());
        assert_ne!(
            SensorGap::Off.remedy(),
            SensorGap::Failing(SensorState::ServiceUnavailable).remedy()
        );
        assert!(!SensorGap::Off.failing());
    }
}
