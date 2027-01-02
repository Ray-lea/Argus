//! Which CPU power curves the current reading can draw.

use argus_core::hardware::CpuPower;

use super::SeriesKey;

/// Which CPU power curves the current reading can draw.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PowerChart {
    package: bool,
    cores: bool,
}

/// One power curve: its timeline key, legend label and whether it is secondary.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PowerLine {
    pub key: &'static str,
    pub label: &'static str,
    pub dashed: bool,
}

impl PowerChart {
    pub fn of(power: &CpuPower) -> Self {
        Self {
            package: power.package.is_some(),
            cores: power.cores.is_some(),
        }
    }

    pub fn any(self) -> bool {
        self.package || self.cores
    }

    /// The series summarized in the card header: package when present, else cores.
    pub fn summary_series(self) -> Option<SeriesKey> {
        if self.package {
            Some(SeriesKey::PowerPackage)
        } else if self.cores {
            Some(SeriesKey::PowerCores)
        } else {
            None
        }
    }

    /// Only the curves with a current reading. Cores become secondary only beside a package.
    pub fn lines(self) -> Vec<PowerLine> {
        let mut lines = Vec::new();
        if self.package {
            lines.push(PowerLine {
                key: "hardware.power.package",
                label: "performance.cpu.powerSeries.package",
                dashed: false,
            });
        }
        if self.cores {
            lines.push(PowerLine {
                key: "hardware.power.cores",
                label: "performance.cpu.powerSeries.cores",
                dashed: self.package,
            });
        }
        lines
    }
}

#[cfg(test)]
mod tests {
    use super::{PowerChart, PowerLine};
    use crate::model::SeriesKey;
    use argus_core::hardware::CpuPower;

    fn package_line() -> PowerLine {
        PowerLine {
            key: "hardware.power.package",
            label: "performance.cpu.powerSeries.package",
            dashed: false,
        }
    }
    fn cores_line(dashed: bool) -> PowerLine {
        PowerLine {
            key: "hardware.power.cores",
            label: "performance.cpu.powerSeries.cores",
            dashed,
        }
    }

    #[test]
    fn arm64_core_only_power_keeps_the_power_chart_and_summarizes_cores() {
        let core_only = PowerChart::of(&CpuPower {
            package: None,
            cores: Some(13.93),
            ..Default::default()
        });
        assert!(core_only.any());
        assert_eq!(core_only.summary_series(), Some(SeriesKey::PowerCores));
        assert_eq!(core_only.lines(), vec![cores_line(false)]);

        // A valid zero is still a core power curve; it must not hide the chart.
        let zero = PowerChart::of(&CpuPower {
            package: None,
            cores: Some(0.0),
            ..Default::default()
        });
        assert!(zero.any());
        assert_eq!(zero.summary_series(), Some(SeriesKey::PowerCores));
        assert_eq!(zero.lines(), vec![cores_line(false)]);
    }

    #[test]
    fn package_and_cores_keep_the_package_summary_and_dashed_cores() {
        let both = PowerChart::of(&CpuPower {
            package: Some(88.4),
            cores: Some(73.1),
            ..Default::default()
        });
        assert!(both.any());
        assert_eq!(both.summary_series(), Some(SeriesKey::PowerPackage));
        assert_eq!(both.lines(), vec![package_line(), cores_line(true)]);
    }

    #[test]
    fn package_only_shows_no_cores_curve_and_other_power_is_not_cpu_power() {
        let package_only = PowerChart::of(&CpuPower {
            package: Some(42.0),
            ..Default::default()
        });
        assert!(package_only.any());
        assert_eq!(package_only.summary_series(), Some(SeriesKey::PowerPackage));
        assert_eq!(package_only.lines(), vec![package_line()]);

        let none = PowerChart::of(&CpuPower {
            graphics: Some(3.0),
            ..Default::default()
        });
        assert!(!none.any());
        assert_eq!(none.summary_series(), None);
        assert!(none.lines().is_empty());
    }
}
