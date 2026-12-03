//! What a fixture file and the `data` test control give in place of the
//! host's answers, and of some of the interface's own state.
//!
//! An answer is read as the type the host answers in and kept as the host
//! would have given it, so that a fixture shows nothing the application
//! could not show. A field left out is the type's default, as in a settings
//! file. A field the host does not tell and a value the type cannot hold are
//! refused: the interface would have read them as nothing at all, and the
//! test would have failed far from the cause or not at all.
//!
//! The last arm of `answer` lists the answers that are not read yet. Their
//! types have no way in from JSON (a process's details), or the page keeps
//! the answer itself and reads the request's arguments out of the same entry
//! (the history page).

use std::collections::HashMap;
use std::sync::Arc;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::Desktop;
use super::answers::Answer;
use argus_app::commands::{AppInfo, HistoryUsageView};
use argus_app::config::{BuildKind, build_kind};
use argus_core::connections::Connection;
use argus_core::services::ServiceInfo;
use argus_core::startup::StartupItem;

/// Why an entry was not taken.
#[derive(Debug, PartialEq)]
pub(in crate::frontend) enum Refused {
    /// The name is no answer's, and none of the interface's own state.
    Name,
    /// The value is not one the type holds: what reading it said.
    Value(String),
    /// The entry names a field the host does not tell, here by its path.
    Field(String),
}

impl Refused {
    /// The line a test's script reads (`ui-control-refused`), for an entry
    /// `control` gave by the name `key`.
    pub(in crate::frontend) fn event(&self, control: &str, key: &str) -> Value {
        let (reason, detail) = match self {
            Self::Name => ("name", None),
            Self::Value(said) => ("value", Some(said)),
            Self::Field(path) => ("field", Some(path)),
        };
        let mut event = json!({
            "event": "ui-control-refused",
            "control": control,
            "key": key,
            "reason": reason,
        });
        if let Some(detail) = detail {
            event["detail"] = json!(detail);
        }
        event
    }
}

/// An entry as the interface keeps it.
enum Entry {
    /// `diskReadsHeld`: whether reads that reach a disk are held back.
    DiskReadsHeld(bool),
    /// `skippedRequest`: the note of a command that was not carried out.
    SkippedRequest(Value),
    /// `historyMoveTo`: the folder a move of the history is asked to.
    HistoryMoveTo(Option<String>),
    /// `historyMoveRecords`: whether that move takes the records along.
    HistoryMoveRecords(bool),
    Services(Vec<ServiceInfo>),
    Startup(Vec<StartupItem>),
    Connections(Vec<Connection>),
    /// Kept among the host's answers, as the command would have answered.
    Answer(Answer, Value),
}

/// Whether a value says nothing: a type may leave such a field out when it
/// tells what it holds.
fn says_nothing(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::Array(items) => items.is_empty(),
        Value::Object(fields) => fields.is_empty(),
        _ => false,
    }
}

/// The path of a field `given` names that `told`, what its type tells of the
/// same value, does not have.
fn untold(path: &str, given: &Value, told: &Value) -> Option<String> {
    match (given, told) {
        (Value::Object(given), Value::Object(told)) => given.iter().find_map(|(name, value)| {
            let path = if path.is_empty() {
                name.clone()
            } else {
                format!("{path}.{name}")
            };
            match told.get(name) {
                Some(kept) => untold(&path, value, kept),
                None => (!says_nothing(value)).then_some(path),
            }
        }),
        (Value::Array(given), Value::Array(told)) => given
            .iter()
            .zip(told)
            .enumerate()
            .find_map(|(index, (given, told))| untold(&format!("{path}[{index}]"), given, told)),
        _ => None,
    }
}

/// `given` as a `T` and as `T` tells it.
fn read<T: DeserializeOwned + Serialize>(given: &Value) -> Result<(T, Value), Refused> {
    let read = T::deserialize(given).map_err(|error| Refused::Value(error.to_string()))?;
    let told = serde_json::to_value(&read).map_err(|error| Refused::Value(error.to_string()))?;
    match untold("", given, &told) {
        Some(path) => Err(Refused::Field(path)),
        None => Ok((read, told)),
    }
}

/// `given` as the host would have answered `answer` with a `T`.
fn answered<T: DeserializeOwned + Serialize>(
    answer: Answer,
    given: &Value,
) -> Result<Entry, Refused> {
    read::<T>(given).map(|(_, told)| Entry::Answer(answer, told))
}

