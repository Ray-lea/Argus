//! The sets of readings a monitor's editor puts on it at one click, in place
//! of those it shows: a start for someone who has not chosen any.
use argus_core::monitors::{Metric, Reading};

/// A set of readings for one use of a monitor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReadingSet {
    /// What is worth a glance all day.
    Daily,
    /// How hard and how hot a game drives the computer.
    Gaming,
    Temperatures,
    /// What the network carries.
    Network,
    /// All the computer reports, one device of each kind.
    Everything,
}

impl ReadingSet {
    /// The sets offered for the desktop's monitor, and for the taskbar's,
    /// which has no room for everything.
    pub const DESKTOP: [Self; 4] = [
        Self::Daily,
        Self::Gaming,
        Self::Temperatures,
        Self::Everything,
    ];
    pub const TASKBAR: [Self; 4] = [Self::Daily, Self::Gaming, Self::Temperatures, Self::Network];

    /// What its text is kept under (`components.editor.set.*`) and tests
    /// know it by.
    pub fn key(self) -> &'static str {
        match self {
            Self::Daily => "daily",
            Self::Gaming => "gaming",
            Self::Temperatures => "temperatures",
            Self::Network => "network",
            Self::Everything => "everything",
        }
    }

    fn metrics(self) -> &'static [Metric] {
        match self {
            Self::Daily => &[Metric::Cpu, Metric::Memory, Metric::Gpu, Metric::Network],
            Self::Gaming => &[
                Metric::Cpu,
                Metric::CpuTemperature,
                Metric::Memory,
                Metric::Gpu,
                Metric::GpuTemperature,
                Metric::GpuMemory,
            ],
            Self::Temperatures => &[
                Metric::CpuTemperature,
                Metric::MemoryTemperature,
                Metric::GpuTemperature,
                Metric::DiskTemperature,
            ],
            Self::Network => &[Metric::Network],
            Self::Everything => &Metric::ALL,
        }
    }

    /// Its readings among those `offered`: of a metric several devices
    /// report, the first offered, which stands for all of them or for the
    /// main one. Empty where the computer reports none of them.
    pub fn readings(self, offered: &[Reading]) -> Vec<Reading> {
        self.metrics()
            .iter()
            .filter_map(|metric| offered.iter().find(|reading| reading.metric == *metric))
            .cloned()
            .collect()
    }
}

/// Whether `a` and `b` are the same readings, in any order.
pub fn same_readings(a: &[Reading], b: &[Reading]) -> bool {
    a.len() == b.len() && a.iter().all(|reading| b.contains(reading))
}

#[cfg(test)]
mod tests {
    use super::{ReadingSet, same_readings};
    use argus_core::monitors::Reading;

    fn readings(keys: &[&str]) -> Vec<Reading> {
        keys.iter()
            .map(|key| Reading::parse(key).unwrap())
            .collect()
    }

    #[test]
    fn a_set_takes_what_the_computer_reports_from_the_first_of_each_kind() {
        let offered = readings(&[
            "cpu",
            "memory",
            "gpu",
            "gpuTemperature",
            "gpu@b",
            "gpuTemperature@b",
            "disk",
            "diskTemperature",
            "diskTemperature@a",
            "network",
        ]);
        let of = |set: ReadingSet| set.readings(&offered);
        assert_eq!(
            of(ReadingSet::Daily),
            readings(&["cpu", "memory", "gpu", "network"])
        );
        assert_eq!(
            of(ReadingSet::Gaming),
            readings(&["cpu", "memory", "gpu", "gpuTemperature"])
        );
        assert_eq!(
            of(ReadingSet::Temperatures),
            readings(&["gpuTemperature", "diskTemperature"])
        );
        assert_eq!(of(ReadingSet::Everything).len(), 7);
        assert!(ReadingSet::Network.readings(&[]).is_empty());
    }

    #[test]
    fn a_set_is_the_one_shown_in_any_order() {
        let shown = readings(&["network", "cpu"]);
        assert!(same_readings(&shown, &readings(&["cpu", "network"])));
        assert!(!same_readings(&shown, &readings(&["cpu"])));
        assert!(!same_readings(&shown, &readings(&["cpu", "network@a"])));
    }
}
