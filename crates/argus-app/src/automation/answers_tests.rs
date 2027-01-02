use std::path::{Path, PathBuf};
use std::sync::Arc;

use argus_core::actions::Processors;
use argus_core::app_windows::TaskbarWindow;
use argus_core::details::Integrity;
use argus_core::filelock::Locker;
use argus_core::hardware::disk_details::{
    AtaHealth, DiskCounter, DiskIdentity, DiskQuery, DiskQueryState, DiskQueryStatus,
};
use argus_core::hardware::{DiskInfo, DiskStats, NicInfo, NicStats};
use argus_core::inspector::{Entry, Kind};
use argus_core::process::ProcessRow;
use argus_core::rules::{CoreChoice, RuleCores};
use argus_core::services::ServiceInfo;
use argus_core::sessions::LogonSession;
use argus_core::startup::StartupItem;
use argus_core::{ProcessBirthMs, Snapshot};
use serde_json::Value;

use super::super::protocol::{ConnectionFilter, ProcessField, ProcessSort};
use super::*;

const NOW: i64 = 1_796_365_925_000;
const HOME: &str = r"C:\Users\Contoso";

struct Fake {
    snapshot: Option<Arc<Snapshot>>,
    history: Option<PathBuf>,
    services: Result<Vec<ServiceInfo>, String>,
    startup: Vec<StartupItem>,
    accounts: HashMap<u32, String>,
    details: ProcessDetails,
    connections: Vec<Connection>,
    /// What the helper would answer, whatever it is asked of 100; any other
    /// process has ended.
    held: inspector::Report,
    lockers: Result<LockReport, Option<ActionError>>,
    /// Of disk 0; the drivers of others do not answer.
    disk: Result<DiskDetails, NotRead>,
    rules: (Vec<ProcessRule>, HashMap<String, RuleStats>),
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

    fn details(&self, process: &ProcessRow) -> ProcessDetails {
        ProcessDetails {
            pid: process.pid,
            ..self.details.clone()
        }
    }

    fn accounts(&self, processes: &[&ProcessRow]) -> HashMap<u32, String> {
        processes
            .iter()
            .filter_map(|p| Some((p.pid, self.accounts.get(&p.pid)?.clone())))
            .collect()
    }

    fn connections(&self) -> Vec<Connection> {
        self.connections.clone()
    }

    fn inspect(&self, request: inspector::Request) -> inspector::Report {
        assert!(request.create_time.is_known());
        if request.pid != 100 {
            return inspector::Report {
                request,
                error: Some(ActionError::NotFound),
                ..Default::default()
            };
        }
        inspector::Report {
            request,
            ..self.held.clone()
        }
    }

    fn lockers(&self, _: Vec<String>) -> Result<LockReport, Option<ActionError>> {
        self.lockers.clone()
    }

    fn board(&self) -> BoardIdentity {
        BoardIdentity {
            manufacturer: Some("Contoso".into()),
            product: Some("Board One".into()),
            bios: None,
        }
    }

    fn disk(&self, index: u32) -> Result<DiskDetails, NotRead> {
        if index != 0 {
            return Err(NotRead::Unanswered);
        }
        self.disk.clone()
    }

    fn rules(&self) -> (Vec<ProcessRule>, HashMap<String, RuleStats>) {
        self.rules.clone()
    }

    fn now(&self) -> i64 {
        NOW
    }

