use std::cmp::Ordering;
use std::collections::HashMap;
use std::sync::Arc;

use argus_core::{ProcessRow, Snapshot};

use super::process_tree::tree_rows;
use super::user_groups::{USER_SECTION, UserGroup, UserGroups};
use super::{
    GroupKind, ProcessOptions, Row, RowKind, SectionKind, application_key, process_detail,
    service_title, title, web_role,
};
use crate::collation::{self, SortKey};
use crate::columns::{self, Format, ProcessColumn};
use crate::gpu_usage::{self, GpuUsage};

/// "DNS Client, DHCP Client and 3 more services": at most two names.
pub fn summarize_services(names: &[String]) -> String {
    let separator = argus_core::i18n::text("common.listSeparator");
    if names.len() <= 2 {
        names.join(&separator)
    } else {
        argus_core::tr!(
            "processes.servicesSummary",
            names = names[..2].join(&separator),
            count = names.len()
        )
    }
}

/// The Name column prefers the application/file description in every view.
/// Expanded app members retain their executable identities below the app row.
pub fn process_rows(snapshot: &Arc<Snapshot>, options: ProcessOptions<'_>) -> Vec<Row> {
    let mut rows = match options.users {
        Some(users) => user_rows(snapshot, users, &options),
        None => {
            let indices: Vec<u32> = (0..snapshot.processes.len() as u32).collect();
            group_rows(snapshot, &indices, &options, None).rows
        }
    };
    // A service host's description says nothing; the services it runs do. App
    // rows keep their exe name; other hosts list their services as detail.
    if !options.hosted.is_empty() {
        for row in &mut rows {
            if row.section.is_some() || row.member_count() > 1 {
                continue;
            }
            let Some(p) = row.primary_process() else {
                continue;
            };
            let Some(names) = options.hosted.get(&u64::from(p.pid)) else {
                continue;
            };
            if !names.is_empty() && p.name.eq_ignore_ascii_case("svchost.exe") {
                row.detail = p.name.as_ref().to_owned();
            } else if !(options.mode == "apps" && row.depth == 0) {
                row.detail = summarize_services(names);
            }
        }
    }
    rows
}

pub(super) fn pid(row: &Row) -> u32 {
    row.pid().unwrap_or(0)
}

/// The interface's comparator: names collate in the interface language with
/// the PID breaking ties; figures compare at their displayed precision, then
/// by name in ascending order whatever the direction.
pub(super) fn compare_rows(a: &Row, b: &Row, sort: ProcessColumn, descending: bool) -> Ordering {
    let direct = |order: Ordering| if descending { order.reverse() } else { order };
    let by_name = || {
        a.sort_name
            .cmp(&b.sort_name)
            .then_with(|| pid(a).cmp(&pid(b)))
    };
    let order = match sort {
        ProcessColumn::Name => direct(by_name()),
        ProcessColumn::Pid => direct(pid(a).cmp(&pid(b))),
        col if col.format() == Format::Text => match (a.column_text(col), b.column_text(col)) {
            (Some(a), Some(b)) => direct(match (col.rank(a), col.rank(b)) {
                (Some(a), Some(b)) => a.cmp(&b),
                _ => collation::compare(&col.shown(a), &col.shown(b)),
            }),
            (None, None) => Ordering::Equal,
            (None, _) => Ordering::Greater,
            (_, None) => Ordering::Less,
        }
        .then_with(by_name),
        // By the level shown, like the other figures at their precision.
        col if col.format() == Format::Power => match (a.metric_value(col), b.metric_value(col)) {
            (Some(a), Some(b)) => direct(columns::power_level(a).cmp(&columns::power_level(b))),
            (None, None) => Ordering::Equal,
            (None, _) => Ordering::Greater,
            (_, None) => Ordering::Less,
        }
        .then_with(by_name),
        col => {
            let scale = match col {
                ProcessColumn::Cpu | ProcessColumn::Gpu => 10.,
                ProcessColumn::Mem => 1. / 104858.,
                ProcessColumn::Io
                | ProcessColumn::DiskRead
                | ProcessColumn::DiskWrite
                | ProcessColumn::Net => 1. / 1024.,
                _ => 1.,
            };
            // Missing readings (a disk interval not measured yet) sort last either way.
            match (a.metric_value(col), b.metric_value(col)) {
                (Some(a), Some(b)) => direct((a * scale).round().total_cmp(&(b * scale).round())),
                (None, None) => Ordering::Equal,
                (None, _) => Ordering::Greater,
                (_, None) => Ordering::Less,
            }
            .then_with(by_name)
        }
    };
    order.then_with(|| a.key.cmp(&b.key))
}

