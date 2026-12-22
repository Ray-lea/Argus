//! Which answer of the host the interface holds: the key a command's reply
//! is kept under, and what a request for it is known by while in flight.
//!
//! A fixture and the `data` test control name an answer by `Answer::named`,
//! the same names the layout report prints; `fixture` reads what they give
//! for it.

/// An answer the interface holds.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(in crate::frontend) enum Answer {
    /// The settings and what goes with them (`get_settings` and every setter).
    Settings,
    /// What the application is: version, build, elevation. Given at start.
    Info,
    /// The privileged service's status.
    Privilege,
    /// The updater's status.
    Updates,
    /// The task manager replacement's status.
    Taskmgr,
    /// The administrator start's status.
    Administrator,
    /// AI access: whether the pipe is open, what clients start, the last
    /// question answered.
    AiAccess,
    /// The process watch: its state, runs and points.
    ProcessWatch,
    /// Task timelines and current power readings.
    TaskOverview,
    /// Resource samples for the visible task time window.
    TaskSeries,
    Services,
    Startup,
    /// The plug-and-play device tree.
    Devices,
    /// One device's details, by its instance id.
    DeviceDetails(String),
    /// The fixed local volumes and their space.
    Volumes,
    /// The cleanup scan of the whitelisted categories.
    CleanupScan,
    /// The result of the last cleanup.
    CleanupResult,
    /// The installed programs and their uninstallers.
    InstalledApps,
    /// The outcome of the last device write operation.
    DeviceOp,
    /// The third-party driver packages installed on the machine.
    DriverPackages,
    /// The result of the last online driver search.
    DriverUpdates,
    Connections,
    /// What holds the files a search for lockers named.
    Lockers,
    /// The desktop's shell process.
    DesktopShell,
    /// The registered just-in-time debugger, if any.
    Debugger,
    RuleStats,
    HistoryUsage,
    HistoryRange,
    HistoryDays,
    HistoryPoints,
    HistoryEvents,
    HistoryChannels,
    HistoryFrame,
    HistoryTable,
    /// The readings under the pointer on the history page.
    HistoryTip,
    /// The history page's overview strip.
    HistoryOverview,
    /// The trend column's points over the window shown.
    HistoryTrends,
    /// A range of the history read ahead for the navigator, by its id.
    HistoryAhead(String),
    /// A lane's curve over the window shown, by the lane's key.
    HistoryCurve(String),
    /// A process's details, by the key of its row.
    Details(String),
    /// The signature of a process's program file, by the key of its row:
    /// asked for when the samples have not told it.
    Signature(String),
    Inspector,
    /// A disk's details, by its index.
    DiskDetails(u64),
    /// One hardware test's result, by the item and test kind key.
    HardwareTest(String),
}

/// The answers without a parameter, each with its name.
const NAMED: [(Answer, &str); 37] = [
    (Answer::Inspector, "inspector"),
    (Answer::Settings, "settings"),
    (Answer::Info, "info"),
    (Answer::Privilege, "privilege"),
    (Answer::Updates, "updates"),
    (Answer::Taskmgr, "taskmgr"),
    (Answer::Administrator, "administrator"),
    (Answer::AiAccess, "aiAccess"),
    (Answer::ProcessWatch, "processWatch"),
    (Answer::TaskOverview, "taskOverview"),
    (Answer::TaskSeries, "taskSeries"),
    (Answer::Services, "services"),
    (Answer::Startup, "startup"),
    (Answer::Devices, "devices"),
    (Answer::Volumes, "volumes"),
    (Answer::CleanupScan, "cleanupScan"),
    (Answer::CleanupResult, "cleanupResult"),
    (Answer::InstalledApps, "installedApps"),
    (Answer::DeviceOp, "deviceOp"),
    (Answer::DriverPackages, "driverPackages"),
    (Answer::DriverUpdates, "driverUpdates"),
    (Answer::Connections, "connections"),
    (Answer::Lockers, "lockers"),
    (Answer::DesktopShell, "desktopShell"),
    (Answer::Debugger, "debugger"),
    (Answer::RuleStats, "ruleStats"),
    (Answer::HistoryUsage, "historyUsage"),
    (Answer::HistoryRange, "historyRange"),
    (Answer::HistoryDays, "historyDays"),
    (Answer::HistoryPoints, "historyPoints"),
    (Answer::HistoryEvents, "historyEvents"),
    (Answer::HistoryChannels, "historyChannels"),
    (Answer::HistoryFrame, "historyFrame"),
    (Answer::HistoryTable, "historyTable"),
    (Answer::HistoryTip, "historyTip"),
    (Answer::HistoryOverview, "historyOverview"),
    (Answer::HistoryTrends, "historyTrends"),
];

const DETAILS: &str = "details:";
const DEVICE_DETAILS: &str = "deviceDetails.";
const SIGNATURE: &str = "signature:";
const DISK_DETAILS: &str = "diskDetails.";
const HARDWARE_TEST: &str = "hardwareTest.";
const HISTORY_AHEAD: &str = "historyAhead.";
const HISTORY_CURVE: &str = "historyCurve.";

impl Answer {
    /// The answer a fixture or a test control names: one of `NAMED`, or a
    /// prefix followed by what the answer is about.
    pub(in crate::frontend) fn named(name: &str) -> Option<Answer> {
        if let Some(key) = name.strip_prefix(DETAILS) {
            return Some(Answer::Details(key.to_owned()));
        }
        if let Some(id) = name.strip_prefix(DEVICE_DETAILS) {
            return Some(Answer::DeviceDetails(id.to_owned()));
        }
        if let Some(key) = name.strip_prefix(SIGNATURE) {
            return Some(Answer::Signature(key.to_owned()));
        }
        if let Some(index) = name.strip_prefix(DISK_DETAILS) {
            return index.parse().ok().map(Answer::DiskDetails);
        }
        if let Some(key) = name.strip_prefix(HARDWARE_TEST) {
            return (!key.is_empty()).then(|| Answer::HardwareTest(key.to_owned()));
        }
        if let Some(id) = name.strip_prefix(HISTORY_AHEAD) {
            return Some(Answer::HistoryAhead(id.to_owned()));
        }
        if let Some(key) = name.strip_prefix(HISTORY_CURVE) {
            return Some(Answer::HistoryCurve(key.to_owned()));
        }
        NAMED
            .iter()
            .find(|(_, known)| *known == name)
            .map(|(answer, _)| answer.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::{Answer, NAMED};

    #[test]
    fn every_answer_is_found_by_its_name() {
        for (answer, name) in NAMED {
            assert_eq!(Answer::named(name), Some(answer));
        }
        // As the step files and the fixtures name them.
        for (name, answer) in [
            (
                "details:9220:1792249516547",
                Answer::Details("9220:1792249516547".into()),
            ),
            (
                "signature:9220:1792249516547",
                Answer::Signature("9220:1792249516547".into()),
            ),
            ("diskDetails.1", Answer::DiskDetails(1)),
            (
                "hardwareTest.cpu:cpuBenchmark",
                Answer::HardwareTest("cpu:cpuBenchmark".into()),
            ),
            ("historyAhead.week", Answer::HistoryAhead("week".into())),
            ("historyCurve.cpu", Answer::HistoryCurve("cpu".into())),
        ] {
            assert_eq!(Answer::named(name), Some(answer));
        }
        for unknown in ["", "setting", "diskDetails.x", "diskReadsHeld"] {
            assert_eq!(Answer::named(unknown), None, "{unknown}");
        }
    }
}
