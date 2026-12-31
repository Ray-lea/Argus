use std::path::{Path, PathBuf};
use std::sync::Arc;

use argus_core::app_windows::TaskbarWindow;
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
    browser.user_name = Some("process-account".into());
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

fn recorded_answer(
    tag: &str,
    query: Query,
    record: impl FnOnce(&mut history::HistoryRecorder),
) -> Value {
    recorded_result(tag, query, record).unwrap()
}

fn recorded_result(
    tag: &str,
    query: Query,
    record: impl FnOnce(&mut history::HistoryRecorder),
) -> Result<Value, Refused> {
    let dir = std::env::temp_dir().join(format!("argus-mcp-{tag}-{}", std::process::id()));
    history::prepare_directory(&dir, None).unwrap();
    let mut fake = machine();
    fake.history = Some(dir.clone());
    let mut recorder = history::HistoryRecorder::new(dir.clone());
    record(&mut recorder);
    let result = ask(&fake, query);
    drop(recorder);
    // The recorder leaves its worker behind after a second, as on a machine
    // too busy to write the last frames by then: the worker still adds them.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while let Err(error) = std::fs::remove_dir_all(&dir) {
        assert!(std::time::Instant::now() < deadline, "{error}");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    result
}

fn record_cpu(recorder: &mut history::HistoryRecorder, timestamp: i64, cpu: f32) {
    let mut sample = Snapshot {
        timestamp,
        ..Default::default()
    };
    sample.system.cpu = cpu;
    recorder.record(&sample);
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
            "process-account",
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
fn shared_program_paths_omit_the_file_servers_address() {
    for (program, private) in [
        (r"\\192.0.2.44\software\viewer.exe", "192.0.2.44"),
        (
            r"\\?\UNC\ContosoServer\software\viewer.exe",
            "ContosoServer",
        ),
        (r"D:\Users\ContosoOther\viewer.exe", "ContosoOther"),
    ] {
        let mut fake = machine();
        fake.startup[0].path = Some(program.into());
        let snapshot = Arc::get_mut(fake.snapshot.as_mut().unwrap()).unwrap();
        let process = snapshot
            .processes
            .iter_mut()
            .find(|p| p.pid == 100)
            .unwrap();
        process.path = Some(program.into());
        for query in [Query::Startup, Query::Process { pid: 100 }] {
            let reply = ask(&fake, query).unwrap().to_string();
            assert!(reply.contains("viewer.exe"));
            assert!(!reply.contains(private));
        }
    }
}

#[test]
fn startup_exposes_only_the_task_leaf_for_schedules() {
    let mut fake = machine();
    let mut task = fake.startup[0].clone();
    task.location = "userTask";
    task.entry = r"\PrivateFolder\Daily".into();
    task.id = format!("userTask|{}", task.entry);
    fake.startup.push(task);
    let reply = ask(&fake, Query::Startup).unwrap();
    assert!(reply["items"][0].get("taskName").is_none());
    assert_eq!(reply["items"][1]["taskName"], "Daily");
    assert!(!reply.to_string().contains("PrivateFolder"));
    assert!(!reply.to_string().contains("secret"));
}

#[test]
fn startup_reports_administrative_access_for_a_current_user_task() {
    let mut fake = machine();
    fake.startup[0].location = "userTask";
    for needs_admin in [false, true] {
        fake.startup[0].machine = needs_admin;
        let reply = ask(&fake, Query::Startup).unwrap();
        let item = &reply["items"][0];
        assert_eq!(item["needsAdmin"], needs_admin);
        assert!(item.get("allUsers").is_none());
    }
}

#[test]
fn process_groups_and_child_names_use_the_same_case_mapping_as_search() {
    let mut fake = machine();
    let snapshot = Arc::get_mut(fake.snapshot.as_mut().unwrap()).unwrap();
    snapshot.processes = vec![
        row(4, 0, "System", 1., 1),
        row(10, 4, "Éditeur.exe", 7., 20),
        row(11, 4, "éditeur.EXE", 3., 30),
        row(12, 4, "Editeur.exe", 5., 10),
    ];
    let result = processes(&fake, ProcessSort::Cpu, 1, Some("ÉDITEUR"), true).unwrap();
    assert_eq!(result["matched"], 2);
    assert_eq!(result["groups"], 1);
    assert_eq!(result["programs"][0]["name"], "Éditeur.exe");
    assert_eq!(result["programs"][0]["cpuPercent"], 10.);
    let parent = process(&fake, 4).unwrap();
    assert_eq!(parent["children"]["count"], 3);
    assert_eq!(parent["children"]["names"].as_array().unwrap().len(), 2);
}

#[test]
fn npu_is_independent_from_gpu_and_groups_by_physical_engine() {
    let mut fake = machine();
    let snapshot = Arc::get_mut(fake.snapshot.as_mut().unwrap()).unwrap();
    snapshot.hardware.npus.push(argus_core::hardware::NpuStats {
        id: "91".into(),
        name: "Contoso".into(),
        util: Some(66.),
        ..Default::default()
    });
    for (p, (node, load)) in snapshot.processes[1..4]
        .iter_mut()
        .zip([(0, 28.), (0, 26.), (1, 38.)])
    {
        p.npu = Some(Arc::new(argus_core::gpu_process::NpuUsage {
            util: load,
            engine: Some("Compute".into()),
            engines: vec![argus_core::gpu_process::GpuEngineUsage {
                id: format!("91:0:{node}").into(),
                name: "Compute".into(),
                util: load,
            }],
        }));
    }
    let overview = ask(&fake, Query::Overview).unwrap();
    assert_eq!(overview["npus"][0]["utilizationPercent"], 66.);
    let query = |by_name| {
        ask(
            &fake,
            Query::Processes {
                sort: ProcessSort::Npu,
                limit: 5,
                name: None,
                by_name,
            },
        )
        .unwrap()
    };
    assert_eq!(query(true)["programs"][0]["npuPercent"], 54.);
    let list = query(false);
    assert_eq!(list["processes"][0]["npuPercent"], 38.);
    assert!(list["processes"][4]["npuPercent"].is_null());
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
fn pending_processes_contribute_identity_but_no_counter_readings() {
    let mut fake = machine();
    let snapshot = Arc::get_mut(fake.snapshot.as_mut().unwrap()).unwrap();
    // Raw values that would change the sums and the order if they were read.
    // GPU memory is 0 in a pending row whenever its counters are available.
    let mut pending = row(10, 4, "new.exe", 90., 900);
    pending.counters_pending = true;
    pending.gpu_dedicated = Some(0);
    pending.gpu_shared = Some(0);
    let mut sibling = row(11, 4, "mixed.exe", 50., 500);
    sibling.counters_pending = true;
    sibling.gpu_dedicated = Some(700 << 20);
    let mut measured = row(12, 4, "mixed.exe", 0., 20);
    measured.gpu = 5.;
    measured.gpu_dedicated = Some(30 << 20);
    snapshot.processes = vec![pending, sibling, measured];

    let details = process(&fake, 10).unwrap();
    assert_eq!(details["pid"], 10);
    for key in [
        "session",
        "windowsComponent",
        "suspended",
        "efficiencyMode",
        "basePriority",
        "cpuPercent",
        "cpuTimeSeconds",
        "privateMemoryMiB",
        "workingSetMiB",
        "commitMiB",
        "ioReadKiBps",
        "ioWriteKiBps",
        "gpuPercent",
        "gpuDedicatedMiB",
        "gpuSharedMiB",
        "threads",
        "handles",
    ] {
        assert_eq!(details.get(key), Some(&Value::Null), "{key}");
        let told = process(&fake, 12).unwrap();
        // The test's row has no shared GPU memory reading.
        assert_eq!(told[key].is_null(), key == "gpuSharedMiB", "{key}");
    }
    let list = processes(&fake, ProcessSort::Cpu, 3, None, false).unwrap();
    let groups = processes(&fake, ProcessSort::Memory, 2, None, true).unwrap();
    let mixed = &groups["programs"][0];
    assert_eq!(mixed["processes"], 2);
    assert_eq!(mixed["cpuPercent"], 0.);
    assert_eq!(mixed["memoryMiB"], 20.);
    assert_eq!(mixed["gpuPercent"], 5.);
    assert_eq!(mixed["gpuMemoryMiB"], 30.);
    // Indexing a missing row or key also yields null, so look the keys up.
    for key in ["cpuPercent", "memoryMiB", "gpuPercent", "gpuMemoryMiB"] {
        let unmeasured = Some(&Value::Null);
        assert_eq!(list["processes"][1].get(key), unmeasured, "{key}");
        assert_eq!(groups["programs"][1].get(key), unmeasured, "{key}");
    }
}

#[test]
fn network_use_is_told_before_the_counters_but_not_before_the_creation_time() {
    let mut fake = machine();
    let snapshot = Arc::get_mut(fake.snapshot.as_mut().unwrap()).unwrap();
    snapshot.process_network = true;
    let mut dated = row(10, 4, "dated.exe", 0., 0);
    dated.counters_pending = true;
    dated.net_received = 2048;
    let mut undated = row(11, 4, "undated.exe", 0., 0);
    undated.counters_pending = true;
    undated.create_time = ProcessBirthMs::PENDING;
    snapshot.processes = vec![undated, row(12, 4, "idle.exe", 0., 0), dated];

    let read = |pid| process(&fake, pid).unwrap()["networkReceiveKiBps"].clone();
    assert_eq!(read(10), 2.);
    assert_eq!(read(12), 0.);
    assert!(read(11).is_null());
    for (by_name, rows) in [(false, "processes"), (true, "programs")] {
        let list = processes(&fake, ProcessSort::Network, 3, None, by_name).unwrap();
        let told: Vec<_> = (0..3)
            .map(|i| (&list[rows][i]["name"], &list[rows][i]["networkKiBps"]))
            .collect();
        assert_eq!(told[0], (&Value::from("dated.exe"), &Value::from(2.)));
        assert_eq!(told[1], (&Value::from("idle.exe"), &Value::from(0.)));
        assert_eq!(told[2], (&Value::from("undated.exe"), &Value::Null));
    }
}

#[test]
fn measured_processes_rank_above_pending_ones() {
    let mut fake = machine();
    let snapshot = Arc::get_mut(fake.snapshot.as_mut().unwrap()).unwrap();
    // First in the snapshot and by name, so a tie would leave it ahead.
    let mut pending = row(10, 4, "fresh.exe", 90., 900);
    pending.counters_pending = true;
    snapshot.processes = vec![
        pending,
        row(11, 4, "idle.exe", 0., 0),
        row(12, 4, "small.exe", 1., 10),
    ];

    for sort in [ProcessSort::Cpu, ProcessSort::Memory] {
        for (by_name, rows) in [(false, "processes"), (true, "programs")] {
            let list = processes(&fake, sort, 3, None, by_name).unwrap();
            let names: Vec<_> = (0..3).map(|i| &list[rows][i]["name"]).collect();
            assert_eq!(names, ["small.exe", "idle.exe", "fresh.exe"], "{rows}");
        }
    }
    // Of two that use no GPU and no disk, the measured ones still come first.
    for sort in [ProcessSort::Gpu, ProcessSort::Disk] {
        let snapshot = Arc::get_mut(fake.snapshot.as_mut().unwrap()).unwrap();
        for p in &mut snapshot.processes[1..] {
            p.disk_read = Some(0);
        }
        let list = processes(&fake, sort, 3, None, false).unwrap();
        assert_eq!(list["processes"][2]["name"], "fresh.exe", "{sort:?}");
    }
}

#[test]
fn a_process_lists_its_non_empty_taskbar_window_titles_in_order() {
    let mut fake = machine();
    let snapshot = Arc::get_mut(fake.snapshot.as_mut().unwrap()).unwrap();
    snapshot.windows = vec![
        TaskbarWindow {
            pid: 100,
            handle: 1,
            title: "First Tab".into(),
            hung_since: None,
        },
        TaskbarWindow {
            pid: 200,
            handle: 2,
            title: "Editor Notes".into(),
            hung_since: None,
        },
        TaskbarWindow {
            pid: 100,
            handle: 3,
            title: "".into(),
            hung_since: None,
        },
        TaskbarWindow {
            pid: 100,
            handle: 4,
            title: "Second Tab".into(),
            hung_since: None,
        },
        TaskbarWindow {
            pid: 101,
            handle: 5,
            title: "".into(),
            hung_since: None,
        },
    ];

    let browser = ask(&fake, Query::Process { pid: 100 }).unwrap();
    assert_eq!(browser["windows"], json!(["First Tab", "Second Tab"]));

    let editor = ask(&fake, Query::Process { pid: 200 }).unwrap();
    assert_eq!(editor["windows"], json!(["Editor Notes"]));

    // Only an empty caption: empty array.
    let helper = ask(&fake, Query::Process { pid: 101 }).unwrap();
    assert_eq!(helper["windows"], json!([]));

    // No taskbar windows at all: empty array.
    let system = ask(&fake, Query::Process { pid: 4 }).unwrap();
    assert_eq!(system["windows"], json!([]));
}

#[test]
fn client_names_strip_controls_fold_whitespace_and_bound_unicode() {
    let mut snapshot = Snapshot {
        processes: vec![
            row(100, 4, "Contoso.exe", 0., 0),
            row(101, 100, "argus.exe", 0., 0),
        ],
        ..Default::default()
    };
    let name = |s: &Snapshot| client_of(s, 101);
    let controls = "\0\u{85}\u{61c}\u{200e}\u{200f}\u{202a}\u{202b}\u{202c}\u{202d}\u{202e}\u{2066}\u{2067}\u{2068}\u{2069}";
    let (left, right, wide) = ("程", "序", "界"); // i18n-ignore: synthetic descriptions.
    snapshot.processes[0].description =
        Some(format!("  {left}{controls}{right}  \u{2003} Contoso  ").into());
    assert_eq!(name(&snapshot), Some(format!("{left}{right} Contoso")));
    snapshot.processes[0].description = Some(wide.repeat(64).into());
    assert_eq!(name(&snapshot).unwrap(), wide.repeat(64));
    snapshot.processes[0].description = Some(wide.repeat(65).into());
    assert_eq!(name(&snapshot).unwrap(), format!("{}…", wide.repeat(63)));
    snapshot.processes[0].description = Some(controls.into());
    assert_eq!(name(&snapshot).as_deref(), Some("Contoso.exe"));
    snapshot.processes[0].name = controls.into();
    assert_eq!(name(&snapshot), None);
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
        Query::CompareHistoryProcesses {
            from: NOW - 5000,
            to: NOW,
            limit: 5,
        },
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
    for (from, to) in [
        (NOW, NOW),
        (NOW, NOW - 1),
        (NOW - MAX_RANGE_MS - 1, NOW),
        (i64::MIN, i64::MAX),
        (i64::MIN + 1, i64::MAX - 1),
        (i64::MAX, i64::MIN),
    ] {
        assert_eq!(
            ask(&fake, Query::HistoryEvents { from, to, limit: 5 })
                .unwrap_err()
                .0,
            Refusal::Invalid
        );
    }
    assert!(range(i64::MIN, i64::MIN + MAX_RANGE_MS).is_ok());
    assert!(range(i64::MAX - MAX_RANGE_MS, i64::MAX).is_ok());
}

#[test]
fn adapter_labels_must_identify_one_network_device() {
    let channel = |group: &str, name: &str, id: &str, direction: &str| history::HistoryChannel {
        key: format!("nic.{id}.{direction}"),
        group: group.into(),
        label: name.into(),
        device: Some(id.into()),
        ..Default::default()
    };
    let mut channels = vec![
        channel("disk", "Wi-Fi", "disk", "read"),
        channel("network", "Wi-Fi 2", "b", "send"),
        channel("network", "Wi-Fi", "a", "receive"),
    ];
    assert_eq!(
        adapter_keys(&channels, "Wi-Fi").unwrap_err().0,
        Refusal::Unavailable
    );
    channels.push(channel("network", "Wi-Fi", "a", "send"));
    assert_eq!(
        adapter_keys(&channels, "Wi-Fi").unwrap(),
        ["nic.a.receive", "nic.a.send"]
    );
    assert_eq!(
        adapter_keys(&channels, "Wi").unwrap_err().0,
        Refusal::Invalid
    );
    channels.push(channel("network", "Wi-Fi", "c", "receive"));
    assert_eq!(
        adapter_keys(&channels, "Wi-Fi").unwrap_err().0,
        Refusal::Invalid
    );
}

#[test]
fn named_adapter_reads_both_directions_from_history() {
    let query = crate::automation::tools::query(
        "get_history_series",
        &json!({"adapter": "Wi-Fi", "points": 1}),
        NOW,
        &|_| 0,
    )
    .unwrap();
    let result = recorded_answer("adapter", query, |rec| {
        let mut info = NicInfo::default();
        info.name = "Wi-Fi".into();
        let mut sample = Snapshot::default();
        sample.hardware.nics.push(NicStats {
            info: Arc::new(info),
            rx: 2048,
            tx: 512,
        });
        for at in [NOW - 15_000, NOW - 10_000, NOW - 5000] {
            sample.timestamp = at;
            rec.record(&sample);
        }
    });
    assert_eq!(result["adapter"], "Wi-Fi");
    let columns = result["series"].as_object().unwrap();
    assert_eq!(columns.len(), 2);
    for (direction, rate) in [(".receive", 2048.), (".send", 512.)] {
        let (_, column) = columns
            .iter()
            .find(|(k, _)| k.ends_with(direction))
            .unwrap();
        assert_eq!(column["unit"], "bytesPerSecond");
        assert_eq!(column["mean"], json!([rate]));
        assert_eq!(column["max"], json!([rate]));
    }
}

#[test]
fn timestamps_alone_do_not_establish_adapter_rates() {
    let column = |value| history::Column {
        mean: vec![None, value],
        ..Default::default()
    };
    let series = history::HistorySeries {
        ts: vec![NOW - 5000, NOW],
        series: [
            ("nic.a.receive".into(), column(Some(0.))),
            ("nic.a.send".into(), column(None)),
        ]
        .into(),
        ..Default::default()
    };
    assert!(has_rate(&series, "nic.a.receive"));
    assert!(!has_rate(&series, "nic.a.send"));
    assert!(!has_rate(&series, "nic.b.receive"));
}

#[test]
fn explicit_keys_still_return_the_recorded_subset() {
    let query = Query::HistorySeries {
        metrics: SeriesMetrics::Keys(vec!["cpu".into(), "missing".into()]),
        from: NOW - 60_000,
        to: NOW,
        points: 1,
    };
    let result = recorded_answer("partial", query, |rec| {
        for at in [NOW - 15_000, NOW - 10_000, NOW - 5000] {
            record_cpu(rec, at, 37.);
        }
    });
    assert_eq!(result["series"]["cpu"]["mean"], json!([37.]));
    assert_eq!(result["notRecorded"], json!(["missing"]));
}

#[test]
fn default_series_returns_cpu_values_from_a_recorded_day() {
    let query = crate::automation::tools::query(
        "get_history_series",
        &serde_json::json!({"keys": ["cpu"]}),
        NOW,
        &|_| 0,
    )
    .unwrap();
    let result = recorded_answer("day", query, |rec| {
        for at in [NOW - 20_000, NOW - 15_000, NOW - 10_000] {
            record_cpu(rec, at, 37.);
        }
    });
    let at = result["at"].as_array().unwrap();
    assert!(result.get("adapter").is_none());
    let means = result["series"]["cpu"]["mean"].as_array().unwrap();
    assert!(!at.is_empty() && at.len() <= 60);
    assert_eq!(means.len(), at.len());
    assert!(means.iter().any(|v| v.as_f64() == Some(37.)));
    assert_eq!(result["bucketSeconds"], 1800);
}

#[test]
fn long_series_combines_core_buckets_and_keeps_gaps() {
    let from = NOW - MAX_RANGE_MS;
    let query = Query::HistorySeries {
        metrics: SeriesMetrics::Keys(
            [
                "cpu",
                "cpuPeak",
                "cpuKernel",
                "cpuClock",
                "cpuPower",
                "cpuTemp",
                "cpuVoltage",
                "memUsed",
            ]
            .map(String::from)
            .to_vec(),
        ),
        from,
        to: NOW,
        points: 2,
    };
    let result = recorded_answer("long", query, |rec| {
        for (at, cpu) in [
            (from + 5000, 20.),
            (from + 86_400_000, 60.),
            (NOW - 15_000, 80.),
            (NOW - 10_000, 80.),
        ] {
            record_cpu(rec, at, cpu);
        }
    });
    assert_eq!(
        result["at"],
        json!([iso(from, 8 * 3600), iso(from + MAX_RANGE_MS / 2, 8 * 3600)])
    );
    assert_eq!(result["bucketSeconds"], MAX_RANGE_MS / 2 / 1000);
    assert_eq!(result["series"]["cpu"]["mean"], json!([40., 80.]));
    assert_eq!(result["series"]["cpu"]["max"], json!([60., 80.]));
    assert_eq!(result["series"]["cpuVoltage"]["mean"], json!([null, null]));
    assert_eq!(result["series"]["cpuVoltage"]["max"], json!([null, null]));
    assert!(!result["gaps"].as_array().unwrap().is_empty());
}

#[test]
fn half_second_series_keeps_the_mean_and_peak_within_the_point_limit() {
    let from = NOW - 4000;
    for (tag, points) in [("dense", 4), ("raw", 20)] {
        let query = Query::HistorySeries {
            metrics: SeriesMetrics::Keys(vec!["cpu".into(), "cpuClock".into()]),
            from,
            to: NOW,
            points,
        };
        let result = recorded_answer(tag, query, |rec| {
            for i in 0..=8 {
                let mut sample = Snapshot {
                    timestamp: from + i * 500,
                    ..Default::default()
                };
                sample.system.cpu = if i % 2 == 0 { 20. } else { 80. };
                sample.hardware.cpu_mhz = (i == 0).then_some(1500);
                rec.record(&sample);
            }
        });
        let cpu = &result["series"]["cpu"];
        let n = result["at"].as_array().unwrap().len();
        assert!(n > 0 && n <= points);
        assert_eq!(cpu["max"].as_array().unwrap().len(), n);
        if points == 4 {
            assert_eq!(cpu["mean"], json!([50., 50., 50., 40.]));
            assert_eq!(cpu["max"], json!([80., 80., 80., 80.]));
            let clock = &result["series"]["cpuClock"];
            assert_eq!(clock["mean"], json!([1500., null, null, null]));
            assert_eq!(clock["max"], clock["mean"]);
        } else {
            assert_eq!(n, 9);
            assert_eq!(cpu["max"], cpu["mean"]);
        }
    }
}

#[test]
fn history_comparison_matches_all_instances_before_limiting_each_side() {
    let from = NOW - 20_000;
    let result = recorded_answer(
        "compare",
        Query::CompareHistoryProcesses {
            from,
            to: NOW,
            limit: 1,
        },
        |rec| {
            rec.configure(history::Recording {
                processes: 0,
                ..Default::default()
            });
            for (i, timestamp) in [from, NOW].into_iter().enumerate() {
                let mut worker = row(7, 0, "worker.exe", 2., 32);
                worker.create_time = ProcessBirthMs(NOW - 30_000 + i as i64 * 500);
                rec.record(&Snapshot {
                    timestamp,
                    processes: vec![
                        row(1, 0, "busy.exe", 80., 100),
                        row(2 + i as u32, 0, "quiet.exe", 1., 40),
                        worker,
                    ],
                    ..Default::default()
                });
            }
            rec.stop(false);
        },
    );
    for (side, millis, span) in [("onlyAtFrom", ".000", 1.), ("onlyAtTo", ".500", 5.)] {
        let frame = &result[side];
        assert_eq!(frame["spanSeconds"], span);
        assert_eq!(frame["recorded"], 3);
        assert_eq!(frame["count"], 2);
        assert_eq!(frame["processes"].as_array().unwrap().len(), 1);
        let process = &frame["processes"][0];
        assert_eq!(process["pid"], 7);
        assert_eq!(process["memoryMiB"], 32.);
        assert!(process["startedAt"].as_str().unwrap().contains(millis));
    }
}

#[test]
fn nearby_queries_can_select_the_same_recorded_frame() {
    let result = recorded_answer(
        "compare-same",
        Query::CompareHistoryProcesses {
            from: NOW - 100,
            to: NOW,
            limit: 5,
        },
        |rec| {
            rec.record(&Snapshot {
                timestamp: NOW,
                processes: vec![row(7, 0, "one.exe", 2., 50)],
                ..Default::default()
            });
            rec.stop(false);
        },
    );
    for side in ["onlyAtFrom", "onlyAtTo"] {
        assert_eq!(result[side]["recorded"], 1);
        assert_eq!(result[side]["count"], 0);
        assert_eq!(result[side]["processes"], json!([]));
    }
    assert_eq!(result["onlyAtFrom"]["at"], result["onlyAtTo"]["at"]);
}

#[test]
fn history_comparison_refuses_a_gap_at_either_end() {
    let from = NOW - 120_000;
    for (timestamp, missing) in [(from, "to"), (NOW, "from")] {
        let query = Query::CompareHistoryProcesses {
            from,
            to: NOW,
            limit: 1,
        };
        let (reason, message) = recorded_result("compare-gap", query, |rec| {
            record_cpu(rec, timestamp, 2.);
            rec.stop(false);
        })
        .unwrap_err();
        assert_eq!(reason, Refusal::Unavailable);
        assert!(message.contains(&format!("`{missing}`")), "{message}");
    }
}

#[test]
fn historical_memory_ranking_selects_before_the_500_row_limit() {
    let from = NOW - 10_000;
    let query = Query::HistoryProcesses {
        from,
        to: NOW,
        sort: HistorySort::Memory,
        limit: 1,
    };
    let result = recorded_answer("rank", query, |rec| {
        rec.configure(history::Recording {
            processes: 0,
            ..Default::default()
        });
        let mut sample = Snapshot {
            timestamp: from,
            processes: (1..=500)
                .map(|pid| row(pid, 0, "worker.exe", 5., 1))
                .collect(),
            ..Default::default()
        };
        sample.processes.push(row(501, 0, "large.exe", 0., 800));
        rec.record(&sample);
        rec.stop(false);
    });
    assert_eq!(result["listed"], 500);
    assert_eq!(result["processes"][0]["pid"], 501);
    assert_eq!(result["processes"][0]["memoryPeakMiB"], 800.);
}

fn follow(pid: u32, metrics: &[ProcessMetric], from: i64, points: usize) -> Query {
    Query::ProcessHistory {
        pid,
        metrics: metrics.to_vec(),
        from,
        to: NOW,
        points,
    }
}

#[test]
fn one_process_is_followed_while_it_was_recorded() {
    let from = NOW - 20_000;
    let query = follow(7, &[ProcessMetric::Memory, ProcessMetric::Cpu], from, 4);
    let result = recorded_answer("follow", query, |rec| {
        for i in 0..4 {
            let mut sample = Snapshot {
                timestamp: from + i * 5000,
                processes: vec![row(8, 0, "other.exe", 50., 900)],
                ..Default::default()
            };
            // Gone in the third sample.
            if i != 2 {
                let grown = 100 * (i as u64 + 1);
                sample
                    .processes
                    .push(row(7, 0, "grows.exe", 2. * i as f32, grown));
            }
            rec.record(&sample);
        }
        rec.stop(false);
    });
    assert_eq!(result["bucketSeconds"], 5);
    assert_eq!(result["at"].as_array().unwrap().len(), 4);
    assert_eq!(result["found"], 1);
    let process = &result["processes"][0];
    assert_eq!(process["name"], "grows.exe");
    assert_eq!(process["memoryPeakMiB"], 400.);
    assert_eq!(
        process["series"],
        serde_json::json!({
            "memoryMiB": [100., 200., null, 400.],
            "cpuPercent": [0., 2., null, 6.],
        })
    );
}

#[test]
fn a_process_is_followed_no_further_than_the_end_asked_for() {
    let from = NOW - 20_000;
    // Three buckets of whole seconds go on for 2.3 s after the end, into the
    // third sample.
    let query = Query::ProcessHistory {
        pid: 7,
        metrics: vec![ProcessMetric::Memory],
        from,
        to: from + 9700,
        points: 3,
    };
    let result = recorded_answer("follow-end", query, |rec| {
        for i in 0..4 {
            let grown = 100 * (i as u64 + 1);
            rec.record(&Snapshot {
                timestamp: from + i * 5000,
                processes: vec![row(7, 0, "grows.exe", 5., grown)],
                ..Default::default()
            });
        }
        rec.stop(false);
    });
    assert_eq!(result["bucketSeconds"], 4);
    assert_eq!(result["at"].as_array().unwrap().len(), 3);
    assert_eq!(result["recordedSeconds"], 9);
    let process = &result["processes"][0];
    assert_eq!(process["memoryPeakMiB"], 200.);
    assert_eq!(process["lastSeen"], iso(from + 5000, 8 * 3600));
    assert_eq!(process["series"]["memoryMiB"][2], 200.);
}

#[test]
fn a_reused_process_id_is_told_apart_newest_first() {
    let from = NOW - 15_000;
    let query = follow(7, &[ProcessMetric::Memory], from, 3);
    let result = recorded_answer("reused", query, |rec| {
        for (i, name) in ["same.exe", "same.exe", "other.exe"]
            .into_iter()
            .enumerate()
        {
            let started = from + i as i64 * 5000;
            let mut process = row(7, 0, name, 5., 100 * (i as u64 + 1));
            process.create_time = ProcessBirthMs(started);
            rec.record(&Snapshot {
                timestamp: started,
                processes: vec![process],
                ..Default::default()
            });
        }
        rec.stop(false);
    });
    assert_eq!(result["found"], 3);
    let told: Vec<_> = result["processes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| (p["name"].clone(), p["series"]["memoryMiB"].clone()))
        .collect();
    use serde_json::json;
    assert_eq!(
        told,
        [
            (json!("other.exe"), json!([null, null, 300.])),
            (json!("same.exe"), json!([null, 200., null])),
            (json!("same.exe"), json!([100., null, null])),
        ]
    );
}

#[test]
fn an_unrecorded_process_is_refused_as_unavailable() {
    let dir = std::env::temp_dir().join(format!("argus-mcp-unseen-{}", std::process::id()));
    history::prepare_directory(&dir, None).unwrap();
    let mut fake = machine();
    fake.history = Some(dir.clone());
    let query = follow(7, &[ProcessMetric::Cpu], NOW - 10_000, 2);
    let (reason, message) = ask(&fake, query.clone()).unwrap_err();
    assert_eq!(reason, Refusal::Unavailable);
    assert!(message.starts_with("Nothing was recorded"), "{message}");
    let mut recorder = history::HistoryRecorder::new(dir.clone());
    record_cpu(&mut recorder, NOW - 10_000, 5.);
    recorder.stop(false);
    let (reason, message) = ask(&fake, query).unwrap_err();
    assert_eq!(reason, Refusal::Unavailable);
    assert!(message.starts_with("Process 7 is not"), "{message}");
    for (metrics, points) in [(&[][..], 2), (&[ProcessMetric::Cpu][..], 0)] {
        let refused = ask(&fake, follow(7, metrics, NOW - 10_000, points));
        assert_eq!(refused.unwrap_err().0, Refusal::Invalid);
    }
    drop(recorder);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn history_moment_distinguishes_unrecorded_traffic_from_idle_processes() {
    for (tag, enabled) in [("net-off", false), ("net-on", true)] {
        let query = Query::HistoryMoment { at: NOW, limit: 2 };
        let result = recorded_answer(tag, query, |rec| {
            rec.configure(history::Recording {
                groups: history::RecordGroups {
                    process_network: enabled,
                    ..Default::default()
                },
                ..Default::default()
            });
            let mut active = row(10, 0, "active.exe", 20., 10);
            active.net_received = 8192;
            rec.record(&Snapshot {
                timestamp: NOW,
                process_network: true,
                processes: vec![active, row(11, 0, "idle.exe", 10., 10)],
                ..Default::default()
            });
            rec.stop(false);
        });
        let rows = result["processes"].as_array().unwrap();
        assert_eq!(rows.len(), 2);
        let rates = rows.iter().map(|p| &p["networkKiBps"]).collect::<Vec<_>>();
        if enabled {
            assert!(rates[0].as_f64().unwrap() > 0.);
            assert_eq!(rates[1], 0.);
        } else {
            assert!(rows.iter().all(|p| p.get("networkKiBps").is_some()));
            assert_eq!(rates, [&Value::Null, &Value::Null]);
        }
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
            metrics: SeriesMetrics::Keys(vec!["cpu".into()]),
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

/// What a client, or anything else that can open the pipe, may send: MCP
/// lines through the bridge's session, and requests as the instance reads
/// them, answered from a recorded day.
#[test]
fn fuzz_automation_messages() {
    use crate::automation::{mcp, protocol, tools};
    use argus_core::startup::StartupItem;

    struct Local(Fake);
    impl mcp::Backend for Local {
        fn ask(&mut self, query: &Query) -> Result<Value, String> {
            // As it goes over the pipe.
            let sent = serde_json::to_vec(&protocol::Request {
                protocol: protocol::PROTOCOL,
                query: query.clone(),
            })
            .unwrap();
            let request = protocol::read_request(&sent).expect("the bridge's own request");
            answer(&request.query, &self.0).map_err(|(_, message)| message)
        }
        fn now(&self) -> i64 {
            NOW
        }
        fn offset_at(&self, ms: i64) -> i32 {
            crate::automation::format::local_offset(ms)
        }
    }

    let dir = std::env::temp_dir().join(format!("argus-mcp-fuzz-{}", std::process::id()));
    history::prepare_directory(&dir, None).unwrap();
    let mut recorder = history::HistoryRecorder::new(dir.clone());
    for i in 0..40 {
        let mut sample = Snapshot {
            timestamp: NOW - 400_000 + i * 5_000,
            ..Default::default()
        };
        sample.system.cpu = i as f32;
        sample.processes = vec![row(100, 4, "browser.exe", 30., 900)];
        recorder.record(&sample);
    }
    drop(recorder);
    let mut fake = machine();
    fake.history = Some(dir.clone());
    fake.startup = vec![StartupItem::default()];
    let mut backend = Local(fake);

    let request = |query: Query| {
        serde_json::to_vec(&protocol::Request {
            protocol: protocol::PROTOCOL,
            query,
        })
        .unwrap()
    };
    let (from, to) = (NOW - 500_000, NOW);
    let mut seeds = vec![
        request(Query::Overview),
        request(Query::Startup),
        request(Query::Process { pid: 100 }),
        request(Query::HistoryMetrics { from, to }),
        request(Query::HistoryEvents { from, to, limit: 5 }),
        request(Query::CompareHistoryProcesses { from, to, limit: 5 }),
        request(Query::HistoryMoment {
            at: from + 200_000,
            limit: 5,
        }),
        request(Query::HistoryProcesses {
            from,
            to,
            sort: HistorySort::CpuPeak,
            limit: 5,
        }),
        request(Query::HistorySeries {
            metrics: SeriesMetrics::Keys(vec!["cpu".into(), "memUsed".into()]),
            from,
            to,
            points: 60,
        }),
        request(Query::ProcessHistory {
            pid: 100,
            metrics: vec![ProcessMetric::Cpu, ProcessMetric::Network],
            from,
            to,
            points: 60,
        }),
        request(Query::Processes {
            sort: ProcessSort::Gpu,
            limit: 5,
            name: Some("Browser".into()),
            by_name: true,
        }),
    ];
    seeds.push(br#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26"}}"#.to_vec());
    for tool in tools::list()["tools"].as_array().unwrap() {
        let call = json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {
            "name": tool["name"],
            "arguments": {"from": "2026-12-04T14:32", "to": "now", "at": "2026-12-04 10:00:05+08:00",
                "keys": ["cpu"], "pid": 100, "sortBy": "cpu", "limit": 3, "points": 9},
        }});
        seeds.push(serde_json::to_vec(&call).unwrap());
        seeds.push(serde_json::to_vec(&json!([call])).unwrap());
    }
    argus_fuzz::Fuzz::new("app-automation", seeds)
        .json()
        .words(&[
            "9223372036854775807", "-9223372036854775808", "253402300799999", "from", "to", "at",
            "0001-01-01T00:00:00Z", "9999-12-31T23:59:59+23:59", "now", "points", "limit", "null",
        ])
        .longest(16 << 10)
        .run(|input| {
            let mut session = mcp::Session::default();
            let hello = br#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26"}}"#;
            session.handle(hello, &mut backend);
            for line in input.split(|&b| b == b'\n').take(4) {
                if let Some(reply) = session.handle(line, &mut backend) {
                    std::hint::black_box(serde_json::to_vec(&reply).unwrap());
                }
            }
            if let Ok(request) = protocol::read_request(input) {
                let _ = std::hint::black_box(answer(&request.query, &backend.0));
            }
        });
    let _ = std::fs::remove_dir_all(dir);
}

/// Times and paths alone: what a model writes, and what programs are called.
#[test]
fn fuzz_automation_text() {
    use crate::automation::format::{iso, parse_time, path};
    let folders = [
        (r"C:\Users\Contoso\AppData\Local".to_owned(), "LOCALAPPDATA"),
        (r"\\contoso-files\home".to_owned(), "HOMESHARE"),
        (HOME.to_owned(), "USERPROFILE"),
    ];
    argus_fuzz::Fuzz::new(
        "app-automation-text",
        [
            "2026-12-04T14:32:05+08:00",
            "2026-12-04 14:32",
            "9999-12-31T23:59:60-23:59",
            r"\\?\UNC\contoso-files\home\a",
            r"C:\Users\Contoso\AppData\Local\x.exe",
            r"\\?\C:\Users\Contoso",
        ],
    )
    .words(&[
        "T", "Z", "+", ":", r"\\?\", r"UNC\", "C:", "\\", "é", "\u{202e}",
    ])
    .run(|input| {
        let text = String::from_utf8_lossy(input);
        for offset in [0, 8 * 3600, -86_399] {
            if let Some(at) = parse_time(&text, NOW, |_| offset) {
                std::hint::black_box(iso(at, offset));
            }
        }
        std::hint::black_box(path(&text, &folders));
        std::hint::black_box(client_name(&text));
    });
}
