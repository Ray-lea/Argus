//! What a block is made of: the list row it stands for, and nothing else.

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use argus_core::ProcessRow;

use super::{Metric, tiles, tiles_filtered};

/// A distinct pid per process: row keys are worked out by pid, so sharing one
/// would make unrelated programs look like a single row.
fn process(name: &str, cpu: f32, private_ws: u64) -> ProcessRow {
    static NEXT: AtomicU32 = AtomicU32::new(100);
    ProcessRow {
        pid: NEXT.fetch_add(1, Ordering::Relaxed),
        name: Arc::from(name),
        path: Some(Arc::<str>::from(format!("C:\\Apps\\{name}"))),
        cpu,
        private_ws,
        ..ProcessRow::default()
    }
}

fn instance(mut p: ProcessRow, pid: u32, ppid: u32) -> ProcessRow {
    p.pid = pid;
    p.ppid = ppid;
    p
}

#[test]
fn no_processes_no_blocks() {
    assert!(tiles(&[], Metric::Cpu).is_empty());
}

#[test]
fn a_lone_process_is_one_block_named_without_the_extension() {
    let blocks = tiles(&[process("notepad.exe", 2.0, 40)], Metric::Cpu);
    assert_eq!(blocks.len(), 1);
    assert_eq!(blocks[0].title, "notepad");
    assert_eq!(blocks[0].members, 1);
    assert_eq!(blocks[0].value, 2.0);
}

#[test]
fn a_programs_own_tree_shares_one_block() {
    // Same executable, the child's parent still running: one row, one block.
    let parent = instance(process("brave.exe", 1.0, 100), 10, 4);
    let child = instance(process("brave.exe", 2.0, 300), 11, 10);

    let blocks = tiles(&[parent, child], Metric::Cpu);
    assert_eq!(blocks.len(), 1);
    assert_eq!(blocks[0].members, 2);
    assert_eq!(blocks[0].value, 3.0);
}

#[test]
fn instances_started_apart_are_separate_blocks() {
    // Neither is the other's parent: two instances started apart, two rows.
    let first = instance(process("brave.exe", 1.0, 100), 10, 4);
    let second = instance(process("brave.exe", 2.0, 300), 11, 4);

    let blocks = tiles(&[first, second], Metric::Cpu);
    assert_eq!(blocks.len(), 2);
}

#[test]
fn blocks_run_from_the_heaviest_down() {
    let list = [
        process("small.exe", 1.0, 10),
        process("big.exe", 9.0, 90),
        process("middle.exe", 5.0, 50),
    ];
    let blocks = tiles(&list, Metric::Cpu);
    let titles: Vec<&str> = blocks.iter().map(|b| b.title.as_str()).collect();
    assert_eq!(titles, ["big", "middle", "small"]);
}

#[test]
fn a_block_is_titled_after_its_heaviest_member() {
    let mut light = instance(process("a.exe", 1.0, 10), 20, 4);
    let mut heavy = instance(process("a.exe", 8.0, 10), 21, 20);
    light.description = Some(Arc::from("Light"));
    heavy.description = Some(Arc::from("Heavy"));

    let blocks = tiles(&[light, heavy], Metric::Cpu);
    assert_eq!(blocks.len(), 1);
    assert_eq!(blocks[0].members, 2);
    // The block keeps the name of the program, not of one process.
    assert_eq!(blocks[0].title, "a");
}

#[test]
fn zero_and_nan_weigh_nothing() {
    let list = [
        process("idle.exe", 0.0, 0),
        process("broken.exe", f32::NAN, 0),
        process("real.exe", 1.0, 10),
    ];
    let blocks = tiles(&list, Metric::Cpu);
    assert_eq!(blocks.len(), 1);
    assert_eq!(blocks[0].title, "real");
}

#[test]
fn memory_weighs_the_private_working_set() {
    let list = [process("a.exe", 9.0, 1_000), process("b.exe", 1.0, 5_000)];
    let blocks = tiles(&list, Metric::Memory);
    assert_eq!(blocks[0].title, "b");
    assert_eq!(blocks[0].value, 5_000.0);
}

#[test]
fn a_search_does_not_turn_a_group_into_a_singleton() {
    // A two-process group matched by one member: the list still uses the
    // group key (it counts before search), so the block must too.
    let parent = instance(process("brave.exe", 1.0, 100), 10, 4);
    let child = instance(process("brave.exe", 2.0, 300), 11, 10);
    let all = tiles(&[parent.clone(), child.clone()], Metric::Cpu);
    let group_key = all[0].row_key.clone();
    let matched = tiles_filtered(
        &[parent, child],
        Metric::Cpu,
        |_| true,
        |p| p.pid == 11,
        None,
    );
    assert_eq!(matched.len(), 1);
    assert_eq!(matched[0].row_key, group_key);
}