/// What a fixture says of the application. It names what a test is about and
/// the rest follows: the version shown is the release's unless a build is
/// named, and the kind of build is told from that as the host tells it.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct GivenInfo {
    version: String,
    build: Option<String>,
    build_kind: Option<BuildKind>,
    windows: Option<String>,
    #[serde(default)]
    elevated: bool,
    #[serde(default)]
    updated: bool,
    #[serde(default)]
    task_manager: bool,
    #[serde(default)]
    portable: bool,
    kernel_sensors_supported: Option<bool>,
}

impl From<GivenInfo> for AppInfo {
    fn from(given: GivenInfo) -> Self {
        let build = given.build.unwrap_or_else(|| given.version.clone());
        Self {
            build_kind: given
                .build_kind
                .unwrap_or_else(|| build_kind(&build, cfg!(debug_assertions))),
            version: given.version,
            build,
            windows: given.windows,
            elevated: given.elevated,
            updated: given.updated,
            task_manager: given.task_manager,
            portable: given.portable,
            kernel_sensors_supported: given
                .kernel_sensors_supported
                .unwrap_or(crate::platform::KERNEL_SENSORS_SUPPORTED),
        }
    }
}

fn info(given: &Value) -> Result<Entry, Refused> {
    let read = GivenInfo::deserialize(given).map_err(|error| Refused::Value(error.to_string()))?;
    serde_json::to_value(AppInfo::from(read))
        .map(|told| Entry::Answer(Answer::Info, told))
        .map_err(|error| Refused::Value(error.to_string()))
}

/// What a fixture gives for `answer`, as the interface keeps it.
fn answer(answer: Answer, given: &Value) -> Result<Entry, Refused> {
    use argus_core::filelock::LockReport;
    use argus_core::hardware::disk_details::DiskDetails;
    use argus_core::rules::RuleStats;
    use argus_core::watch::WatchView;
    match answer {
        Answer::Services => read(given).map(|(list, _)| Entry::Services(list)),
        Answer::Startup => read(given).map(|(list, _)| Entry::Startup(list)),
        Answer::Connections => read(given).map(|(list, _)| Entry::Connections(list)),
        Answer::Settings => answered::<crate::settings::SettingsView>(answer, given),
        Answer::Info => info(given),
        Answer::Privilege => answered::<argus_service::ServiceStatus>(answer, given),
        Answer::Updates => answered::<crate::updater::UpdateStatus>(answer, given),
        Answer::Taskmgr => answered::<argus_service::taskmgr::Status>(answer, given),
        Answer::Administrator => answered::<argus_service::admin::Status>(answer, given),
        Answer::ProcessWatch => answered::<Option<WatchView>>(answer, given),
        Answer::Lockers => answered::<LockReport>(answer, given),
        Answer::DesktopShell => answered::<Option<crate::explorer::Identity>>(answer, given),
        Answer::Debugger => answered::<Option<String>>(answer, given),
        Answer::RuleStats => answered::<HashMap<String, RuleStats>>(answer, given),
        Answer::HistoryUsage => answered::<HistoryUsageView>(answer, given),
        Answer::DiskDetails(_) => answered::<DiskDetails>(answer, given),
        // Kept as given, unread (see the module's note).
        Answer::Details(_)
        | Answer::HistoryRange
        | Answer::HistoryDays
        | Answer::HistoryPoints
        | Answer::HistoryEvents
        | Answer::HistoryChannels
        | Answer::HistoryFrame
        | Answer::HistoryTable
        | Answer::HistoryTip
        | Answer::HistoryOverview
        | Answer::HistoryTrends
        | Answer::HistoryAhead(_)
        | Answer::HistoryCurve(_) => Ok(Entry::Answer(answer, given.clone())),
    }
}

/// A switch of the interface's own state.
fn switch(given: &Value) -> Result<bool, Refused> {
    given
        .as_bool()
        .ok_or_else(|| Refused::Value("neither true nor false".into()))
}