/// The rows of one list, and, for a user's group, what its heading adds up.
pub(super) struct Listed {
    pub(super) rows: Vec<Row>,
    /// Every process index the rows stand for, also those folded away.
    pub(super) members: Vec<u32>,
    pub(super) gpu: GpuUsage,
}

/// `<key>|<user group>`: the row key of an app group or a category heading
/// inside a user's group. Neither paths nor account names contain the bar.
pub fn scoped_key(key: &str, group: &str) -> String {
    format!("{key}|{group}")
}

/// A row key without its user group, and the group if it has one.
pub fn split_scope(key: &str) -> (&str, Option<&str>) {
    match key.rsplit_once('|') {
        Some((key, group)) => (key, Some(group)),
        None => (key, None),
    }
}

/// The list grouped by user: each group under its heading, built as the whole
/// list is without them. Groups keep their order whatever the sort.
fn user_rows(
    snapshot: &Arc<Snapshot>,
    users: &UserGroups,
    options: &ProcessOptions<'_>,
) -> Vec<Row> {
    let mut parts: Vec<Vec<u32>> = vec![Vec::new(); users.groups.len()];
    for (idx, process) in snapshot.processes.iter().enumerate() {
        parts[users.group_of(process)].push(idx as u32);
    }
    let searching = !options.query.trim().is_empty();
    let mut out = Vec::with_capacity(snapshot.processes.len() + users.groups.len());
    for (group, part) in users.groups.iter().zip(parts) {
        if part.is_empty() {
            continue;
        }
        let listed = group_rows(snapshot, &part, options, Some(group));
        // Nothing of this user passes the search or the visibility rules.
        if listed.rows.is_empty() {
            continue;
        }
        let entry_count = listed.members.len();
        let count = argus_core::tr!("processes.total", count = entry_count);
        let detail = if group.heading.disconnected {
            format!(
                "{count} · {}",
                argus_core::i18n::text("processes.user.disconnected")
            )
        } else {
            count
        };
        let expanded = options.open || searching || !options.user_folds.contains(&group.id);
        let title = if group.heading.system {
            argus_core::i18n::text("processes.user.system")
        } else {
            group.name.clone()
        };
        let heading = Row {
            key: format!("u:{}", group.id),
            kind: RowKind::ProcessGroup {
                snapshot: Arc::clone(snapshot),
                indices: listed.members,
                visible: None,
                group: GroupKind::Section {
                    kind: SectionKind::User,
                    entry_count,
                },
            },
            title,
            sort_name: SortKey::default(),
            detail,
            depth: 0,
            expanded,
            expandable: true,
            section: Some(USER_SECTION),
            mark_key: None,
            note: None,
            pinned: false,
            gpu: Some(listed.gpu),
            user: Some(group.heading),
            nested: false,
        };
        out.push(heading);
        if expanded {
            out.extend(listed.rows.into_iter().map(|mut row| {
                row.nested = true;
                row
            }));
        }
    }
    out
}

