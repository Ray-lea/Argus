use std::path::{Path, PathBuf};
use std::sync::Arc;

use argus_core::app_windows::TaskbarWindow;
use argus_core::apps::InstalledApp;
use argus_core::cleanup::{CleanupCategory, CleanupRisk};
use argus_core::device_drivers::DriverPackage;
use argus_core::devices::{
    DeviceDetails, DeviceDriver, DeviceEvent, DeviceNode, DevicePower, DeviceState, DeviceTree,
};
use argus_core::firewall_center::FirewallProduct;
use argus_core::hardware::{
    BatteryInfo, BatteryStats, CpuInfo, MemoryInfo, MemorySlot, NicInfo, NicStats,
};
use argus_core::network_analysis::WiresharkInstall;
use argus_core::network_topology::{FirewallTotals, NetworkDomain, Port, PortKind};
use argus_core::process::ProcessRow;
use argus_core::services::ServiceInfo;
use argus_core::sessions::LogonSession;
use argus_core::startup::StartupItem;
use argus_core::{ProcessBirthMs, Snapshot};
use serde_json::Value;

use crate::tasks_timeline::{TaskProcessSeries, TaskResourceSample, TaskSeriesView};

use super::*;

const NOW: i64 = 1_796_365_925_000;
const HOME: &str = r"C:\Users\Contoso";

