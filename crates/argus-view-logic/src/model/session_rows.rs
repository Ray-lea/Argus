//! The Users page keeps each signed-in session separate, even for the same account.
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use argus_core::Snapshot;
use argus_core::sessions::LogonSession;

use super::{GroupKind, Row, RowKind, contains_folded, pid_starts_with, process_rows};
use crate::{collation, columns::ProcessColumn, gpu_usage, search_fold};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SessionSort {
    User,
    Station,
    Id,
    State,
    Cpu,
    Memory,
    Disk,
    Network,
    Gpu,
}

impl SessionSort {
    pub const ALL: [Self; 9] = [
        Self::User,
        Self::Station,
        Self::Id,
        Self::State,
        Self::Cpu,
        Self::Memory,
        Self::Disk,
        Self::Network,
        Self::Gpu,
    ];

    pub const fn field(self) -> &'static str {
        match self {
            Self::User => "name",
            Self::Station => "station",
            Self::Id => "sessionId",
            Self::State => "state",
            Self::Cpu => "cpu",
            Self::Memory => "mem",
            Self::Disk => "disk",
            Self::Network => "net",
            Self::Gpu => "gpu",
        }
    }

    pub fn of_field(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|column| column.field() == key)
    }

    pub fn descending_first(self) -> bool {
        !matches!(self, Self::User | Self::Station | Self::Id | Self::State)
    }

    fn compare(self, a: &Row, b: &Row, descending: bool) -> Ordering {
        let direct = |order: Ordering| if descending { order.reverse() } else { order };
        if self == Self::Disk {
            return match (a.disk_rate(), b.disk_rate()) {
                (Some(a), Some(b)) => direct(a.total_cmp(&b)),
                (None, Some(_)) => Ordering::Greater,
                (Some(_), None) => Ordering::Less,
                (None, None) => Ordering::Equal,
            }
            .then_with(|| a.sort_name.cmp(&b.sort_name));
        }
        let metric = match self {
            Self::Cpu => Some(ProcessColumn::Cpu),
            Self::Memory => Some(ProcessColumn::Mem),
            Self::Network => Some(ProcessColumn::Net),
            Self::Gpu => Some(ProcessColumn::Gpu),
            _ => None,
        };
        if let Some(column) = metric {
            return process_rows::compare_rows(a, b, column, descending);
        }
        let (Some(left), Some(right)) = (a.session(), b.session()) else {
            return process_rows::compare_rows(
                a,
                b,
                ProcessColumn::Name,
                self == Self::User && descending,
            );
        };
        direct(match self {
            Self::Id => left.id.cmp(&right.id),
            Self::Station => collation::compare(&left.session_name, &right.session_name),
            Self::State => {
                (left.disconnected, !left.current).cmp(&(right.disconnected, !right.current))
            }
            _ => a.sort_name.cmp(&b.sort_name),
        })
        .then_with(|| left.id.cmp(&right.id))
    }
}

impl Row {
    pub fn session(&self) -> Option<&LogonSession> {
        match &self.kind {
            RowKind::ProcessGroup {
                snapshot,
                group: GroupKind::Session { index },
                ..
            } => snapshot.sessions.get(*index),
            _ => None,
        }
    }

    pub fn disk_rate(&self) -> Option<f64> {
        Some(self.metric(ProcessColumn::DiskRead)? + self.metric(ProcessColumn::DiskWrite)?)
    }
}

