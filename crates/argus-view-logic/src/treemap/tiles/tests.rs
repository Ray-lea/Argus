//! The blocks add up to the machine, and each program's block is its row.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use argus_core::sessions::LogonSession;
use argus_core::{ProcessBirthMs, ProcessRow, Snapshot, SystemStats};

use super::{Block, Metric, Share, blocks};
use crate::columns::ProcessColumn;
use crate::model::{
    ProcessOptions, Row, TypeGrouping, UserGroups, identity, process_rows, scoped_key,
};
use crate::views::ProcessView;

fn process(pid: u32, ppid: u32, name: &str, cpu: f32, private_ws: u64) -> ProcessRow {
    ProcessRow {
        pid,
        ppid,
        create_time: ProcessBirthMs(i64::from(pid)),
        name: name.into(),
        path: Some(format!("C:\\Apps\\{name}").into()),
        cpu,
        private_ws,
        ..Default::default()
    }
}

/// A machine with 1000 bytes of memory, 400 of them available.
fn snapshot(processes: Vec<ProcessRow>) -> Arc<Snapshot> {
    Arc::new(Snapshot {
        processes,
        system: SystemStats {
            mem_total: 1000,
            mem_available: 400,
            ..Default::default()
        },
        ..Default::default()
    })
}

#[derive(Default)]
struct View<'a> {
    query: &'a str,
    hide_system: bool,
    users: Option<&'a UserGroups>,
    folded: &'a [&'a str],
}

fn listed(snapshot: &Arc<Snapshot>, mode: ProcessView, view: &View<'_>) -> Vec<Row> {
    let none = HashSet::new();
    let folded: HashSet<String> = view.folded.iter().map(|id| (*id).to_owned()).collect();
    let rules = crate::visibility::Rules::default();
    process_rows(
        snapshot,
        ProcessOptions {
            mode,
            query: view.query,
            sort: ProcessColumn::Name,
            descending: false,
            expanded: &none,
            search_folds: &none,
            tree_expanded: &none,
            sections: &folded,
            hosted: &HashMap::new(),
            visibility: view.hide_system.then_some(&rules),
            featured: None,
            users: view.users,
            user_folds: &folded,
            type_grouping: TypeGrouping::Auto,
            open: false,
        },
    )
}

/// The program blocks as row keys with their weights, and the neutral ones.
fn drawn(
    snapshot: &Arc<Snapshot>,
    metric: Metric,
    view: &View<'_>,
) -> (Vec<(String, f64)>, Vec<Block>) {
    let rows = listed(snapshot, ProcessView::Treemap, view);
    let (programs, neutral): (Vec<Block>, Vec<Block>) = blocks(&rows, snapshot, metric)
        .into_iter()
        .partition(|block| matches!(block.share, Share::Program(_)));
    let programs = programs
        .into_iter()
        .map(|block| match block.share {
            Share::Program(index) => (rows[index].key.clone(), block.weight),
            _ => unreachable!(),
        })
        .collect();
    (programs, neutral)
}

fn weight(blocks: &[Block], share: Share) -> Option<f64> {
    blocks
        .iter()
        .find(|block| block.share == share)
        .map(|block| block.weight)
}

fn sum(programs: &[(String, f64)], neutral: &[Block]) -> f64 {
    programs.iter().map(|program| program.1).sum::<f64>()
        + neutral.iter().map(|block| block.weight).sum::<f64>()
}

fn session(id: u32, user: &str) -> LogonSession {
    LogonSession {
        id,
        user: user.into(),
        domain: "PC".into(),
        current: id == 1,
        disconnected: false,
    }
}

#[test]
fn an_idle_machine_is_one_idle_block() {
    let (programs, neutral) = drawn(&snapshot(vec![]), Metric::Cpu, &View::default());
    assert!(programs.is_empty());
    assert_eq!(weight(&neutral, Share::Idle), Some(100.));
    assert_eq!(neutral.len(), 1);
}

#[test]
fn programs_run_from_the_heaviest_down_and_areas_add_up() {
    let machine = snapshot(vec![
        process(10, 4, "editor.exe", 1., 100),
        process(11, 10, "helper.exe", 9., 50),
        process(12, 4, "player.exe", 5., 200),
        process(13, 4, "asleep.exe", 0., 0),
    ]);
    let (programs, neutral) = drawn(&machine, Metric::Cpu, &View::default());
    // A helper goes with the program that started it.
    assert_eq!(programs.iter().map(|p| p.1).collect::<Vec<_>>(), [10., 5.]);
    assert_eq!(sum(&programs, &neutral), 100.);

    let (programs, neutral) = drawn(&machine, Metric::Memory, &View::default());
    assert_eq!(
        programs.iter().map(|p| p.1).collect::<Vec<_>>(),
        [200., 150.]
    );
    assert_eq!(weight(&neutral, Share::Unattributed), Some(250.));
    assert_eq!(weight(&neutral, Share::Idle), Some(400.));
    assert_eq!(sum(&programs, &neutral), 1000.);
}