struct Fake {
    snapshot: Option<Arc<Snapshot>>,
    history: Option<PathBuf>,
    services: Result<Vec<ServiceInfo>, String>,
    startup: Vec<StartupItem>,
    folders: Vec<(String, &'static str)>,
    devices: Option<DeviceTree>,
    device_details: Vec<(String, DeviceDetails)>,
    apps: Option<Vec<InstalledApp>>,
    cleanup: Option<Vec<CleanupCategory>>,
    driver_packages: Option<Vec<DriverPackage>>,
    firewall_products: Option<Vec<FirewallProduct>>,
    wireshark: Option<WiresharkInstall>,
    task_series: Option<TaskSeriesView>,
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

    fn devices(&self, _include_hidden: bool) -> Option<DeviceTree> {
        self.devices.clone()
    }

    fn device_details(&self, id: &str) -> Option<DeviceDetails> {
        self.device_details
            .iter()
            .find(|(key, _)| key == id)
            .map(|(_, details)| details.clone())
    }

    fn installed_apps(&self) -> Option<Vec<InstalledApp>> {
        self.apps.clone()
    }

    fn cleanup_categories(&self) -> Option<Vec<CleanupCategory>> {
        self.cleanup.clone()
    }

    fn driver_packages(&self) -> Option<Vec<DriverPackage>> {
        self.driver_packages.clone()
    }

    fn firewall_products(&self) -> Option<Vec<FirewallProduct>> {
        self.firewall_products.clone()
    }

    fn wireshark(&self) -> Option<WiresharkInstall> {
        self.wireshark.clone()
    }

    fn task_series(&self, _from: i64, _to: i64) -> Option<TaskSeriesView> {
        self.task_series.clone()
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
        devices: None,
        device_details: Vec::new(),
        apps: None,
        cleanup: None,
        driver_packages: None,
        firewall_products: None,
        wireshark: None,
        task_series: None,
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
    std::fs::remove_dir_all(dir).unwrap();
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

#[test]
fn hardware_center_answers_readings_without_serials_or_network_addresses() {
    let mut fake = machine();
    let mut snapshot = (*fake.snapshot.clone().unwrap()).clone();
    let mut cpu = CpuInfo::default();
    cpu.name = "Contoso CPU".into();
    cpu.cores = 8;
    cpu.l1 = 512 * 1024;
    snapshot.hardware.cpu = Arc::new(cpu);
    let mut memory = MemoryInfo::default();
    memory.installed = 16 << 30;
    memory.slots = vec![MemorySlot {
        populated: true,
        capacity: Some(8 << 30),
        speed: Some(5600),
        ..Default::default()
    }];
    snapshot.hardware.memory = Arc::new(memory);
    let mut sensors = argus_core::hardware::CpuSensors::default();
    sensors.package_celsius = Some(55.);
    snapshot.hardware.cpu_sensors = Some(sensors);
    let mut battery = BatteryStats::default();
    battery.info = Arc::new(BatteryInfo {
        id: r"\\.\BATTERY\SECRET-ID".into(),
        name: "Contoso Battery".into(),
        serial: "SECRET-SERIAL".into(),
        manufacturer: "Contoso".into(),
        chemistry: "LION".into(),
        designed_capacity: Some(50_000),
        full_capacity: Some(45_000),
        ..Default::default()
    });
    battery.percent = 80.;
    snapshot.hardware.batteries = vec![battery];
    snapshot.hardware.topology = argus_core::network_topology::TopologySnapshot {
        ts: NOW - 500,
        ports: vec![Port {
            id: "secret-port-id".into(),
            kind: PortKind::Physical,
            name: "Ethernet".into(),
            mac: Some("02-00-5E-SECRET".into()),
            domain: NetworkDomain::External,
            rx_rate: Some(2048.),
            tx_rate: Some(1024.),
            link_speed: Some(1_000_000_000),
            online: true,
            interface_guid: Some("secret-guid".into()),
            ..Default::default()
        }],
        firewall: FirewallTotals {
            admitted_octets: Some(1 << 20),
            blocked_octets: Some(1 << 10),
            admitted_hits: Some(5),
            blocked_hits: Some(2),
            ..Default::default()
        },
        ..Default::default()
    };
    fake.snapshot = Some(Arc::new(snapshot));

    let hardware = ask(&fake, Query::Hardware).unwrap();
    assert_eq!(hardware["cpu"]["name"], "Contoso CPU");
    assert_eq!(hardware["cpu"]["l1KiB"], 512);
    assert_eq!(hardware["sensors"]["packageCelsius"], 55.);
    assert_eq!(hardware["batteries"][0]["name"], "Contoso Battery");
    assert_eq!(hardware["networkAdapters"][0]["name"], "Ethernet");

    let topology = ask(&fake, Query::NetworkTopology).unwrap();
    assert_eq!(topology["ports"][0]["name"], "Ethernet");
    assert_eq!(topology["physicalPorts"], 1);
    assert_eq!(topology["firewall"]["admittedEvents"], 5);
    assert_eq!(topology["firewall"]["blockedEvents"], 2);

    for answer in [&hardware, &topology] {
        let text = answer.to_string();
        for secret in [
            "SECRET-ID",
            "SECRET-SERIAL",
            "02-00-5E",
            "secret-port-id",
            "secret-guid",
        ] {
            assert!(!text.contains(secret), "answer names {secret}: {text}");
        }
    }
}

#[test]
fn device_manager_answers_filter_and_hide_instance_identifiers() {
    let mut fake = machine();
    let id = r"USB\VID_1234&PID_5678\SN-SECRET";
    let mut node = DeviceNode {
        id: id.into(),
        name: "Contoso USB Device".into(),
        description: "Contoso USB".into(),
        class_key: "USB".into(),
        manufacturer: "Contoso".into(),
        status: DeviceState::Problem,
        problem_code: 43,
        present: true,
        hardware_ids: vec![id.into()],
        ..Default::default()
    };
    node.driver = Some(DeviceDriver {
        version: "1.2.3".into(),
        date: "2026-01-02".into(),
        provider: "Contoso".into(),
        inf: "oem42.inf".into(),
        description: "Contoso driver".into(),
    });
    let mut details = DeviceDetails {
        id: id.into(),
        power: DevicePower {
            can_wake: Some(true),
            wake_armed: Some(false),
            ..Default::default()
        },
        events: vec![DeviceEvent {
            time: "2026-12-20T10:00:00".into(),
            level: "warning".into(),
            source: "Kernel-PnP".into(),
            event_id: 442,
            message: format!("Device {id} could not start"),
        }],
        ..Default::default()
    };
    details.resources.interrupts.push(17);
    fake.devices = Some(DeviceTree {
        devices: vec![
            node,
            DeviceNode {
                id: r"PCI\VEN_1234\SN-OTHER".into(),
                name: "Contoso Display".into(),
                class_key: "Display".into(),
                status: DeviceState::Started,
                present: true,
                ..Default::default()
            },
        ],
        ..Default::default()
    });
    fake.device_details = vec![(id.to_owned(), details)];

    let listed = ask(
        &fake,
        Query::Devices {
            class: Some("usb".into()),
            state: Some("problem".into()),
            name: Some("contoso".into()),
            include_hidden: false,
            details: true,
            limit: 50,
        },
    )
    .unwrap();
    assert_eq!(listed["matched"], 1);
    assert_eq!(listed["devices"][0]["name"], "Contoso USB Device");
    assert_eq!(listed["devices"][0]["driver"]["version"], "1.2.3");
    assert_eq!(listed["devices"][0]["resources"]["interrupts"][0], 17);
    assert_eq!(listed["devices"][0]["power"]["canWake"], true);
    assert!(
        listed["devices"][0]["events"][0]["message"]
            .as_str()
            .unwrap()
            .contains("<device>")
    );
    let text = listed.to_string();
    for secret in ["SN-SECRET", "SN-OTHER", "VID_1234", "USB\\VID"] {
        assert!(
            !text.contains(secret),
            "device answer names {secret}: {text}"
        );
    }
}

#[test]
fn installed_apps_and_cleanup_answers_omit_commands_and_report_sizes() {
    let mut fake = machine();
    fake.apps = Some(vec![
        InstalledApp {
            id: "HKLM|SECRET-KEY".into(),
            name: "Contoso Editor".into(),
            version: "2.0".into(),
            publisher: "Contoso".into(),
            size_bytes: 100 << 20,
            install_date: "2026-01-02".into(),
            hive: "hklm64".into(),
            machine_wide: true,
            uninstall_string: "msiexec /x SECRET".into(),
            quiet_uninstall_string: String::new(),
        },
        InstalledApp {
            name: "Other Tool".into(),
            version: "1.0".into(),
            publisher: "Fabrikam".into(),
            ..Default::default()
        },
    ]);
    fake.cleanup = Some(vec![CleanupCategory {
        id: "userTemp".into(),
        title_key: "hardware.cleanup.category.userTemp".into(),
        bytes: 5 << 20,
        item_count: 3,
        risk: CleanupRisk::Low,
        needs_admin: false,
    }]);

    let apps = ask(
        &fake,
        Query::InstalledApps {
            name: Some("contoso".into()),
            limit: 50,
        },
    )
    .unwrap();
    assert_eq!(apps["matched"], 1);
    assert_eq!(apps["apps"][0]["name"], "Contoso Editor");
    assert_eq!(apps["apps"][0]["sizeMiB"], 100.);
    let text = apps.to_string();
    for secret in ["SECRET", "msiexec", "HKLM|"] {
        assert!(!text.contains(secret), "apps answer names {secret}: {text}");
    }

    let cleanup = ask(&fake, Query::Cleanup).unwrap();
    assert_eq!(cleanup["totalItems"], 3);
    assert_eq!(cleanup["totalMiB"], 5.);
    assert_eq!(cleanup["categories"][0]["id"], "userTemp");
}

#[test]
fn driver_firewall_and_wireshark_answers_are_read_only_summaries() {
    let mut fake = machine();
    fake.driver_packages = Some(vec![DriverPackage {
        inf_name: "oem42.inf".into(),
        provider: "Contoso".into(),
        class: "Display".into(),
        version: "1.2.3".into(),
        date: "2026-01-02".into(),
        signer: "Contoso".into(),
        size_bytes: 2 << 20,
    }]);
    fake.firewall_products = Some(vec![FirewallProduct {
        id: "defender".into(),
        display_name: "Windows Defender Firewall".into(),
        installed: true,
        version: None,
        exe_path: Some(r"C:\SECRET\firewall.exe".into()),
        running: true,
        service_running: true,
        website: "https://SECRET.example".into(),
        builtin: true,
    }]);
    fake.wireshark = Some(WiresharkInstall {
        wireshark_exe: Some(format!(r"{HOME}\Wireshark\Wireshark.exe")),
        tshark_exe: None,
        version: Some("4.2.0".into()),
        source: "registry-uninstall".into(),
    });

    let drivers = ask(&fake, Query::DriverPackages).unwrap();
    assert_eq!(drivers["count"], 1);
    assert_eq!(drivers["packages"][0]["infName"], "oem42.inf");
    assert_eq!(drivers["packages"][0]["signed"], true);

    let products = ask(&fake, Query::FirewallProducts).unwrap();
    assert_eq!(products["products"][0]["id"], "defender");
    assert_eq!(products["products"][0]["running"], true);
    let text = products.to_string();
    for secret in ["SECRET", "firewall.exe", "https://"] {
        assert!(
            !text.contains(secret),
            "firewall answer names {secret}: {text}"
        );
    }

    let topology = ask(&fake, Query::NetworkTopology).unwrap();
    assert_eq!(topology["wireshark"]["installed"], true);
    assert_eq!(topology["wireshark"]["guiAvailable"], true);
    assert_eq!(topology["wireshark"]["version"], "4.2.0");
    assert_eq!(
        topology["wireshark"]["wiresharkExe"],
        r"%USERPROFILE%\Wireshark\Wireshark.exe"
    );
    assert!(!topology.to_string().contains("Contoso"));
}

fn sample(at: i64, cpu: f32) -> TaskResourceSample {
    TaskResourceSample {
        at,
        cpu_percent: Some(cpu),
        memory_bytes: Some(100 << 20),
        ..Default::default()
    }
}

#[test]
fn task_series_answers_thin_curves_and_include_processes_on_request() {
    let mut fake = machine();
    let mut view = TaskSeriesView::default();
    view.machine = (0..6).map(|i| sample(NOW + i * 1000, i as f32)).collect();
    view.tasks.insert(
        7,
        (0..4)
            .map(|i| sample(NOW + i * 1000, 10. + i as f32))
            .collect(),
    );
    view.tasks.insert(8, vec![sample(NOW, 1.)]);
    view.processes.insert(
        7,
        vec![TaskProcessSeries {
            pid: 42,
            create_time: NOW - 1000,
            samples: (0..4)
                .map(|i| sample(NOW + i * 1000, 5. + i as f32))
                .collect(),
        }],
    );
    fake.task_series = Some(view);

    let one = ask(
        &fake,
        Query::TaskSeries {
            task_id: Some(7),
            from: NOW,
            to: NOW + 10_000,
            points: 2,
            include_processes: true,
        },
    )
    .unwrap();
    assert_eq!(one["machine"].as_array().unwrap().len(), 2);
    assert_eq!(one["tasks"][0]["taskId"], 7);
    assert_eq!(one["tasks"][0]["samples"].as_array().unwrap().len(), 2);
    assert_eq!(one["processes"][0]["pid"], 42);
    assert_eq!(one["processes"][0]["samples"].as_array().unwrap().len(), 2);
    assert_eq!(one["processesIncluded"], true);

    let all = ask(
        &fake,
        Query::TaskSeries {
            task_id: None,
            from: NOW,
            to: NOW + 10_000,
            points: 4,
            include_processes: true,
        },
    )
    .unwrap();
    assert_eq!(all["machine"].as_array().unwrap().len(), 4);
    assert_eq!(all["tasks"].as_array().unwrap().len(), 2);
    assert!(all["processes"].as_array().unwrap().is_empty());
    assert_eq!(all["processesIncluded"], false);
}