    fn offset_at(&self, _: i64) -> i32 {
        8 * 3600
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

fn list(sort: ProcessSort, limit: usize, name: Option<&str>, by_name: bool) -> Query {
    Query::Processes {
        sort,
        limit,
        name: name.map(String::from),
        command_line: None,
        by_name,
        include: Vec::new(),
    }
}

fn processes(
    fake: &Fake,
    sort: ProcessSort,
    limit: usize,
    name: Option<&str>,
    by_name: bool,
) -> Result<Value, Refused> {
    ask(fake, list(sort, limit, name, by_name))
}

fn process(fake: &Fake, pid: u32) -> Result<Value, Refused> {
    ask(fake, Query::Process { pid })
}

fn machine() -> Fake {
    let mut snapshot = Snapshot {
        timestamp: NOW - 500,
        ..Default::default()
    };
    let mut browser = row(100, 4, "browser.exe", 30., 900);
    browser.facts.command_line = Some(r#""browser.exe" --profile Work"#.into());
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
        accounts: [(100, r"CONTOSO-PC\alice".to_owned())].into(),
        details: ProcessDetails::default(),
        connections: Vec::new(),
        held: inspector::Report::default(),
        lockers: Ok(LockReport::default()),
        disk: Err(NotRead::Unanswered),
        rules: Default::default(),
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
    result.unwrap()
}

fn record_cpu(recorder: &mut history::HistoryRecorder, timestamp: i64, cpu: f32) {
    let mut sample = Snapshot {
        timestamp,
        ..Default::default()
    };
    sample.system.cpu = cpu;
    recorder.record(&sample);
}

#[test]
fn a_process_is_told_with_its_command_line_account_and_whole_path() {
    let mut fake = machine();
    fake.details.integrity = Some(Integrity::Medium);
    let told = ask(&fake, Query::Process { pid: 100 }).unwrap();
    assert_eq!(told["commandLine"], r#""browser.exe" --profile Work"#);
    assert_eq!(told["account"], r"CONTOSO-PC\alice");
    assert_eq!(
        told["path"],
        format!(r"{HOME}\AppData\Local\Browser\browser.exe")
    );
    assert_eq!(told["integrity"], Integrity::Medium.as_str());
    // What Windows does not tell is null, not left out.
    let system = ask(&fake, Query::Process { pid: 4 }).unwrap();
    for key in ["commandLine", "account", "path"] {
        assert_eq!(system.get(key), Some(&Value::Null), "{key}");
    }
}

#[test]
fn a_list_tells_paths_command_lines_and_accounts_when_asked() {
    let fake = machine();
    let plain = processes(&fake, ProcessSort::Cpu, 1, None, false).unwrap();
    for key in ["path", "commandLine", "account"] {
        assert!(plain["processes"][0].get(key).is_none(), "{key}");
    }
    let query = Query::Processes {
        sort: ProcessSort::Cpu,
        limit: 5,
        name: None,
        command_line: None,
        by_name: false,
        include: vec![
            ProcessField::Path,
            ProcessField::CommandLine,
            ProcessField::Account,
        ],
    };
    let list = ask(&fake, query).unwrap();
    let browser = &list["processes"][0];
    assert_eq!(browser["pid"], 100);
    assert_eq!(browser["commandLine"], r#""browser.exe" --profile Work"#);
    assert_eq!(browser["account"], r"CONTOSO-PC\alice");
    assert!(browser["path"].as_str().unwrap().starts_with(HOME));
    assert_eq!(list["processes"][1].get("account"), Some(&Value::Null));
}

#[test]
fn processes_are_found_by_a_part_of_their_command_line() {
    let fake = machine();
    let with = |command_line: &str| {
        let query = Query::Processes {
            sort: ProcessSort::Cpu,
            limit: 5,
            name: None,
            command_line: Some(command_line.into()),
            by_name: false,
            include: Vec::new(),
        };
        ask(&fake, query).unwrap()
    };
    let found = with("--PROFILE work");
    assert_eq!(found["matched"], 1);
    assert_eq!(found["processes"][0]["pid"], 100);
    assert_eq!(with("--other")["matched"], 0);
}

#[test]
fn services_tell_their_command_and_account_when_asked() {
    let fake = machine();
    let of = |details| {
        let query = Query::Services {
            state: None,
            name: Some("ContosoUpdate".into()),
            details,
            limit: 5,
        };
        ask(&fake, query).unwrap()["services"][0].clone()
    };
    let told = of(true);
    assert_eq!(told["account"], r"CONTOSO-PC\alice");
    assert_eq!(
        told["command"],
        format!(r"{HOME}\updater.exe --token secret")
    );
    assert!(of(false).get("command").is_none());
}

#[test]
fn startup_items_tell_their_command_and_whole_task_path() {
    let mut fake = machine();
    let mut task = fake.startup[0].clone();
    task.location = "userTask";
    task.entry = r"\Contoso\Daily".into();
    task.id = format!("userTask|{}", task.entry);
    fake.startup.push(task);
    let reply = ask(&fake, Query::Startup).unwrap();
    let item = &reply["items"][0];
    assert_eq!(item["entry"], "Tool");
    assert!(item.get("taskPath").is_none());
    assert_eq!(item["program"], format!(r"{HOME}\Tool\tool.exe"));
    assert_eq!(
        item["command"],
        format!(r#""{HOME}\Tool\tool.exe" --token secret"#)
    );
    assert_eq!(reply["items"][1]["taskPath"], r"\Contoso\Daily");
}

#[test]
fn the_overview_tells_adapter_addresses() {
    let overview = ask(&machine(), Query::Overview).unwrap();
    let adapter = &overview["networkAdapters"][0];
    assert_eq!(adapter["macAddress"], "02-00-5E-10-00-01");
    assert_eq!(adapter["ipv4"], json!(["192.0.2.10"]));
    assert_eq!(adapter["ipv6"], json!(["2001:db8::10"]));
}

#[test]
fn connections_are_filtered_and_named_by_process() {
    let mut fake = machine();
    let connection = |pid, state, local_port, remote: Option<u16>| Connection {
        protocol: "tcp",
        ipv6: false,
        local_address: "192.0.2.10".into(),
        local_port,
        remote_address: remote.map(|_| "198.51.100.7".into()),
        remote_port: remote,
        state: Some(state),
        pid,
    };
    fake.connections = vec![
        connection(0, "timeWait", 50001, Some(443)),
        connection(200, "listen", 8080, None),
        connection(100, "established", 50002, Some(443)),
        connection(999, "established", 50003, Some(22)),
    ];
    let of = |filter| ask(&fake, Query::Connections { filter, limit: 10 }).unwrap();
    let all = of(ConnectionFilter::default());
    assert_eq!(all["total"], 4);
    let pids: Vec<_> = (0..4)
        .map(|i| all["connections"][i]["pid"].clone())
        .collect();
    // By name; those without one come last, and nobody's has no PID.
    assert_eq!(pids, [json!(100), json!(200), json!(null), json!(999)]);
    assert_eq!(all["connections"][0]["process"], "browser.exe");
    assert_eq!(all["connections"][0]["remoteAddress"], "198.51.100.7");
    assert!(all["connections"][3]["process"].is_null());
    assert_eq!(
        all["tcpStates"],
        json!({"established": 2, "listen": 1, "timeWait": 1})
    );
    for (filter, matched) in [
        (
            ConnectionFilter {
                port: Some(443),
                ..Default::default()
            },
            2,
        ),
        (
            ConnectionFilter {
                name: Some("EDITOR".into()),
                ..Default::default()
            },
            1,
        ),
        (
            ConnectionFilter {
                pid: Some(999),
                state: Some("listen".into()),
                ..Default::default()
            },
            0,
        ),
    ] {
        assert_eq!(of(filter.clone())["matched"], matched, "{filter:?}");
    }
}

fn holding(what: Kind, name: Option<&str>, limit: usize) -> Query {
    Query::Inspect {
        pid: 100,
        what,
        name: name.map(String::from),
        limit,
    }
}

#[test]
fn what_a_process_holds_is_searched_and_counted_by_type() {
    let mut fake = machine();
    let handle = |value, object_type: &str, name: Option<&str>| Entry::Handle {
        value,
        object_type: Some(object_type.into()),
        name: name.map(String::from),
        access: 0x12_0089,
    };
    fake.held.entries = vec![
        handle(0x10, "Event", None),
        handle(0x14, "Key", Some(r"\REGISTRY\MACHINE\SOFTWARE\Contoso")),
        handle(0x18, "Event", Some("ContosoReady")),
    ];
    let all = ask(&fake, holding(Kind::Handles, None, 2)).unwrap();
    assert_eq!(
        (&all["total"], &all["shown"], &all["types"]),
        (&json!(3), &json!(2), &json!({"Event": 2, "Key": 1}))
    );
    assert_eq!(all["handles"][0]["handle"], "0x10");
    assert_eq!(all["handles"][0]["access"], "0x120089");
    let found = ask(&fake, holding(Kind::Handles, Some("contoso"), 5)).unwrap();
    assert_eq!(found["matched"], 2);

    let thread = |tid, state, cpu_ms| Entry::Thread {
        tid,
        start: 0x7FF6_0000,
        priority: 8,
        state,
        wait_reason: 15,
        cpu_ms,
        switches: 3,
    };
    fake.held.entries = vec![thread(1, 5, 100), thread(2, 2, 9000)];
    let threads = ask(&fake, holding(Kind::Threads, None, 5)).unwrap();
    // The busiest first.
    assert_eq!(threads["threads"][0]["tid"], 2);
    assert_eq!(threads["threads"][0]["state"], "running");
    assert!(threads["threads"][0]["waitReason"].is_null());
    assert_eq!(threads["threads"][1]["waitReason"], "WrQueue");
    assert!(threads.get("types").is_none());
}

#[test]
fn what_cannot_be_read_of_a_process_is_refused_with_the_reason() {
    let mut fake = machine();
    fake.held.error = Some(ActionError::AccessDenied);
    let (reason, message) = ask(&fake, holding(Kind::Files, None, 5)).unwrap_err();
    assert_eq!(reason, Refusal::Unavailable);
    assert!(message.contains("administrator rights"), "{message}");
    // What was read before an error is told all the same.
    fake.held.entries = vec![Entry::File {
        value: 4,
        path: Some(r"C:\Data\report.docx".into()),
        access: None,
    }];
    fake.held.incomplete = true;
    let told = ask(&fake, holding(Kind::Files, None, 5)).unwrap();
    assert_eq!(told["files"][0]["path"], r"C:\Data\report.docx");
    assert_eq!(told["incomplete"], true);
}

#[test]
fn who_uses_a_file_is_told_by_name_and_only_for_paths_on_drives() {
    let mut fake = machine();
    fake.lockers = Ok(LockReport {
        lockers: vec![Locker {
            pid: 200,
            create_time: ProcessBirthMs(NOW - 60_000 + 200),
            app_name: "Editor".into(),
            handle_count: 2,
            handle_path: Some(r"C:\Data\report.docx".into()),
            ..Default::default()
        }],
        files_checked: 1,
        ..Default::default()
    });
    let users = |path: &str| {
        let paths = vec![path.to_owned()];
        ask(&fake, Query::FileUsers { paths })
    };
    for path in [r"C:\Data\report.docx", r"\\?\C:\Data"] {
        let told = users(path).unwrap();
        assert_eq!(told["processes"][0]["name"], "editor.exe", "{path}");
        assert_eq!(told["processes"][0]["openHandles"], 2);
        // Open handles were not looked at.
        assert_eq!(told["incomplete"], true);
    }
    for path in [
        "report.docx",
        r"C:report.docx",
        r"\Data",
        r"\\contoso-files\share\report.docx",
        r"\\?\UNC\contoso-files\share\report.docx",
        r"\\.\PhysicalDrive0",
    ] {
        assert_eq!(users(path).unwrap_err().0, Refusal::Invalid, "{path}");
    }
    let none = ask(&fake, Query::FileUsers { paths: Vec::new() });
    assert_eq!(none.unwrap_err().0, Refusal::Invalid);
    fake.lockers = Err(Some(ActionError::NotFound));
    let paths = vec![r"C:\Data\gone.docx".to_owned()];
    let (reason, message) = ask(&fake, Query::FileUsers { paths }).unwrap_err();
    assert_eq!(reason, Refusal::Unavailable);
    assert!(message.starts_with("There is no such"), "{message}");
}

#[test]
fn hardware_tells_the_board_and_leaves_what_is_not_known_null() {
    let told = ask(&machine(), Query::Hardware).unwrap();
    assert_eq!(told["board"]["product"], "Board One");
    assert_eq!(told["board"].get("bios"), Some(&Value::Null));
    assert!(told["cpu"]["watts"]["package"].is_null());
    assert!(told["cpu"].get("sensors").is_none());
    assert_eq!(told["gpus"], json!([]));
}

#[test]
fn a_disks_health_is_told_or_why_it_is_not_read() {
    let mut fake = machine();
    let mut info = DiskInfo::default();
    info.index = 0;
    let snapshot = Arc::get_mut(fake.snapshot.as_mut().unwrap()).unwrap();
    snapshot.hardware.disks = vec![DiskStats {
        info: Arc::new(info),
        ..Default::default()
    }];
    let health = |fake: &Fake, index| ask(fake, Query::DiskHealth { index });
    assert_eq!(health(&fake, 7).unwrap_err().0, Refusal::Invalid);
    for (why, said) in [
        (NotRead::Held, "ask the user"),
        (NotRead::Unanswered, "in time"),
    ] {
        fake.disk = Err(why);
        let (reason, message) = health(&fake, 0).unwrap_err();
        assert_eq!(reason, Refusal::Unavailable);
        assert!(message.contains(said), "{message}");
    }
    fake.disk = Ok(DiskDetails {
        queried_at: NOW as u64,
        identity: Some(DiskIdentity {
            serial_number: Some("CONTOSO-0001".into()),
            ..Default::default()
        }),
        ata_health: Some(AtaHealth {
            power_on_hours: Some(DiskCounter(1200)),
            // Beyond what a JSON reader keeps whole.
            uncorrectable_errors: Some(DiskCounter(u128::MAX)),
            ..Default::default()
        }),
        queries: vec![
            DiskQueryStatus {
                query: DiskQuery::Identity,
                state: DiskQueryState::Ready,
                win32_error: None,
            },
            DiskQueryStatus {
                query: DiskQuery::Trim,
                state: DiskQueryState::AccessDenied,
                win32_error: Some(5),
            },
        ],
        ..Default::default()
    });
    let told = health(&fake, 0).unwrap();
    assert_eq!(told["serialNumber"], "CONTOSO-0001");
    assert_eq!(told["smartSummary"]["powerOnHours"], 1200);
    let errors = &told["smartSummary"]["uncorrectableErrors"];
    assert_eq!(errors, &json!(u128::MAX.to_string()));
    let failed = told["notRead"].as_array().unwrap();
    assert_eq!(failed.len(), 1);
    assert_eq!(failed[0]["systemError"], 5);
}

#[test]
fn rules_are_told_with_their_cores_and_what_they_did() {
    let mut fake = machine();
    let choice = CoreChoice::Listed {
        processors: Processors::of_group(0, 0b1_0000_1111),
        processor: "Contoso CPU".into(),
        logical: 16,
    };
    fake.rules = (
        vec![ProcessRule {
            id: "one".into(),
            name: "editor.exe".into(),
            enabled: true,
            efficiency: Some(false),
            cores: Some(RuleCores {
                affinity: true,
                choice,
            }),
            ..Default::default()
        }],
        [(
            "one".to_owned(),
            RuleStats {
                applied: 3,
                denied: 1,
                ..Default::default()
            },
        )]
        .into(),
    );
    let told = ask(&fake, Query::Rules).unwrap();
    let rule = &told["rules"][0];
    assert_eq!(rule["program"], "editor.exe");
    assert_eq!(rule["efficiencyMode"], false);
    assert!(rule["priority"].is_null());
    assert_eq!(
        rule["cores"],
        json!({"choice": {"logicalProcessors": "0-3, 8"}, "by": "affinity"})
    );
    assert_eq!(
        (&rule["applied"], &rule["accessDenied"]),
        (&json!(3), &json!(1))
    );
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
fn process_groups_use_the_same_case_mapping_as_search() {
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
    let children = parent["children"]["processes"].as_array().unwrap();
    assert_eq!(children.len(), 3);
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
    let query = |by_name| ask(&fake, list(ProcessSort::Npu, 5, None, by_name)).unwrap();
    assert_eq!(query(true)["programs"][0]["npuPercent"], 54.);
    let list = query(false);
    assert_eq!(list["processes"][0]["npuPercent"], 38.);
    assert!(list["processes"][4]["npuPercent"].is_null());
}

#[test]
fn processes_are_sorted_limited_and_grouped_by_name() {
    let fake = machine();
    let top = ask(&fake, list(ProcessSort::Cpu, 2, None, false)).unwrap();
    assert_eq!(top["matched"], 5);
    assert_eq!(top["shown"], 2);
    assert_eq!(top["processes"][0]["pid"], 100);
    assert_eq!(top["processes"][1]["pid"], 200);
    // Not measured: null, and said why.
    assert!(top["processes"][0]["networkKiBps"].is_null());
    assert!(top["note"].is_string());

    let programs = ask(&fake, list(ProcessSort::Cpu, 10, Some("BROWSER"), true)).unwrap();
    assert_eq!(programs["groups"], 1);
    assert_eq!(programs["programs"][0]["processes"], 3);
    assert_eq!(programs["programs"][0]["cpuPercent"], 45.);
    assert_eq!(programs["programs"][0]["memoryMiB"], 1400.);

    let memory = ask(&fake, list(ProcessSort::Memory, 10, None, true)).unwrap();
    assert_eq!(memory["programs"][0]["name"], "editor.exe");
}

#[test]
fn a_process_names_its_parent_and_children() {
    let fake = machine();
    let browser = ask(&fake, Query::Process { pid: 100 }).unwrap();
    assert_eq!(browser["parent"]["name"], "System");
    assert_eq!(browser["children"]["count"], 2);
    assert_eq!(
        browser["children"]["processes"],
        json!([{"pid": 101, "name": "browser.exe"}, {"pid": 102, "name": "browser.exe"}])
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
            details: false,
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
            details: false,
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
                details: false,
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
        request(Query::Hardware),
        request(Query::Rules),
        request(Query::Connections {
            filter: ConnectionFilter {
                port: Some(443),
                ..Default::default()
            },
            limit: 5,
        }),
        request(holding(Kind::Handles, Some("Contoso"), 5)),
        request(Query::FileUsers {
            paths: vec![r"C:\Data".into()],
        }),
        request(Query::HistoryMetrics { from, to }),
        request(Query::HistoryEvents { from, to, limit: 5 }),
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
        request(list(ProcessSort::Gpu, 5, Some("Browser"), true)),
    ];
    seeds.push(br#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26"}}"#.to_vec());
    for tool in tools::list()["tools"].as_array().unwrap() {
        let call = json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {
            "name": tool["name"],
            "arguments": {"from": "2026-12-04T14:32", "to": "now", "at": "2026-12-04 10:00:05+08:00",
                "keys": ["cpu"], "pid": 100, "sortBy": "cpu", "limit": 3, "points": 9,
                "what": "handles", "paths": [r"C:\Data"], "disk": 0, "port": 443},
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

/// Times and names alone: what a model writes, and what programs are called.
#[test]
fn fuzz_automation_text() {
    use crate::automation::format::{iso, parse_time};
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
        let _ = std::hint::black_box(inspect::check_paths(&[text.to_string()]));
        std::hint::black_box(client_name(&text));
    });
}
