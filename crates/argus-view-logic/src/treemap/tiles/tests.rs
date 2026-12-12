//! What the treemap puts together, and what it keeps apart.

use std::sync::Arc;

use argus_core::ProcessRow;

use super::{Kind, Metric, Module, tile_key, tiles};

fn process(name: &str, path: &str, cpu: f32, private_ws: u64) -> ProcessRow {
    ProcessRow {
        name: Arc::from(name),
        path: Some(Arc::from(path)),
        cpu,
        private_ws,
        ..ProcessRow::default()
    }
}

#[test]
fn no_processes_no_blocks() {
    assert!(tiles(&[], Metric::Cpu).is_empty());
}

#[test]
fn services_share_one_windows_block() {
    let list = [
        process(
            "svchost.exe",
            "C:\\Windows\\System32\\svchost.exe",
            3.0,
            100,
        ),
        process("dllhost.exe", "C:\\Windows\\System32\\dllhost.exe", 1.0, 50),
        process(
            "RuntimeBroker.exe",
            "C:\\Windows\\System32\\RuntimeBroker.exe",
            0.5,
            20,
        ),
    ];

    let blocks = tiles(&list, Metric::Cpu);
    assert_eq!(blocks.len(), 1);
    assert_eq!(blocks[0].key, "sys:windows");
    assert_eq!(blocks[0].kind, Kind::Windows);
    assert_eq!(blocks[0].members, 3);
    assert!((blocks[0].value - 4.5).abs() < 1e-9);
}

#[test]
fn a_named_module_outranks_the_windows_block() {
    // lsass is a system process, but Security says more than "Windows" does.
    let list = [
        process("lsass.exe", "C:\\Windows\\System32\\lsass.exe", 0.2, 10),
        process(
            "MsMpEng.exe",
            "C:\\ProgramData\\Microsoft\\Windows Defender\\MsMpEng.exe",
            9.0,
            300,
        ),
        process("svchost.exe", "C:\\Windows\\System32\\svchost.exe", 1.0, 40),
    ];

    let blocks = tiles(&list, Metric::Cpu);
    let security = blocks
        .iter()
        .find(|b| b.kind == Kind::Module(Module::Security))
        .expect("security block");
    assert_eq!(security.key, "module:security");
    assert_eq!(security.members, 2);
    assert!(blocks.iter().any(|b| b.key == "sys:windows"));
}

#[test]
fn wsl_processes_share_a_block() {
    let list = [
        process("vmmemWSL", "", 5.0, 2000),
        process("wslhost.exe", "C:\\Windows\\System32\\wslhost.exe", 0.1, 5),
    ];

    let blocks = tiles(&list, Metric::Memory);
    assert_eq!(blocks.len(), 1);
    assert_eq!(blocks[0].key, "module:wsl");
    assert_eq!(blocks[0].members, 2);
    assert!((blocks[0].value - 2005.0).abs() < 1e-9);
}

#[test]
fn a_programs_helpers_join_its_block() {
    // Code.exe and its tunnel are separate executables in one directory.
    let list = [
        process(
            "Code.exe",
            "C:\\Users\\u\\AppData\\Local\\Programs\\Microsoft VS Code\\Code.exe",
            4.0,
            800,
        ),
        process(
            "code-tunnel.exe",
            "C:\\Users\\u\\AppData\\Local\\Programs\\Microsoft VS Code\\code-tunnel.exe",
            0.1,
            20,
        ),
    ];

    let blocks = tiles(&list, Metric::Cpu);
    assert_eq!(blocks.len(), 1);
    assert_eq!(blocks[0].members, 2);
    assert_eq!(blocks[0].title, "Code");
}

#[test]
fn programs_in_different_directories_stay_apart() {
    let list = [
        process("a.exe", "C:\\Apps\\One\\a.exe", 1.0, 10),
        process("a.exe", "C:\\Apps\\Two\\a.exe", 2.0, 20),
    ];

    let blocks = tiles(&list, Metric::Cpu);
    assert_eq!(
        blocks.len(),
        2,
        "the same image name in two places is two apps"
    );
}

#[test]
fn the_shell_is_the_users_not_windows() {
    let list = [process(
        "explorer.exe",
        "C:\\Windows\\explorer.exe",
        1.0,
        90,
    )];

    let blocks = tiles(&list, Metric::Cpu);
    assert_ne!(blocks[0].key, "sys:windows");
}

#[test]
fn a_process_without_a_path_still_gets_a_block() {
    let list = [ProcessRow {
        name: Arc::from("protected.exe"),
        cpu: 2.0,
        ..ProcessRow::default()
    }];

    let blocks = tiles(&list, Metric::Cpu);
    assert_eq!(blocks.len(), 1);
    assert!(
        blocks[0].key.starts_with("g:"),
        "falls back to the list's key"
    );
}

#[test]
fn idle_processes_take_no_space() {
    let list = [
        process("busy.exe", "C:\\Apps\\Busy\\busy.exe", 5.0, 100),
        process("idle.exe", "C:\\Apps\\Idle\\idle.exe", 0.0, 0),
    ];

    let blocks = tiles(&list, Metric::Cpu);
    assert_eq!(blocks.len(), 1);
}

#[test]
fn the_heaviest_process_names_the_block() {
    let list = [
        process("helper.exe", "C:\\Apps\\Thing\\helper.exe", 0.1, 10),
        process("Thing.exe", "C:\\Apps\\Thing\\Thing.exe", 9.0, 900),
    ];

    let blocks = tiles(&list, Metric::Cpu);
    assert_eq!(blocks[0].title, "Thing");
}

#[test]
fn blocks_come_back_heaviest_first() {
    let list = [
        process("small.exe", "C:\\Apps\\Small\\small.exe", 1.0, 10),
        process("big.exe", "C:\\Apps\\Big\\big.exe", 9.0, 90),
    ];

    let blocks = tiles(&list, Metric::Cpu);
    assert_eq!(blocks[0].key, "dir:c:\\apps\\big");
    assert_eq!(blocks[1].key, "dir:c:\\apps\\small");
}

#[test]
fn memory_weighs_private_working_set() {
    let list = [process("a.exe", "C:\\Apps\\A\\a.exe", 0.0, 4096)];
    assert!((tiles(&list, Metric::Memory)[0].value - 4096.0).abs() < 1e-9);
}

#[test]
fn a_key_is_stable_for_the_same_process() {
    let p = process("a.exe", "C:\\Apps\\A\\a.exe", 1.0, 10);
    let list = [p];
    let keys = crate::model::AppKeys::of(&list);
    assert_eq!(tile_key(&list[0], &keys, 0), tile_key(&list[0], &keys, 0));
}