pub(super) fn group_rows(
    snapshot: &Arc<Snapshot>,
    indices: &[u32],
    options: &ProcessOptions<'_>,
    user: Option<&UserGroup>,
) -> Listed {
    let processes = &snapshot.processes;
    let visible = |idx: u32| {
        options
            .visibility
            .is_none_or(|rules| !rules.hides_process(&processes[idx as usize]))
    };
    // Inside a user's group, keys shared between groups name the group too.
    let scoped = |key: String| match user {
        Some(group) => scoped_key(&key, &group.id),
        None => key,
    };
    let query = options.query.trim().to_lowercase();
    let numeric = !query.is_empty() && query.bytes().all(|b| b.is_ascii_digit());
    let matches = |p: &ProcessRow| {
        let contains = |value: &str| value.to_lowercase().contains(&query);
        query.is_empty()
            || (numeric && p.pid.to_string().starts_with(&query))
            || contains(&p.name)
            || p.description.as_deref().is_some_and(contains)
            || p.company.as_deref().is_some_and(contains)
            || p.path.as_deref().is_some_and(contains)
            || p.web_view.as_deref().is_some_and(|w| {
                w.host_name.as_deref().is_some_and(contains)
                    || w.host_description.as_deref().is_some_and(contains)
            })
            || web_role(p).is_some_and(|role| contains(&role))
            || options
                .hosted
                .get(&u64::from(p.pid))
                .is_some_and(|names| names.iter().any(|name| contains(name)))
    };
    let compare = |a: &Row, b: &Row| compare_rows(a, b, options.sort, options.descending);
    let named_process = |idx: u32, depth: usize| {
        let p = &processes[idx as usize];
        let name = p.name.as_ref();
        let primary = service_title(p, options.hosted).unwrap_or_else(|| title(p));
        let detail = if p.web_view.is_some() {
            process_detail(p)
        } else if primary != name {
            name.to_owned()
        } else {
            String::new()
        };
        Row::labeled(Arc::clone(snapshot), idx, depth, primary, detail)
    };
    let mut top = Vec::new();
    match options.mode {
        "apps" => {
            let mut order = Vec::new();
            let mut groups: HashMap<String, Vec<u32>> = HashMap::new();
            for &idx in indices {
                if !visible(idx) {
                    continue;
                }
                let key = application_key(&processes[idx as usize]);
                groups
                    .entry(key)
                    .or_insert_with_key(|key| {
                        order.push(key.clone());
                        Vec::new()
                    })
                    .push(idx);
            }
            for key in order {
                let mut members = groups.remove(&key).unwrap_or_default();
                // The earliest-started member stands for the app (the details panel
                // reads the first member too).
                members.sort_by_key(|&idx| processes[idx as usize].create_time);
                let Some(&first_idx) = members.first() else {
                    continue;
                };
                let first = &processes[first_idx as usize];
                let name = first.name.as_ref();
                let label = service_title(first, options.hosted).unwrap_or_else(|| title(first));
                let detail = if first.description.as_deref().is_some_and(|d| !d.is_empty())
                    || first.web_view.is_some()
                {
                    name.to_owned()
                } else {
                    String::new()
                };
                // A search that names the app shows all of it; otherwise only the matches.
                let shown = if !query.is_empty()
                    && !label.to_lowercase().contains(&query)
                    && !name.to_lowercase().contains(&query)
                {
                    let shown: Vec<u32> = members
                        .iter()
                        .copied()
                        .filter(|&idx| matches(&processes[idx as usize]))
                        .collect();
                    if shown.is_empty() {
                        continue;
                    }
                    Some(shown)
                } else {
                    None
                };
                if members.len() == 1 {
                    let detail = if first.web_view.is_none() {
                        detail
                    } else {
                        process_detail(first)
                    };
                    top.push(Row::labeled(
                        Arc::clone(snapshot),
                        first_idx,
                        0,
                        label,
                        detail,
                    ));
                    continue;
                }
                let scoped_key = scoped(key);
                let gpu = gpu_usage::aggregate(
                    members
                        .iter()
                        .map(|&idx| GpuUsage::of_process(&processes[idx as usize])),
                );
                let expanded = options.open
                    || options.expanded.contains(&scoped_key)
                    || shown
                        .as_ref()
                        .is_some_and(|items| items.len() < members.len());
                let sort_name = collation::key(&label);
                top.push(Row {
                    key: scoped_key,
                    kind: RowKind::ProcessGroup {
                        snapshot: Arc::clone(snapshot),
                        indices: members,
                        visible: shown,
                        group: GroupKind::App,
                    },
                    title: label,
                    sort_name,
                    detail,
                    depth: 0,
                    expanded,
                    expandable: true,
                    section: None,
                    mark_key: None,
                    note: None,
                    pinned: false,
                    gpu: Some(gpu),
                    user: None,
                    nested: false,
                });
            }
        }
        "tree" => {
            return tree_rows(
                snapshot,
                indices,
                options,
                &query,
                &matches,
                &named_process,
                user.is_some(),
            );
        }
        _ => {
            top = indices
                .iter()
                .copied()
                .filter(|&idx| visible(idx))
                .filter(|&idx| matches(&processes[idx as usize]))
                .map(|idx| named_process(idx, 0))
                .collect();
        }
    }
    top.sort_by(compare);
    // A user's heading adds up its top-level rows, as a category heading does.
    let (members, gpu) = if user.is_some() {
        (
            top.iter()
                .flat_map(|row| row.member_indices().iter().copied())
                .collect(),
            gpu_usage::aggregate(top.iter().map(Row::gpu_usage)),
        )
    } else {
        Default::default()
    };
    let mut out = Vec::new();
    // Like Windows Task Manager: sorted by name, apps come first under their
    // own heading. Other sorts keep one list.
    if options.sort == ProcessColumn::Name {
        for section in [
            SectionKind::Apps,
            SectionKind::Background,
            SectionKind::Windows,
        ] {
            let grouped: Vec<_> = top
                .iter()
                .filter(|r| {
                    let app = r.members().any(|p| p.app_window);
                    let system = r.members().all(|p| p.windows_process);
                    match section {
                        SectionKind::Apps => app,
                        SectionKind::Windows => !app && system,
                        SectionKind::Background | SectionKind::User => !app && !system,
                    }
                })
                .cloned()
                .collect();
            if grouped.is_empty() {
                continue;
            }
            let section_key = section.key();
            let entry_count = grouped.len();
            let section_members: Vec<u32> = grouped
                .iter()
                .flat_map(|r| r.member_indices().iter().copied())
                .collect();
            // Top-level rows only: a group's usage already includes its members.
            let gpu = gpu_usage::aggregate(grouped.iter().map(Row::gpu_usage));
            let expanded =
                options.open || !options.sections.contains(section_key) || !query.is_empty();
            let heading = Row {
                key: scoped(format!("s:{section_key}")),
                kind: RowKind::ProcessGroup {
                    snapshot: Arc::clone(snapshot),
                    indices: section_members,
                    visible: None,
                    group: GroupKind::Section {
                        kind: section,
                        entry_count,
                    },
                },
                title: argus_core::i18n::text(&format!("processes.section.{section_key}")),
                sort_name: SortKey::default(),
                detail: String::new(),
                depth: 0,
                expanded,
                expandable: true,
                section: Some(section_key),
                mark_key: None,
                note: None,
                pinned: false,
                gpu: Some(gpu),
                user: None,
                nested: false,
            };
            out.push(heading);
            if expanded {
                append_groups(snapshot, grouped, &compare, &mut out);
            }
        }
    } else {
        append_groups(snapshot, top, &compare, &mut out);
    }
    Listed {
        rows: out,
        members,
        gpu,
    }
}

fn append_groups(
    snapshot: &Arc<Snapshot>,
    rows: Vec<Row>,
    compare: &impl Fn(&Row, &Row) -> Ordering,
    out: &mut Vec<Row>,
) {
    for row in rows {
        let children = if row.expanded && row.expandable {
            let mut children: Vec<_> = match &row.kind {
                RowKind::ProcessGroup {
                    indices, visible, ..
                } => visible
                    .as_deref()
                    .unwrap_or(indices)
                    .iter()
                    .map(|&idx| {
                        let p = &snapshot.processes[idx as usize];
                        let label = web_role(p).unwrap_or_else(|| p.name.as_ref().to_owned());
                        let detail = if p.web_view.is_none() {
                            String::new()
                        } else {
                            title(p)
                        };
                        Row::labeled(Arc::clone(snapshot), idx, 1, label, detail)
                    })
                    .collect(),
                _ => Vec::new(),
            };
            children.sort_by(compare);
            children
        } else {
            Vec::new()
        };
        out.push(row);
        out.extend(children);
    }
}
