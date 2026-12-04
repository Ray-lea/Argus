use std::path::{Path, PathBuf};
use std::sync::Arc;

use argus_core::hardware::{NicInfo, NicStats};
use argus_core::process::ProcessRow;
use argus_core::services::ServiceInfo;
use argus_core::sessions::LogonSession;
use argus_core::startup::StartupItem;
use argus_core::{ProcessBirthMs, Snapshot};
use serde_json::Value;

use super::*;

const NOW: i64 = 1_796_365_925_000;
const HOME: &str = r"C:\Users\Contoso";

struct Fake {
    snapshot: Option<Arc<Snapshot>>,
    history: Option<PathBuf>,
    services: Result<Vec<ServiceInfo>, String>,
    startup: Vec<StartupItem>,
    folders: Vec<(String, &'static str)>,
}

impl Sources for Fake {
    fn snapshot(&self) -> Option<Arc<Snapshot>> {
        self.snapshot.clone()
    }

    fn history(&self, read: &mut dyn FnMut(&Path)) {
        if let Some(dir) = &self.history {
            read(dir);
        }
    }

    fn recording(&self) -> bool {
        self.history.is_some()
    }

    fn services(&self) -> Result<Vec<ServiceInfo>, String> {
        self.services.clone()
    }

    fn startup(&self) -> Vec<StartupItem> {
        self.startup.clone()
    }

    fn now(&self) -> i64 {
        NOW
    }

    fn offset_at(&self, _: i64) -> i32 {
        8 * 3600
    }

