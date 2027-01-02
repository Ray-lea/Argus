use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use argus_core::{ProcessRow, Snapshot};

use super::process_rows::{Listed, compare_rows};
use super::{ProcessOptions, Row, identity, parent_predates};
use crate::gpu_usage::{self, GpuUsage};

fn index_by_pid<'a>(
    processes: &'a [ProcessRow],
    indices: impl Iterator<Item = u32>,
) -> HashMap<u32, (u32, &'a ProcessRow)> {
    let rank = |p: &ProcessRow| {
        (
            !p.create_time.is_known(),
            p.sequence_number.is_none(),
            p.sequence_number.unwrap_or(u64::MAX),
            p.create_time,
        )
    };
    let mut by_pid: HashMap<u32, (u32, &'a ProcessRow)> = HashMap::new();
    for idx in indices {
        let process = &processes[idx as usize];
        // If duplicate PIDs ever appear in one snapshot, prefer a known
        // birth time and the earlier process sequence/creation time.
        by_pid
            .entry(process.pid)
            .and_modify(|existing| {
                if rank(process) < rank(existing.1) {
                    *existing = (idx, process);
                }
            })
            .or_insert((idx, process));
    }
    by_pid
}

fn raw_parent_of<'a>(
    process: &ProcessRow,
    by_pid: &HashMap<u32, (u32, &'a ProcessRow)>,
) -> Option<(u32, &'a ProcessRow)> {
    (process.ppid != 0)
        .then(|| by_pid.get(&process.ppid).copied())
        .flatten()
        .filter(|&(_, parent)| parent.pid != process.pid && parent_predates(parent, process))
}

/// Builds a cycle-free `child_idx -> parent_idx` map over `visible_indices`.
/// Same-millisecond `parent_predates` allows 2+ node PPID cycles; breaking each
/// cycle at its smallest `(pid, idx)` guarantees every process remains reachable
/// from a root and makes tree construction strictly acyclic.
fn acyclic_parents(
    processes: &[ProcessRow],
    visible_indices: &[u32],
    by_pid: &HashMap<u32, (u32, &ProcessRow)>,
) -> HashMap<u32, u32> {
    let mut parent_of: HashMap<u32, u32> = HashMap::with_capacity(visible_indices.len());
    for &idx in visible_indices {
        if let Some((parent_idx, _)) = raw_parent_of(&processes[idx as usize], by_pid)
            && parent_idx != idx
        {
            parent_of.insert(idx, parent_idx);
        }
    }

    // 0 = unvisited, 1 = on current path, 2 = verified acyclic.
    let mut state: HashMap<u32, u8> = HashMap::with_capacity(visible_indices.len());
    let mut path: Vec<u32> = Vec::new();
    for &start in visible_indices {
        if state.get(&start).copied().unwrap_or(0) != 0 {
            continue;
        }
        path.clear();
        let mut cur = start;
        loop {
            match state.get(&cur).copied().unwrap_or(0) {
                2 => break,
                1 => {
                    if let Some(pos) = path.iter().position(|&node| node == cur) {
                        let cycle = &path[pos..];
                        if let Some(&root) = cycle
                            .iter()
                            .min_by_key(|&&idx| (processes[idx as usize].pid, idx))
                        {
                            parent_of.remove(&root);
                        }
                    }
                    break;
                }
                _ => {
                    state.insert(cur, 1);
                    path.push(cur);
                    let Some(&next) = parent_of.get(&cur) else {
                        break;
                    };
                    cur = next;
                }
            }
        }
        for &node in &path {
            state.insert(node, 2);
        }
    }
    parent_of
}

/// Only actual parents are expanded; leaves that later gain children stay folded.
pub fn tree_parents(processes: &[ProcessRow]) -> HashSet<String> {
    let visible: Vec<u32> = (0..processes.len() as u32).collect();
    let by_pid = index_by_pid(processes, visible.iter().copied());
    let parents = acyclic_parents(processes, &visible, &by_pid);
    parents
        .into_values()
        .map(|parent_idx| identity(&processes[parent_idx as usize]))
        .collect()
}

/// Ancestor identities of `target` in the acyclic process tree, closest parent
/// first, using the same PID resolution and cycle breaking as `tree_rows`.
pub fn tree_ancestors(processes: &[ProcessRow], target: &ProcessRow) -> Vec<String> {
    let visible: Vec<u32> = (0..processes.len() as u32).collect();
    let target_id = identity(target);
    let Some(mut cur) = processes
        .iter()
        .position(|p| p.pid == target.pid && identity(p) == target_id)
        .map(|idx| idx as u32)
    else {
        return Vec::new();
    };
    let by_pid = index_by_pid(processes, visible.iter().copied());
    let parent_of = acyclic_parents(processes, &visible, &by_pid);
    let mut ancestors = Vec::new();
    let mut visited = HashSet::from([cur]);
    while let Some(&parent_idx) = parent_of.get(&cur) {
        if !visited.insert(parent_idx) {
            break;
        }
        ancestors.push(identity(&processes[parent_idx as usize]));
        cur = parent_idx;
    }
    ancestors
}

/// The process tree: children under the process that started them, each level
/// sorted on its own. While searching, the ancestors of matches stay in place.
pub(super) fn tree_rows(
    snapshot: &Arc<Snapshot>,
    indices: &[u32],
    options: &ProcessOptions<'_>,
    query: &crate::search_filter::StructuredQuery,
    matches: &impl Fn(u32) -> bool,
    named: &impl Fn(u32, usize) -> Row,
    totals: bool,
) -> Listed {
    let processes = &snapshot.processes;
    let visible_indices: Vec<u32> = indices
        .iter()
        .copied()
        .filter(|&idx| super::shown_process(options, &processes[idx as usize]))
        .collect();
    let by_pid = index_by_pid(processes, visible_indices.iter().copied());
    // A parent must predate its child; otherwise the parent PID was reused.
    let parent_of = acyclic_parents(processes, &visible_indices, &by_pid);
    let mut children: HashMap<String, Vec<u32>> = HashMap::new();
    let mut roots = Vec::new();
    for &idx in &visible_indices {
        match parent_of.get(&idx) {
            Some(&parent_idx) => children
                .entry(identity(&processes[parent_idx as usize]))
                .or_default()
                .push(idx),
            None => roots.push(idx),
        }
    }
    let searching = !query.is_empty();
    let mut visible = HashSet::new();
    if searching {
        for &idx in &visible_indices {
            if !matches(idx) {
                continue;
            }
            let mut current = Some(idx);
            while let Some(cur_idx) = current {
                if !visible.insert(identity(&processes[cur_idx as usize])) {
                    break;
                }
                current = parent_of.get(&cur_idx).copied();
            }
        }
    }

    let make_level = |list: &[u32], depth: usize| -> Vec<Row> {
        let mut level: Vec<Row> = list
            .iter()
            .copied()
            .filter(|&idx| !searching || visible.contains(&identity(&processes[idx as usize])))
            .map(|idx| {
                let mut row = named(idx, depth);
                row.expandable = children.get(&row.key).is_some_and(|c| !c.is_empty());
                row.expanded = row.expandable
                    && (searching || options.open || options.tree_expanded.contains(&row.key));
                row
            })
            .collect();
        level.sort_by(|a, b| compare_rows(a, b, options.sort, options.descending));
        // Reverse so popping from the back yields rows in sorted order.
        level.reverse();
        level
    };

    // Iterative DFS prevents stack overflow on arbitrarily deep process chains.
    let mut seen = HashSet::with_capacity(visible_indices.len());
    let mut out = Vec::with_capacity(visible_indices.len());
    let mut stack: Vec<(Vec<Row>, usize)> = vec![(make_level(&roots, 0), 0)];
    while let Some((mut level, depth)) = stack.pop() {
        while let Some(row) = level.pop() {
            if !seen.insert(row.key.clone()) {
                continue;
            }
            let (key, expanded) = (row.key.clone(), row.expanded);
            out.push(row);
            if expanded && let Some(list) = children.get(&key) {
                if !level.is_empty() {
                    stack.push((level, depth));
                }
                stack.push((make_level(list, depth + 1), depth + 1));
                break;
            }
        }
    }

    // A user's heading adds up the whole tree, folded branches included;
    // while searching, the matches and the ancestors shown with them.
    let (members, gpu) = if totals {
        let shown: Vec<u32> = visible_indices
            .into_iter()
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
        rows: out,
        members,
        gpu,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::columns::ProcessColumn;
    use crate::model::{ProcessOptions, ProcessView, TypeGrouping, process_rows};
    use argus_core::ProcessBirthMs;

    fn proc_row(pid: u32, ppid: u32, create_time: i64, name: &str) -> ProcessRow {
        ProcessRow {
            pid,
            ppid,
            create_time: ProcessBirthMs(create_time),
            name: name.into(),
            ..ProcessRow::default()
        }
    }

    fn open_tree_rows(processes: Vec<ProcessRow>) -> Vec<Row> {
        let snapshot = Arc::new(Snapshot {
            processes,
            ..Snapshot::default()
        });
        let empty = HashSet::new();
        let hosted = HashMap::new();
        process_rows(
            &snapshot,
            ProcessOptions {
                mode: ProcessView::Tree,
                query: "",
                sort: ProcessColumn::Name,
                descending: false,
                expanded: &empty,
                search_folds: &empty,
                tree_expanded: &empty,
                sections: &empty,
                hosted: &hosted,
                visibility: None,
                featured: None,
                users: None,
                user_folds: &empty,
                type_grouping: TypeGrouping::Auto,
                open: true,
            },
        )
    }

    #[test]
    fn deep_process_tree_walks_iteratively_without_stack_overflow() {
        let depth = 650u32;
        let processes: Vec<ProcessRow> = (1..=depth)
            .map(|pid| proc_row(pid, pid - 1, i64::from(pid), "chain.exe"))
            .collect();
        let rows = open_tree_rows(processes);
        assert_eq!(rows.len(), depth as usize);
        assert_eq!(rows.first().unwrap().depth, 0);
        assert_eq!(rows.last().unwrap().depth, (depth - 1) as usize);
    }

    #[test]
    fn same_millisecond_ppid_cycle_breaks_deterministically_and_preserves_all_nodes() {
        let processes = vec![
            proc_row(200, 100, 42, "b.exe"),
            proc_row(100, 200, 42, "a.exe"),
            proc_row(300, 100, 43, "child.exe"),
        ];
        let rows = open_tree_rows(processes);
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0].pid(), Some(100));
        assert_eq!(rows[0].depth, 0);
        assert!(rows.iter().any(|r| r.pid() == Some(200) && r.depth == 1));
        assert!(rows.iter().any(|r| r.pid() == Some(300) && r.depth == 1));
        let b_row = rows.iter().find(|r| r.pid() == Some(200)).unwrap();
        assert!(!b_row.expandable);
    }

    #[test]
    fn tree_ancestors_expands_full_chain_and_stops_at_broken_cycle() {
        let root = proc_row(10, 0, 1, "root.exe");
        let mid = proc_row(20, 10, 2, "mid.exe");
        let leaf = proc_row(30, 20, 3, "leaf.exe");
        // Reused PID born after the child must not be treated as its parent.
        let younger_parent = proc_row(40, 0, 10, "reused.exe");
        let orphan = proc_row(50, 40, 5, "orphan.exe");
        let processes = vec![
            root.clone(),
            mid.clone(),
            leaf.clone(),
            younger_parent,
            orphan.clone(),
        ];

        assert_eq!(
            tree_ancestors(&processes, &leaf),
            vec![identity(&mid), identity(&root)]
        );
        assert!(tree_ancestors(&processes, &root).is_empty());
        assert!(tree_ancestors(&processes, &orphan).is_empty());

        let cyc_b = proc_row(200, 100, 42, "b.exe");
        let cyc_a = proc_row(100, 200, 42, "a.exe");
        let cyc_child = proc_row(300, 200, 43, "child.exe");
        let cyclic = vec![cyc_b.clone(), cyc_a.clone(), cyc_child.clone()];
        assert_eq!(
            tree_ancestors(&cyclic, &cyc_child),
            vec![identity(&cyc_b), identity(&cyc_a)]
        );
    }
}