#[test]
fn a_hidden_member_does_not_count_as_a_group_member() {
    // Hiding the child leaves the parent alone: the list makes it a singleton
    // row keyed by its identity, and the block must use the same key.
    let parent = instance(process("brave.exe", 1.0, 100), 10, 4);
    let child = instance(process("brave.exe", 2.0, 300), 11, 10);
    let blocks = tiles_filtered(
        &[parent.clone(), child],
        Metric::Cpu,
        |p| p.pid != 11,
        |_| true,
        None,
    );
    assert_eq!(blocks.len(), 1);
    assert_eq!(blocks[0].row_key, crate::model::identity(&parent));
}

#[test]
fn search_keeps_only_the_matching_blocks() {
    let list = [process("alpha.exe", 2.0, 20), process("beta.exe", 3.0, 30)];
    let blocks = tiles_filtered(
        &list,
        Metric::Cpu,
        |_| true,
        |p| p.name.contains("alpha"),
        None,
    );
    assert_eq!(blocks.len(), 1);
    assert_eq!(blocks[0].title, "alpha");
}

#[test]
fn a_block_remembers_its_row() {
    let p = instance(process("app.exe", 1.0, 10), 42, 4);
    let blocks = tiles(std::slice::from_ref(&p), Metric::Cpu);
    // A lone process is its own instance row, the same key the list labels it with.
    assert_eq!(blocks[0].row_key, crate::model::identity(&p));
    assert_eq!(blocks[0].instance_key, crate::model::identity(&p));
}

#[test]
fn grouping_by_user_gives_each_users_app_its_own_block() {
    // Group processes by user on: an app shared by two users is one row per
    // user, and each block must stand for one of those rows.
    let session = |id, user: &str, current| argus_core::sessions::LogonSession {
        id,
        user: user.into(),
        domain: "PC".into(),
        current,
        disconnected: false,
    };
    let users =
        crate::model::UserGroups::new(&[session(1, "alice", true), session(2, "bob", false)]);
    // Alice's two are a parent-and-child pair (one app group); Bob's is
    // another instance of the same executable, started on its own.
    let mut a1 = instance(process("app.exe", 1.0, 100), 10, 4);
    a1.session_id = 1;
    let mut a2 = instance(process("app.exe", 2.0, 50), 11, 10);
    a2.session_id = 1;
    let mut b1 = instance(process("app.exe", 3.0, 70), 12, 4);
    b1.session_id = 2;
    let list = [a1, a2, b1];
    let blocks = tiles_filtered(&list, Metric::Cpu, |_| true, |_| true, Some(&users));
    assert_eq!(blocks.len(), 2);
    let keys = crate::model::AppKeys::of(&list);
    // Alice's two processes are one group row, scoped to her.
    let alice = blocks
        .iter()
        .find(|b| b.members == 2)
        .expect("alice's group");
    assert_eq!(
        alice.row_key,
        crate::model::scoped_key(keys.get(0), "user:pc\\alice")
    );
    assert_eq!(alice.key, alice.row_key);
    // Bob's one process is a singleton row, keyed by its own identity.
    let bob = blocks.iter().find(|b| b.members == 1).expect("bob's block");
    assert_eq!(bob.row_key, crate::model::identity(&list[2]));
}

#[test]
fn two_users_sharing_an_app_key_get_a_block_each() {
    // A packaged app's key is shared by every user: Alice and Bob each
    // run two processes of the same app_id, so AppKeys gives all four the
    // same key. Grouped by user, the list has one row per user, and the
    // blocks must follow.
    let session = |id, user: &str, current| argus_core::sessions::LogonSession {
        id,
        user: user.into(),
        domain: "PC".into(),
        current,
        disconnected: false,
    };
    let users =
        crate::model::UserGroups::new(&[session(1, "alice", true), session(2, "bob", false)]);
    let mut list = Vec::new();
    for (pid, session_id, cpu) in [(10, 1, 1.0), (11, 1, 2.0), (12, 2, 3.0), (13, 2, 4.0)] {
        let mut p = process("app.exe", cpu, 100);
        p.pid = pid;
        p.app_id = Some("Contoso.App".into());
        p.session_id = session_id;
        list.push(p);
    }
    // Before grouping by user, all four are one app: one block.
    assert_eq!(tiles(&list, Metric::Cpu).len(), 1);
    let blocks = tiles_filtered(&list, Metric::Cpu, |_| true, |_| true, Some(&users));
    assert_eq!(blocks.len(), 2);
    let keys: Vec<String> = blocks.iter().map(|b| b.row_key.clone()).collect();
    assert!(keys.contains(&crate::model::scoped_key(
        "g:app:contoso.app",
        "user:pc\\alice"
    )));
    assert!(keys.contains(&crate::model::scoped_key(
        "g:app:contoso.app",
        "user:pc\\bob"
    )));
    assert!(blocks.iter().all(|b| b.members == 2));
}