/// The entry a fixture file or the `data` test control gives by `name`: one
/// of the interface's own state, or an answer of the host's by its name
/// (`Answer::named`).
fn entry(name: &str, given: &Value) -> Result<Entry, Refused> {
    Ok(match name {
        "diskReadsHeld" => Entry::DiskReadsHeld(switch(given)?),
        "skippedRequest" => Entry::SkippedRequest(given.clone()),
        "historyMoveTo" => Entry::HistoryMoveTo(match given {
            Value::Null => None,
            Value::String(folder) => Some(folder.clone()),
            _ => return Err(Refused::Value("neither a folder nor null".into())),
        }),
        "historyMoveRecords" => Entry::HistoryMoveRecords(switch(given)?),
        _ => return answer(Answer::named(name).ok_or(Refused::Name)?, given),
    })
}

impl Desktop {
    /// Takes one entry of a fixture file or of the `data` test control.
    pub(in crate::frontend) fn inject(&mut self, name: &str, given: &Value) -> Result<(), Refused> {
        match entry(name, given)? {
            Entry::DiskReadsHeld(held) => self.trace.disk_reads_held = held,
            Entry::SkippedRequest(note) => self.trace.skipped_request = Some(note),
            Entry::HistoryMoveTo(folder) => self.perf.history_move_to = folder,
            Entry::HistoryMoveRecords(records) => self.perf.history_move_records = records,
            Entry::Services(list) => {
                self.set_services(list.into_iter().map(Arc::new).collect());
            }
            Entry::Startup(list) => {
                self.set_startup(list.into_iter().map(Arc::new).collect());
            }
            Entry::Connections(list) => {
                self.set_connections(list.into_iter().map(Arc::new).collect());
            }
            Entry::Answer(answer, told) => {
                self.data.insert(answer, told);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::{Entry, Refused, entry};
    use crate::frontend::answers::Answer;

    /// What the host would have answered for the entry `name`.
    fn told(name: &str, given: Value) -> Value {
        match entry(name, &given) {
            Ok(Entry::Answer(_, told)) => told,
            Ok(_) => panic!("`{name}` is no answer kept as told"),
            Err(refused) => panic!("`{name}`: {refused:?}"),
        }
    }

    fn refused(name: &str, given: Value) -> Refused {
        entry(name, &given).err().expect("a refusal")
    }

    #[test]
    fn what_is_left_out_is_the_default() {
        let status = told("privilege", json!({"state": "running"}));
        assert_eq!(status["state"], "running");
        assert_eq!(status["authorized"], false);
        assert!(status["error"].is_null());
        for field in ["version", "incompatible", "damage", "repair"] {
            assert!(status.get(field).is_some(), "{field}");
        }
        // The saved settings a fresh installation starts with.
        let settings = told("settings", json!({"closeToTray": false}));
        assert_eq!(settings["closeToTray"], false);
        let fresh = serde_json::to_value(crate::settings::SettingsView::default()).unwrap();
        assert_eq!(settings["trayCard"], fresh["trayCard"]);
        assert_eq!(settings["desktopMonitor"], fresh["desktopMonitor"]);
    }

    #[test]
    fn what_the_host_does_not_tell_is_refused() {
        assert_eq!(
            refused("privilege", json!({"state": "running", "authorised": true})),
            Refused::Field("authorised".into())
        );
        let offer = |release: Value| {
            let mut entry = json!({"version": "9.9.9", "date": "2026-01-01", "notes": ""});
            for (name, value) in release.as_object().unwrap() {
                entry[name] = value.clone();
            }
            json!({"state": "available", "version": "9.9.9", "releases": [entry]})
        };
        assert_eq!(
            refused("updates", offer(json!({"summary": "new"}))),
            Refused::Field("releases[0].summary".into())
        );
        // A field that says nothing may be left out by the type as well.
        told("updates", offer(json!({"translations": {}})));
        let mut status = offer(json!({}));
        status["notes"] = Value::Null;
        told("updates", status.clone());
        status["notes"] = json!("# Changes");
        assert_eq!(refused("updates", status), Refused::Field("notes".into()));
        // A value the type has no place for, and a name nothing goes by.
        assert!(matches!(
            refused("privilege", json!({"state": "flying"})),
            Refused::Value(_)
        ));
        assert_eq!(refused("privileges", json!({})), Refused::Name);
    }

    #[test]
    fn the_application_follows_from_what_a_fixture_names() {
        let info = told("info", json!({"version": "0.1.0", "elevated": true}));
        assert_eq!(info["build"], "0.1.0");
        assert_eq!(info["elevated"], true);
        assert_eq!(info["portable"], false);
        assert!(info["buildKind"].is_string());
        assert!(info["windows"].is_null());
        assert!(info["kernelSensorsSupported"].is_boolean());
        let named = json!({"version": "0.5.0", "build": "0.5.0+800.g123abcd", "buildKind": "test"});
        let info = told("info", named);
        assert_eq!(info["build"], "0.5.0+800.g123abcd");
        assert_eq!(info["buildKind"], "test");
        // Without a version, or with a field the application does not have.
        assert!(matches!(
            refused("info", json!({"elevated": true})),
            Refused::Value(_)
        ));
        assert!(matches!(
            refused("info", json!({"version": "0.1.0", "elevate": true})),
            Refused::Value(_)
        ));
    }

    #[test]
    fn the_state_of_the_interface_is_taken_as_what_it_is() {
        assert!(matches!(
            entry("diskReadsHeld", &json!(true)),
            Ok(Entry::DiskReadsHeld(true))
        ));
        assert!(matches!(
            refused("diskReadsHeld", json!("yes")),
            Refused::Value(_)
        ));
        assert!(matches!(
            entry("historyMoveTo", &Value::Null),
            Ok(Entry::HistoryMoveTo(None))
        ));
        assert!(matches!(
            refused("historyMoveTo", json!(1)),
            Refused::Value(_)
        ));
        assert!(matches!(
            entry("historyMoveRecords", &json!(false)),
            Ok(Entry::HistoryMoveRecords(false))
        ));
        assert!(matches!(
            entry("skippedRequest", &json!({"command": "disk_details"})),
            Ok(Entry::SkippedRequest(_))
        ));
    }

    /// What a fixture file holds for the scripts that read it too.
    const NOT_FOR_THE_INTERFACE: [&str; 4] = ["snapshot", "snapshots", "icons", "historySeries"];

    /// The entries a `data` control gives and the names a held or resolved
    /// command is cached by, anywhere inside a step file.
    fn given(value: &Value, entries: &mut Vec<(String, Value)>, cached: &mut Vec<String>) {
        match value {
            Value::Array(items) => items.iter().for_each(|item| given(item, entries, cached)),
            Value::Object(fields) => {
                if let Some(data) = value["control"]["data"].as_object() {
                    entries.extend(
                        data.iter()
                            .map(|(name, value)| (name.clone(), value.clone())),
                    );
                }
                for key in ["hold", "resolve"] {
                    if let Some(cache) = value[key]["cache"].as_str() {
                        cached.push(cache.to_owned());
                    }
                }
                fields
                    .values()
                    .for_each(|inner| given(inner, entries, cached));
            }
            _ => {}
        }
    }

    #[test]
    fn every_entry_a_step_file_or_a_fixture_gives_is_taken() {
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
                    let value: Value = serde_json::from_str(&text).expect("JSON");
                    (path, value)
                })
                .collect::<Vec<_>>()
        };
        let taken = |file: &std::path::Path, name: &str, value: &Value| {
            if let Err(refused) = entry(name, value) {
                panic!("{}: `{name}` is refused: {refused:?}", file.display());
            }
        };
        let fixtures = files("fixtures");
        let mut checked = 0;
        for (path, fixture) in &fixtures {
            for (name, value) in fixture.as_object().into_iter().flatten() {
                if !NOT_FOR_THE_INTERFACE.contains(&name.as_str()) {
                    taken(path, name, value);
                    checked += 1;
                }
            }
        }
        let desktop = fixtures
            .iter()
            .find(|(path, _)| path.ends_with("desktop.json"))
            .map(|(_, fixture)| fixture)
            .expect("the fixture the step files run with");
        for (path, steps) in files("steps") {
            let (mut entries, mut cached) = (Vec::new(), Vec::new());
            given(&steps, &mut entries, &mut cached);
            for (name, value) in &entries {
                taken(&path, name, value);
                checked += 1;
            }
            for name in cached {
                assert!(
                    Answer::named(&name).is_some(),
                    "{}: no answer is cached by `{name}`",
                    path.display()
                );
                checked += 1;
            }
            // The saved settings a run starts with, which `ui-shots` puts
            // over the fixture's.
            if let Some(saved) = steps["run"]["settings"].as_object() {
                let mut settings = desktop["settings"].clone();
                for (name, value) in saved {
                    settings[name] = value.clone();
                }
                taken(&path, "settings", &settings);
                checked += 1;
            }
        }
        assert!(checked > 0);
    }
}
