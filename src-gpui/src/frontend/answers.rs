//! Which answer of the host the interface holds: the key a command's reply
//! is kept under, and what a request for it is known by while in flight.
//!
//! A fixture and the `data` test control name an answer by `Answer::named`,
//! the same names the layout report prints.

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
    /// The process watch: its state, runs and points.
    ProcessWatch,
    Services,
    Startup,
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
    /// A disk's details, by its index.
    DiskDetails(u64),
}

/// The answers without a parameter, each with its name.
const NAMED: [(Answer, &str); 25] = [
    (Answer::Settings, "settings"),
    (Answer::Info, "info"),
    (Answer::Privilege, "privilege"),
    (Answer::Updates, "updates"),
    (Answer::Taskmgr, "taskmgr"),
    (Answer::Administrator, "administrator"),
    (Answer::ProcessWatch, "processWatch"),
    (Answer::Services, "services"),
    (Answer::Startup, "startup"),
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
const DISK_DETAILS: &str = "diskDetails.";
const HISTORY_AHEAD: &str = "historyAhead.";
const HISTORY_CURVE: &str = "historyCurve.";

impl Answer {
    /// The answer a fixture or a test control names: one of `NAMED`, or a
    /// prefix followed by what the answer is about.
    pub(in crate::frontend) fn named(name: &str) -> Option<Answer> {
        if let Some(key) = name.strip_prefix(DETAILS) {
            return Some(Answer::Details(key.to_owned()));
        }
        if let Some(index) = name.strip_prefix(DISK_DETAILS) {
            return index.parse().ok().map(Answer::DiskDetails);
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
            ("diskDetails.1", Answer::DiskDetails(1)),
            ("historyAhead.week", Answer::HistoryAhead("week".into())),
            ("historyCurve.cpu", Answer::HistoryCurve("cpu".into())),
        ] {
            assert_eq!(Answer::named(name), Some(answer));
        }
        for unknown in ["", "setting", "diskDetails.x", "diskReadsHeld"] {
            assert_eq!(Answer::named(unknown), None, "{unknown}");
        }
    }

    /// The entries `Desktop::inject` takes as the interface's own state.
    const STATE: [&str; 4] = [
        "diskReadsHeld",
        "skippedRequest",
        "historyMoveTo",
        "historyMoveRecords",
    ];
    /// What a fixture file holds for the scripts that read it too.
    const NOT_FOR_THE_INTERFACE: [&str; 4] = ["snapshot", "snapshots", "icons", "historySeries"];

    /// The entries a `data` control gives and the names a held or resolved
    /// command is cached by, anywhere inside a step file.
    fn given(value: &serde_json::Value, names: &mut Vec<String>) {
        match value {
            serde_json::Value::Array(items) => items.iter().for_each(|item| given(item, names)),
            serde_json::Value::Object(fields) => {
                if let Some(data) = value["control"]["data"].as_object() {
                    names.extend(data.keys().cloned());
                }
                for key in ["hold", "resolve"] {
                    if let Some(cache) = value[key]["cache"].as_str() {
                        names.push(cache.to_owned());
                    }
                }
                fields.values().for_each(|inner| given(inner, names));
            }
            _ => {}
        }
    }

    #[test]
    fn every_name_a_step_file_or_a_fixture_gives_is_known() {
        let probe = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../tools/window-probe");
        let files = |folder: &str| {
            std::fs::read_dir(probe.join(folder))
                .expect("the probe's folder")
                .map(|entry| entry.unwrap().path())
                .filter(|path| {
                    path.extension()
                        .is_some_and(|extension| extension == "json")
                })
                .map(|path| {
                    let text = std::fs::read_to_string(&path).unwrap();
                    let value: serde_json::Value = serde_json::from_str(&text).expect("JSON");
                    (path, value)
                })
                .collect::<Vec<_>>()
        };
        let known = |name: &str| STATE.contains(&name) || Answer::named(name).is_some();
        let mut checked = 0;
        for (path, steps) in files("steps") {
            let mut names = Vec::new();
            given(&steps, &mut names);
            for name in names {
                assert!(known(&name), "{}: nothing reads `{name}`", path.display());
                checked += 1;
            }
        }
        for (path, fixture) in files("fixtures") {
            for name in fixture
                .as_object()
                .into_iter()
                .flat_map(|fields| fields.keys())
            {
                if !NOT_FOR_THE_INTERFACE.contains(&name.as_str()) {
                    assert!(known(name), "{}: nothing reads `{name}`", path.display());
                    checked += 1;
                }
            }
        }
        assert!(checked > 0);
    }
}