pub fn session_rows(
    snapshot: &Arc<Snapshot>,
    opened: &HashSet<String>,
    query: &str,
    (sort, descending): (SessionSort, bool),
) -> Vec<Row> {
    let query = search_fold::fold(query.trim());
    let searching = !query.is_empty();
    let mut members: HashMap<u32, Vec<u32>> = HashMap::new();
    for (index, process) in snapshot.processes.iter().enumerate() {
        if process.session_id != 0 {
            members
                .entry(process.session_id)
                .or_default()
                .push(index as u32);
        }
    }
    let mut groups = Vec::with_capacity(snapshot.sessions.len());
    for (index, session) in snapshot.sessions.iter().enumerate() {
        if session.id == 0 || session.user.is_empty() {
            continue;
        }
        let indices = members.remove(&session.id).unwrap_or_default();
        // A reconnect may change the station. A new account reusing the ID
        // must not inherit the earlier session's selection or expansion.
        let key = format!(
            "session:{}:{}\\{}",
            session.id, session.domain, session.user
        );
        let mut row = Row::process_group(
            snapshot,
            indices,
            GroupKind::Session { index },
            key,
            session.user.to_string(),
            String::new(),
        );
        row.expandable = row.member_count() > 0;
        row.expanded = row.expandable && (searching || opened.contains(&row.key));
        let mut children = Vec::new();
        if searching || row.expanded {
            let all = !searching
                || contains_folded(&session.user, &query)
                || contains_folded(&session.domain, &query)
                || contains_folded(&session.session_name, &query)
                || session.id.to_string() == query;
            for &i in row.member_indices() {
                let p = &snapshot.processes[i as usize];
                if !all
                    && !contains_folded(&p.name, &query)
                    && !p
                        .description
                        .as_deref()
                        .is_some_and(|d| contains_folded(d, &query))
                    && !pid_starts_with(p.pid, &query)
                {
                    continue;
                }
                let mut child = Row::process_row(snapshot.clone(), i, 1);
                child.sort_name = collation::key(&child.title);
                children.push(child);
            }
            if !all && children.is_empty() {
                continue;
            }
            children.sort_by(|a, b| sort.compare(a, b, descending));
        }
        // Search narrows the visible children only. The heading always reports
        // the entire session, including processes outside the search results.
        if row.members().any(|p| p.gpu.is_finite()) {
            row.gpu = Some(gpu_usage::aggregate(
                row.members().map(gpu_usage::GpuUsage::of_process),
            ));
        }
        groups.push((row, children));
    }
    groups.sort_by(|(a, _), (b, _)| sort.compare(a, b, descending));
    groups
        .into_iter()
        .flat_map(|(row, children)| std::iter::once(row).chain(children))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{ProcessColumn, SessionSort, session_rows};
    use argus_core::Snapshot;
    use serde_json::json;
    use std::collections::HashSet;
    use std::sync::Arc;

    fn sample() -> Arc<Snapshot> {
        let sessions = json!([
            {"id":1, "user":"Ada", "domain":"CONTOSO", "current":true, "sessionName":"Console"},
            {"id":2, "user":"Ada", "domain":"CONTOSO", "sessionName":"RDP-Tcp#7"},
            {"id":3, "user":"Ada", "domain":"CONTOSO", "disconnected":true},
            {"id":4, "user":""}
        ]);
        let processes = json!([
            {"pid":10, "sessionId":1, "name":"local.exe", "cpu":3.0},
            {"pid":20, "sessionId":2, "name":"editor.exe", "cpu":4.0, "gpu":50.0,
             "diskRead":1024, "diskWrite":2048, "privateWs":2048},
            {"pid":21, "sessionId":2, "name":"browser.exe", "cpu":5.0, "gpu":40.0,
             "diskRead":2048, "diskWrite":0, "privateWs":1024},
            {"pid":30, "sessionId":0, "name":"system.exe", "cpu":30.0}
        ]);
        Arc::new(Snapshot {
            sessions: serde_json::from_value(sessions).unwrap(),
            processes: serde_json::from_value(processes).unwrap(),
            ..Default::default()
        })
    }

    #[test]
    fn same_account_keeps_distinct_sessions_and_an_empty_disconnected_one() {
        let snapshot = sample();
        let rows = session_rows(&snapshot, &HashSet::new(), "", (SessionSort::Id, false));
        assert_eq!(rows.len(), 3);
        assert!(rows[0].session().unwrap().current);
        assert_ne!(rows[0].key, rows[1].key);
        assert_eq!(rows[1].member_count(), 2);
        assert_eq!(rows[1].metric(ProcessColumn::Cpu), Some(9.));
        assert_eq!(rows[1].metric(ProcessColumn::Mem), Some(3072.));
        assert_eq!(rows[1].disk_rate(), Some(5120.));
        assert_eq!(rows[1].metric(ProcessColumn::Gpu), Some(50.));
        assert!(rows[2].session().unwrap().disconnected);
        assert!(!rows[2].expandable);
        assert_eq!(rows[2].disk_rate(), None);
        let opened = HashSet::from([rows[1].key.clone()]);
        let rows = session_rows(&snapshot, &opened, "", (SessionSort::Cpu, true));
        assert_eq!(rows.len(), 5);
        assert_eq!(rows[0].session().unwrap().id, 2);
        assert_eq!(rows[1].pid(), Some(21));
        assert_eq!(rows[2].pid(), Some(20));
        assert!(!rows[3].expanded);
    }

    #[test]
    fn search_reveals_matches_without_reducing_session_totals() {
        let snapshot = sample();
        let find = |q| session_rows(&snapshot, &HashSet::new(), q, (SessionSort::Id, false));
        assert_eq!(find("rdp-tcp#7").len(), 3);
        assert_eq!(find("CONSOLE").len(), 2);
        assert!(find("system.exe").is_empty());
        for query in ["Editor", "20"] {
            let rows = find(query);
            assert_eq!(rows.len(), 2);
            assert!(rows[0].expanded);
            assert_eq!(rows[0].metric(ProcessColumn::Cpu), Some(9.));
            assert_eq!(rows[1].pid(), Some(20));
        }
    }
}