    fn folders(&self) -> &[(String, &'static str)] {
        &self.folders
    }
}

fn row(pid: u32, ppid: u32, name: &str, cpu: f32, memory_mib: u64) -> ProcessRow {
    ProcessRow {
        pid,
        ppid,
        name: name.into(),
        // A child starts after its parent.
        create_time: ProcessBirthMs(NOW - 60_000 + i64::from(pid)),
        cpu,
        private_ws: memory_mib << 20,
        ..Default::default()
    }
}

/// A machine whose every private detail is filled in, to show that none of
/// it is answered.
fn machine() -> Fake {
    let mut snapshot = Snapshot {
        timestamp: NOW - 500,
        ..Default::default()
    };
    let mut browser = row(100, 4, "browser.exe", 30., 900);
    browser.path = Some(format!(r"{HOME}\AppData\Local\Browser\browser.exe").into());
    browser.description = Some("Contoso Browser".into());
    snapshot.processes = vec![
        row(4, 0, "System", 1., 1),
        browser,
        row(101, 100, "browser.exe", 10., 300),
        row(102, 100, "browser.exe", 5., 200),
        row(200, 4, "editor.exe", 20., 2000),
    ];
    let mut nic = NicInfo::default();
    nic.name = "Ethernet".into();
    nic.mac = Some("02-00-5E-10-00-01".into());
    nic.ipv4 = vec!["192.0.2.10".into()];
    nic.ipv6 = vec!["2001:db8::10".into()];
    snapshot.hardware.nics = vec![NicStats {
        info: Arc::new(nic),
        rx: 2048,
        tx: 1024,
    }];
    snapshot.sessions = vec![LogonSession {
        id: 1,
        user: "alice".into(),
        domain: "CONTOSO-PC".into(),
        ..Default::default()
    }];
    let services = vec![
        ServiceInfo {
            name: "Dnscache".into(),
            display_name: "DNS Client".into(),
            state: "running",
            start_type: Some("auto"),
            pid: 1200,
            path: Some(r"C:\Windows\system32\svchost.exe -k NetworkService -p".into()),
            account: Some(r"NT AUTHORITY\NetworkService".into()),
            shared: true,
            ..Default::default()
        },
        ServiceInfo {
            name: "ContosoUpdate".into(),
            display_name: "Contoso Updater".into(),
            state: "stopped",
            start_type: Some("manual"),
            path: Some(format!(r"{HOME}\updater.exe --token secret").into()),
            account: Some(r"CONTOSO-PC\alice".into()),
            ..Default::default()
        },
    ];
    let startup = vec![StartupItem {
        id: "run|Tool".into(),
        name: "Tool".into(),
        entry: "Tool".into(),
        command: format!(r#""{HOME}\Tool\tool.exe" --token secret"#),
        path: Some(format!(r"{HOME}\Tool\tool.exe")),
        location: "run",
        enabled: true,
        exists: true,
        ..Default::default()
    }];
    Fake {
        snapshot: Some(Arc::new(snapshot)),
        history: None,
        services: Ok(services),
        startup,
        folders: vec![
            (format!(r"{HOME}\AppData\Local"), "LOCALAPPDATA"),
            (HOME.to_owned(), "USERPROFILE"),
        ],
    }
}

fn ask(fake: &Fake, query: Query) -> Result<Value, Refused> {
    answer(&query, fake)
}

fn keys(value: &Value, out: &mut Vec<String>) {
    match value {
        Value::Object(map) => {
            for (key, value) in map {
                out.push(key.clone());
                keys(value, out);
            }
        }
        Value::Array(items) => items.iter().for_each(|v| keys(v, out)),
        _ => {}
    }
}

#[test]
fn no_answer_names_the_account_its_folders_addresses_or_command_lines() {
    let fake = machine();
    let queries = [
        Query::Overview,
        Query::Processes {
            sort: ProcessSort::Cpu,
            limit: 100,
            name: None,
            by_name: false,
        },
        Query::Processes {
            sort: ProcessSort::Memory,
            limit: 100,
            name: None,
            by_name: true,
        },
        Query::Process { pid: 100 },
        Query::Services {
            state: None,
            name: None,
            limit: 300,
        },
        Query::Startup,
    ];
    for query in queries {
        let answer = ask(&fake, query.clone()).unwrap();
        let text = answer.to_string();
        for secret in [
            "Contoso\\\\",
            "alice",
            "CONTOSO-PC",
            "secret",
            "02-00-5E",
            "192.0.2.",
            "2001:db8",
            "svchost.exe -k",
            "AUTHORITY",
        ] {
            assert!(!text.contains(secret), "{query:?} answers {secret}: {text}");
        }
        let mut names = Vec::new();
        keys(&answer, &mut names);
        for name in names {
            assert!(
                ![
                    "command",
                    "commandline",
                    "arguments",
                    "account",
                    "user",
                    "username",
                    "domain",
                    "title",
                    "windowtitle",
                    "mac",
                    "ipv4",
                    "ipv6",
                    "addresses",
                    "connections",
                    "serial",
                    "environment",
                    "sessions",
                ]
                .contains(&name.to_lowercase().as_str()),
                "{query:?} answers `{name}`"
            );
        }
    }
}

#[test]
fn paths_write_the_users_folders_as_variables() {
    let fake = machine();
    let process = ask(&fake, Query::Process { pid: 100 }).unwrap();
    assert_eq!(process["path"], r"%LOCALAPPDATA%\Browser\browser.exe");
    let startup = ask(&fake, Query::Startup).unwrap();
    assert_eq!(
        startup["items"][0]["program"],
        r"%USERPROFILE%\Tool\tool.exe"
    );
}

#[test]
fn processes_are_sorted_limited_and_grouped_by_name() {
    let fake = machine();
    let top = ask(
        &fake,
        Query::Processes {
            sort: ProcessSort::Cpu,
            limit: 2,
            name: None,
            by_name: false,
        },
    )
    .unwrap();
    assert_eq!(top["matched"], 5);
    assert_eq!(top["shown"], 2);
    assert_eq!(top["processes"][0]["pid"], 100);
    assert_eq!(top["processes"][1]["pid"], 200);
    // Not measured: null, and said why.
    assert!(top["processes"][0]["networkKiBps"].is_null());
    assert!(top["note"].is_string());

    let programs = ask(
        &fake,
        Query::Processes {
            sort: ProcessSort::Cpu,
            limit: 10,
            name: Some("BROWSER".into()),
            by_name: true,
        },
    )
    .unwrap();
    assert_eq!(programs["groups"], 1);
    assert_eq!(programs["programs"][0]["processes"], 3);
    assert_eq!(programs["programs"][0]["cpuPercent"], 45.);
    assert_eq!(programs["programs"][0]["memoryMiB"], 1400.);

    let memory = ask(
        &fake,
        Query::Processes {
            sort: ProcessSort::Memory,
            limit: 10,
            name: None,
            by_name: true,
        },
    )
    .unwrap();
    assert_eq!(memory["programs"][0]["name"], "editor.exe");
}

#[test]
fn a_process_names_its_parent_and_children() {
    let fake = machine();
    let browser = ask(&fake, Query::Process { pid: 100 }).unwrap();
    assert_eq!(browser["parent"]["name"], "System");
    assert_eq!(browser["children"]["count"], 2);
    assert_eq!(
        browser["children"]["names"],
        serde_json::json!(["browser.exe"])
    );
    assert_eq!(browser["startedAt"], "2026-12-04T14:31:05+08:00");
    let gone = ask(&fake, Query::Process { pid: 999 }).unwrap_err();
    assert_eq!(gone.0, Refusal::Unavailable);
}

#[test]
fn the_client_is_the_bridges_parent_past_shells() {
    let mut snapshot = Snapshot::default();
    let mut client = row(300, 4, "Claude.exe", 0., 0);
    client.description = Some("Claude".into());
    snapshot.processes = vec![
        row(4, 0, "System", 0., 0),
        client,
        row(310, 300, "cmd.exe", 0., 0),
        row(320, 310, "argus.exe", 0., 0),
        row(330, 300, "argus.exe", 0., 0),
        row(340, 4, "editor.exe", 0., 0),
        row(350, 340, "argus.exe", 0., 0),
    ];
    assert_eq!(client_of(&snapshot, 320).as_deref(), Some("Claude"));
    assert_eq!(client_of(&snapshot, 330).as_deref(), Some("Claude"));
    // No description: the name.
    assert_eq!(client_of(&snapshot, 350).as_deref(), Some("editor.exe"));
    // Not sampled yet.
    assert_eq!(client_of(&snapshot, 999), None);
    // A parent ID reused by a later process is not the parent.
    snapshot.processes.push(row(361, 370, "argus.exe", 0., 0));
    snapshot.processes.push(row(370, 4, "late.exe", 0., 0));
    assert_eq!(client_of(&snapshot, 361), None);
}

#[test]
fn services_are_filtered_by_state_and_name() {
    let fake = machine();
    let running = ask(
        &fake,
        Query::Services {
            state: Some("running".into()),
            name: None,
            limit: 10,
        },
    )
    .unwrap();
    assert_eq!(running["total"], 2);
    assert_eq!(running["matched"], 1);
    assert_eq!(running["services"][0]["name"], "Dnscache");
    assert_eq!(running["services"][0]["pid"], 1200);
    let named = ask(
        &fake,
        Query::Services {
            state: None,
            name: Some("updater".into()),
            limit: 10,
        },
    )
    .unwrap();
    assert_eq!(named["services"][0]["name"], "ContosoUpdate");
    assert!(named["services"][0]["pid"].is_null());
}

#[test]
fn what_is_not_there_yet_is_refused_as_unavailable() {
    let mut fake = machine();
    fake.services = Err("The service manager could not be opened.".into());
    assert_eq!(
        ask(
            &fake,
            Query::Services {
                state: None,
                name: None,
                limit: 10
            }
        )
        .unwrap_err()
        .0,
        Refusal::Unavailable
    );
    // No history folder.
    for query in [
        Query::HistoryMetrics {
            from: NOW - 1000,
            to: NOW,
        },
        Query::HistoryEvents {
            from: NOW - 1000,
            to: NOW,
            limit: 5,
        },
        Query::HistoryMoment { at: NOW, limit: 5 },
    ] {
        assert_eq!(ask(&fake, query).unwrap_err().0, Refusal::Unavailable);
    }
    // The overview still answers, without a recorded range.
    let overview = ask(&fake, Query::Overview).unwrap();
    assert_eq!(overview["history"]["recording"], false);
    assert!(overview["history"]["from"].is_null());
    fake.snapshot = None;
    assert_eq!(
        ask(&fake, Query::Overview).unwrap_err().0,
        Refusal::Unavailable
    );
}

#[test]
fn ranges_must_run_forward_and_stay_within_400_days() {
    let fake = machine();
    for (from, to) in [(NOW, NOW), (NOW, NOW - 1), (NOW - MAX_RANGE_MS - 1, NOW)] {
        assert_eq!(
            ask(&fake, Query::HistoryEvents { from, to, limit: 5 })
                .unwrap_err()
                .0,
            Refusal::Invalid
        );
    }
}

#[test]
fn an_empty_history_folder_answers_with_nothing_recorded() {
    let dir = std::env::temp_dir().join(format!("argus-automation-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut fake = machine();
    fake.history = Some(dir.clone());
    let metrics = ask(
        &fake,
        Query::HistoryMetrics {
            from: NOW - 3_600_000,
            to: NOW,
        },
    )
    .unwrap();
    assert_eq!(metrics["metrics"], serde_json::json!([]));
    let series = ask(
        &fake,
        Query::HistorySeries {
            keys: vec!["cpu".into()],
            from: NOW - 3_600_000,
            to: NOW,
            points: 10,
        },
    );
    assert_eq!(series.unwrap_err().0, Refusal::Unavailable);
    let processes = ask(
        &fake,
        Query::HistoryProcesses {
            from: NOW - 3_600_000,
            to: NOW,
            sort: HistorySort::Cpu,
            limit: 5,
        },
    )
    .unwrap();
    assert_eq!(processes["processes"], serde_json::json!([]));
    assert_eq!(
        ask(&fake, Query::HistoryMoment { at: NOW, limit: 5 })
            .unwrap_err()
            .0,
        Refusal::Unavailable
    );
    let _ = std::fs::remove_dir_all(dir);
}