#[test]
fn each_block_is_a_row_of_the_apps_view() {
    let sessions = [session(1, "alice"), session(2, "bob")];
    let users = UserGroups::new(&sessions);
    let packaged = |pid, session_id| ProcessRow {
        app_id: Some("Contoso.App".into()),
        session_id,
        ..process(pid, 4, "app.exe", 5., 50)
    };
    let machine = snapshot(vec![
        packaged(10, 1),
        packaged(11, 1),
        packaged(12, 2),
        packaged(13, 2),
        process(20, 4, "tool.exe", 2., 20),
    ]);
    for view in [
        View::default(),
        View {
            users: Some(&users),
            ..Default::default()
        },
        View {
            query: "app",
            ..Default::default()
        },
    ] {
        let mut keys: Vec<String> = drawn(&machine, Metric::Cpu, &view)
            .0
            .into_iter()
            .map(|program| program.0)
            .collect();
        let mut rows: Vec<String> = listed(&machine, ProcessView::Apps, &view)
            .into_iter()
            .filter(|row| row.section.is_none() && row.depth == 0)
            .map(|row| row.key)
            .collect();
        keys.sort();
        rows.sort();
        assert_eq!(keys, rows);
    }
    // A packaged app two users run is a block for each of them.
    let view = View {
        users: Some(&users),
        ..Default::default()
    };
    let (programs, _) = drawn(&machine, Metric::Cpu, &view);
    for user in ["user:pc\\alice", "user:pc\\bob"] {
        let key = scoped_key("g:app:contoso.app", user);
        assert!(programs.contains(&(key, 10.)));
    }
}

#[test]
fn a_search_leaves_the_rest_in_a_block_of_its_own() {
    let machine = snapshot(vec![
        process(10, 4, "editor.exe", 10., 100),
        process(11, 10, "helper.exe", 5., 50),
        process(12, 4, "player.exe", 25., 200),
    ]);
    // Found by its helper, the editor keeps its row's key and total.
    let view = View {
        query: "helper",
        ..Default::default()
    };
    let (all, _) = drawn(&machine, Metric::Cpu, &View::default());
    let (programs, neutral) = drawn(&machine, Metric::Cpu, &view);
    assert_eq!(programs, [all[1].clone()]);
    assert_eq!(programs[0].1, 15.);
    assert_eq!(weight(&neutral, Share::Filtered), Some(25.));
    assert_eq!(weight(&neutral, Share::Idle), Some(60.));
}

#[test]
fn hidden_processes_are_filtered_not_idle() {
    let system = ProcessRow {
        windows_process: true,
        ..process(11, 10, "helper.exe", 5., 50)
    };
    let machine = snapshot(vec![process(10, 4, "editor.exe", 10., 100), system]);
    let view = View {
        hide_system: true,
        ..Default::default()
    };
    let (programs, neutral) = drawn(&machine, Metric::Cpu, &view);
    // The only member left stands for itself, as in the list.
    assert_eq!(programs, [(identity(&machine.processes[0]), 10.)]);
    assert_eq!(weight(&neutral, Share::Filtered), Some(5.));
    assert_eq!(weight(&neutral, Share::Idle), Some(85.));
}

#[test]
fn folded_headings_take_nothing_off_the_map() {
    let sessions = [session(1, "alice"), session(2, "bob")];
    let users = UserGroups::new(&sessions);
    let of = |pid, session_id| ProcessRow {
        session_id,
        ..process(pid, 4, "app.exe", 5., 50)
    };
    let machine = snapshot(vec![of(10, 1), of(12, 2)]);
    let view = View {
        users: Some(&users),
        folded: &["user:pc\\alice", "background", "apps", "windows"],
        ..Default::default()
    };
    let (programs, neutral) = drawn(&machine, Metric::Cpu, &view);
    assert_eq!(programs.len(), 2);
    assert_eq!(weight(&neutral, Share::Filtered), None);
}

#[test]
fn shares_beyond_the_machine_shrink_alike() {
    let machine = snapshot(vec![
        process(10, 4, "a.exe", 90., 900),
        process(11, 4, "b.exe", 60., 300),
    ]);
    let (programs, neutral) = drawn(&machine, Metric::Cpu, &View::default());
    assert_eq!(
        programs.iter().map(|p| p.1.round()).collect::<Vec<_>>(),
        [60., 40.]
    );
    assert!(neutral.is_empty());
    let (programs, neutral) = drawn(&machine, Metric::Memory, &View::default());
    assert_eq!(
        programs.iter().map(|p| p.1.round()).collect::<Vec<_>>(),
        [450., 150.]
    );
    assert_eq!(weight(&neutral, Share::Unattributed), None);
    assert_eq!(weight(&neutral, Share::Idle), Some(400.));
}

#[test]
fn light_blocks_are_gathered_and_unreadable_ones_weigh_nothing() {
    let machine = snapshot(vec![
        process(10, 4, "heavy.exe", 50., 0),
        process(11, 4, "light.exe", 0.1, 0),
        process(12, 4, "lighter.exe", 0.05, 0),
        process(13, 4, "broken.exe", f32::NAN, 0),
    ]);
    let (programs, neutral) = drawn(&machine, Metric::Cpu, &View::default());
    assert_eq!(programs.len(), 1);
    let gathered = weight(&neutral, Share::Other(2)).unwrap();
    assert!((gathered - 0.15).abs() < 1e-6);
    assert!((sum(&programs, &neutral) - 100.).abs() < 1e-6);
}
