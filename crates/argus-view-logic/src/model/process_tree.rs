use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use argus_core::{ProcessRow, Snapshot};

use super::process_rows::{Listed, compare_rows};
use super::{ProcessOptions, Row, identity, parent_predates};
use crate::columns::ProcessColumn;
use crate::gpu_usage::{self, GpuUsage};

fn parent_of<'a>(
    process: &ProcessRow,
    by_pid: &HashMap<u32, (u32, &'a ProcessRow)>,
) -> Option<(u32, &'a ProcessRow)> {
    (process.ppid != 0)
        .then(|| by_pid.get(&process.ppid).copied())
        .flatten()
        .filter(|&(_, parent)| parent.pid != process.pid && parent_predates(parent, process))
}

/// Only actual parents are expanded; leaves that later gain children stay folded.
pub fn tree_parents(processes: &[ProcessRow]) -> HashSet<String> {
    let by_pid: HashMap<u32, (u32, &ProcessRow)> = processes
        .iter()
        .enumerate()
        .map(|(idx, process)| (process.pid, (idx as u32, process)))
        .collect();
    processes
        .iter()
        .filter_map(|process| parent_of(process, &by_pid))
        .map(|(_, parent)| identity(parent))
        .collect()
}

/// The process tree: children under the process that started them, each level
/// sorted on its own. While searching, the ancestors of matches stay in place.
pub(super) fn tree_rows(
    snapshot: &Arc<Snapshot>,
    indices: &[u32],
    options: &ProcessOptions<'_>,
    query: &str,
    matches: &impl Fn(&ProcessRow) -> bool,
    named: &impl Fn(u32, usize) -> Row,
    totals: bool,
) -> Listed {
    let processes = &snapshot.processes;
    let visible_process = |idx: u32| {
        options
            .visibility
            .is_none_or(|rules| !rules.hides_process(&processes[idx as usize]))
    };
    let by_pid: HashMap<u32, (u32, &ProcessRow)> = indices
        .iter()
        .copied()
        .filter(|&idx| visible_process(idx))
        .map(|idx| (processes[idx as usize].pid, (idx, &processes[idx as usize])))
        .collect();
    // A parent must predate its child; otherwise the parent PID was reused.
    let mut children: HashMap<String, Vec<u32>> = HashMap::new();
    let mut roots = Vec::new();
    for &idx in indices {
        if !visible_process(idx) {
            continue;
        }
        let p = &processes[idx as usize];
        match parent_of(p, &by_pid) {
            Some((_, parent)) => children.entry(identity(parent)).or_default().push(idx),
            None => roots.push(idx),
        }
    }
    let searching = !query.is_empty();
    let mut visible = HashSet::new();
    if searching {
        for &idx in indices {
            if !visible_process(idx) || !matches(&processes[idx as usize]) {
                continue;
            }
            let mut current = Some(&processes[idx as usize]);
            while let Some(p) = current {
                if !visible.insert(identity(p)) {
                    break;
                }
                current = parent_of(p, &by_pid).map(|(_, parent)| parent);
            }
        }
    }
    struct Walk<'a, F> {
        processes: &'a [ProcessRow],
        children: &'a HashMap<String, Vec<u32>>,
        visible: &'a HashSet<String>,
        searching: bool,
        open: bool,
        expanded: &'a HashSet<String>,
        named: &'a F,
        sort: ProcessColumn,
        descending: bool,
        seen: HashSet<String>,
        out: Vec<Row>,
    }
    impl<F: Fn(u32, usize) -> Row> Walk<'_, F> {
        fn level(&mut self, list: &[u32], depth: usize) {
            let mut level: Vec<Row> = list
                .iter()
                .copied()
                .filter(|&idx| {
                    !self.searching
                        || self
                            .visible
                            .contains(&identity(&self.processes[idx as usize]))
                })
                .map(|idx| {
                    let mut row = (self.named)(idx, depth);
                    row.expandable = self.children.get(&row.key).is_some_and(|c| !c.is_empty());
                    row.expanded = row.expandable
                        && (self.searching || self.open || self.expanded.contains(&row.key));
                    row
                })
                .collect();
            level.sort_by(|a, b| compare_rows(a, b, self.sort, self.descending));
            for row in level {
                if !self.seen.insert(row.key.clone()) {
                    continue;
                }
                let (key, expanded) = (row.key.clone(), row.expanded);
                self.out.push(row);
                if expanded && let Some(list) = self.children.get(&key) {
                    self.level(list, depth + 1);
                }
            }
        }
    }
    let mut walk = Walk {
        processes,
        children: &children,
        visible: &visible,
        searching,
        open: options.open,
        expanded: options.tree_expanded,
        named,
        sort: options.sort,
        descending: options.descending,
        seen: HashSet::new(),
        out: Vec::new(),
    };
    walk.level(&roots, 0);
    // A user's heading adds up the whole tree, folded branches included;
    // while searching, the matches and the ancestors shown with them.
    let (members, gpu) = if totals {
        let shown: Vec<u32> = indices
            .iter()
            .copied()
            .filter(|&idx| visible_process(idx))
            .filter(|&idx| !searching || visible.contains(&identity(&processes[idx as usize])))
            .collect();
        let gpu = gpu_usage::aggregate(
            shown
                .iter()
                .map(|&idx| GpuUsage::of_process(&processes[idx as usize])),
        );
        (shown, gpu)
    } else {
        Default::default()
    };
    Listed {
        rows: walk.out,
        members,
        gpu,
    }
}
