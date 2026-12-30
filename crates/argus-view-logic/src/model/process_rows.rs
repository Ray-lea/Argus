use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use argus_core::Snapshot;

use super::process_tree::tree_rows;
use super::user_groups::{USER_SECTION, UserGroup, UserGroups};
use super::{
    AppKeys, GroupKind, ProcessOptions, Row, RowKind, SectionKind, lead_order, process_detail,
    service_title, subprocess_label, subprocess_role_text, subprocess_static_role, title, web_role,
};
use crate::collation::{self, SortKey};
use crate::columns::{self, Format, ProcessColumn};
use crate::cores;
use crate::gpu_usage::{self, GpuUsage};
use crate::search_filter::{Clause, SearchScope, StructuredQuery};
use crate::signatures;
use crate::views::ProcessView;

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

/// A single-process app contributes one to both figures. Windows and
/// expanded child rows never contribute a second time.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AppCounts {
    pub entries: usize,
    pub processes: usize,
}

#[derive(Default)]
pub struct ProcessListing {
    pub rows: Vec<Row>,
    pub app_counts: AppCounts,
}

pub fn process_rows(snapshot: &Arc<Snapshot>, options: ProcessOptions<'_>) -> Vec<Row> {
    process_listing(snapshot, options).rows
}

/// The Name column prefers the application/file description in every view.
/// Expanded app members retain their executable identities below the app row.
///
/// The treemap draws the rows of the apps view as blocks: the same groups,
/// keys, names and search, but with nothing folded away, since a fold it does
/// not show would take a program off the map.
pub fn process_listing(snapshot: &Arc<Snapshot>, options: ProcessOptions<'_>) -> ProcessListing {
    let unfolded = HashSet::new();
    let options = if options.mode == ProcessView::Treemap {
        ProcessOptions {
            expanded: &unfolded,
            search_folds: &unfolded,
            sections: &unfolded,
            user_folds: &unfolded,
            ..options
        }
    } else {
        options
    };
    let by_app = matches!(options.mode, ProcessView::Apps | ProcessView::Treemap);
    let keys = by_app
        .then(|| AppKeys::of_shown(&snapshot.processes, |p| super::shown_process(&options, p)));
    let search = ProcessSearch::new(snapshot, &options, by_app);
    let mut app_counts = AppCounts::default();
    let mut rows = match options.users {
        Some(users) => user_rows(
            snapshot,
            users,
            &options,
            keys.as_ref(),
            &search,
            &mut app_counts,
        ),
        None => {
            let indices: Vec<u32> = (0..snapshot.processes.len() as u32).collect();
            group_rows(
                snapshot,
                &indices,
                &options,
                keys.as_ref(),
                &search,
                None,
                &mut app_counts,
            )
            .rows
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
            } else if !(by_app && row.depth == 0) {
                row.detail = summarize_services(names);
            }
        }
    }
    ProcessListing { rows, app_counts }
}

pub(super) fn pid(row: &Row) -> u32 {
    row.pid().unwrap_or(0)
}

impl Row {
    /// The rows of a new build (`fresh`) in the places the rows on screen
    /// (`held`) give them, while the process list holds its order.
    ///
    /// The headings (categories and users) come as the fresh build lists
    /// them, each over the rows it counts: their totals are the new
    /// sample's, so a process that moved to another category or user shows
    /// under that one. Under a heading, each row stays under the row it is
    /// drawn under in the fresh build (an app's processes under the app, a
    /// child under its parent) and is ordered only among the rows beside
    /// it, so whole apps and branches move together. Rows on screen keep
    /// their order; a new row follows the row beside it that it comes after
    /// in the fresh order, so it never lands between the rows of another
    /// app or branch.
    pub fn keep_places(held: &[Row], fresh: Vec<Row>) -> Vec<Row> {
        let order: HashMap<_, _> = held
            .iter()
            .enumerate()
            .map(|(i, r)| (r.key.as_str(), i))
            .collect();
        let mut out = Vec::with_capacity(fresh.len());
        let mut under = Vec::new();
        for row in fresh {
            if row.section.is_some() {
                Self::place_under(&order, std::mem::take(&mut under), &mut out);
                out.push(row);
            } else {
                under.push(row);
            }
        }
        Self::place_under(&order, under, &mut out);
        out
    }

    /// The rows under one heading, or of a list without headings, in the
    /// places `order` gives them (`keep_places`), after `out`.
    fn place_under(order: &HashMap<&str, usize>, fresh: Vec<Row>, out: &mut Vec<Row>) {
        // `beside[0]` lists the top-level rows, `beside[i + 1]` the rows
        // under row `i`, each with its place.
        let mut beside: Vec<Vec<(f64, usize)>> = vec![Vec::new(); fresh.len() + 1];
        let mut above: Vec<usize> = Vec::new();
        for (i, row) in fresh.iter().enumerate() {
            while above
                .last()
                .is_some_and(|&last| fresh[last].depth >= row.depth)
            {
                above.pop();
            }
            let rows = &mut beside[above.last().map_or(0, |&parent| parent + 1)];
            let place = match order.get(row.key.as_str()) {
                Some(&index) => index as f64,
                None => rows.last().map_or(-1., |&(place, _)| place) + 1e-6,
            };
            rows.push((place, i));
            above.push(i);
        }
        for rows in &mut beside {
            rows.sort_by(|a, b| a.0.total_cmp(&b.0));
        }
        let mut fresh: Vec<Option<Row>> = fresh.into_iter().map(Some).collect();
        let mut next: Vec<usize> = beside[0].iter().rev().map(|&(_, i)| i).collect();
        while let Some(i) = next.pop() {
            out.extend(fresh[i].take());
            next.extend(beside[i + 1].iter().rev().map(|&(_, i)| i));
        }
    }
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
                _ if col == ProcessColumn::Signature => signatures::column_place(a)
                    .cmp(&signatures::column_place(b))
                    .then_with(|| collation::compare(&col.shown(a), &col.shown(b))),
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
        ProcessColumn::Cores => match (a.core_limits(), b.core_limits()) {
            (Some(a), Some(b)) => direct(cores::compare(a, b)),
            (None, None) => Ordering::Equal,
            (None, _) => Ordering::Greater,
            (_, None) => Ordering::Less,
        }
        .then_with(by_name),
        col => {
            let scale = match col {
                ProcessColumn::Cpu | ProcessColumn::Gpu | ProcessColumn::Npu => 10.,
                ProcessColumn::Mem => 1. / 104858.,
                ProcessColumn::Io
                | ProcessColumn::Disk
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

/// One query and its lookup tables for the entire snapshot, shared by all user groups.
struct ProcessSearch<'a> {
    query: StructuredQuery,
    windows: Option<Windows>,
    sessions: HashMap<u32, &'a argus_core::sessions::LogonSession>,
}

impl<'a> ProcessSearch<'a> {
    fn new(snapshot: &'a Snapshot, options: &ProcessOptions<'_>, by_app: bool) -> Self {
        let query = StructuredQuery::parse(SearchScope::Processes, options.query);
        let mut needs_windows = by_app;
        let mut needs_sessions = false;
        for clause in query.branches().iter().flatten() {
            match clause {
                Clause::Text(_) | Clause::Field { field: "win", .. } => needs_windows = true,
                Clause::Field { field: "user", .. } => needs_sessions = true,
                _ => {}
            }
        }
        // Width measurement leaves out windows so a long title cannot widen the column.
        let windows = (needs_windows && !options.open).then(|| Windows::of(snapshot));
        let sessions = if needs_sessions {
            snapshot
                .sessions
                .iter()
                .filter(|s| !s.user.is_empty())
                .map(|s| (s.id, s))
                .collect()
        } else {
            HashMap::new()
        };
        Self {
            query,
            windows,
            sessions,
        }
    }
}

/// The list grouped by user: each group under its heading, built as the whole
/// list is without them. Groups keep their order whatever the sort.
fn user_rows(
    snapshot: &Arc<Snapshot>,
    users: &UserGroups,
    options: &ProcessOptions<'_>,
    keys: Option<&AppKeys>,
    search: &ProcessSearch<'_>,
    app_counts: &mut AppCounts,
) -> Vec<Row> {
    let mut parts: Vec<Vec<u32>> = vec![Vec::new(); users.groups.len()];
    for (idx, process) in snapshot.processes.iter().enumerate() {
        parts[users.group_of(process)].push(idx as u32);
    }
    let searching = !search.query.is_empty();
    let mut out = Vec::with_capacity(snapshot.processes.len() + users.groups.len());
    for (group, part) in users.groups.iter().zip(parts) {
        if part.is_empty() {
            continue;
        }
        let listed = group_rows(
            snapshot,
            &part,
            options,
            keys,
            search,
            Some(group),
            app_counts,
        );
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
                    by_app: false,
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

fn group_rows(
    snapshot: &Arc<Snapshot>,
    indices: &[u32],
    options: &ProcessOptions<'_>,
    keys: Option<&AppKeys>,
    search: &ProcessSearch<'_>,
    user: Option<&UserGroup>,
    app_counts: &mut AppCounts,
) -> Listed {
    let processes = &snapshot.processes;
    let visible = |idx: u32| super::shown_process(options, &processes[idx as usize]);
    // Inside a user's group, keys shared between groups name the group too.
    let scoped = |key: String| match user {
        Some(group) => scoped_key(&key, &group.id),
        None => key,
    };
    let query = &search.query;
    let windows = search.windows.as_ref();
    let window_matches = |idx: u32, needle: &str| {
        windows.is_some_and(|windows| {
            windows
                .of_process(idx)
                .iter()
                .any(|&w| crate::search_fold::contains(&snapshot.windows[w as usize].title, needle))
        })
    };
    let matches_process_clause =
        |idx: u32, clause: &crate::search_filter::Clause, branch_len: usize| {
            let p = &processes[idx as usize];
            let contains =
                |haystack: &str, needle: &str| crate::search_fold::contains(haystack, needle);
            match clause {
                crate::search_filter::Clause::Field { field, value } => match *field {
                    "pid" => crate::search_filter::number_starts_with(p.pid, value),
                    "ppid" => crate::search_filter::number_starts_with(p.ppid, value),
                    "name" => {
                        contains(&p.name, value)
                            || p.description.as_deref().is_some_and(|d| contains(d, value))
                            || p.web_view.as_deref().is_some_and(|w| {
                                w.host_name.as_deref().is_some_and(|h| contains(h, value))
                                    || w.host_description
                                        .as_deref()
                                        .is_some_and(|d| contains(d, value))
                            })
                    }
                    "cmd" => p
                        .facts
                        .command_line
                        .as_deref()
                        .is_some_and(|line| contains(line, value)),
                    "path" => p.path.as_deref().is_some_and(|path| contains(path, value)),
                    "desc" => p
                        .description
                        .as_deref()
                        .is_some_and(|desc| contains(desc, value)),
                    "company" => p
                        .company
                        .as_deref()
                        .is_some_and(|company| contains(company, value)),
                    "win" => window_matches(idx, value),
                    "svc" => options
                        .hosted
                        .get(&u64::from(p.pid))
                        .is_some_and(|names| names.iter().any(|name| contains(name, value))),
                    "user" => match search.sessions.get(&p.session_id) {
                        Some(session) => {
                            contains(&session.user, value)
                                || (!session.domain.is_empty()
                                    && contains(
                                        &format!("{}\\{}", session.domain, session.user),
                                        value,
                                    ))
                        }
                        None => {
                            let system_label = argus_core::i18n::text("processes.user.system");
                            crate::search_filter::matches_enum("system", Some(&system_label), value)
                        }
                    },
                    "arch" => p
                        .facts
                        .architecture
                        .is_some_and(|arch| crate::search_filter::matches_enum(arch, None, value)),
                    "elevated" => p.facts.elevated.is_some_and(|elevated| {
                        crate::search_filter::matches_bool(elevated, value)
                    }),
                    "status" => {
                        let suspended_label = argus_core::i18n::text("processes.suspended");
                        let efficiency_label =
                            argus_core::i18n::text("processes.column.efficiency.label");
                        let frozen_label = argus_core::i18n::text("shell.search.suggest.frozen");
                        let normal_label = argus_core::i18n::text("processes.priority.normal");
                        (p.suspended
                            && crate::search_filter::matches_enum(
                                "suspended",
                                Some(&suspended_label),
                                value,
                            ))
                            || (p.efficiency
                                && crate::search_filter::matches_enum(
                                    "efficiency",
                                    Some(&efficiency_label),
                                    value,
                                ))
                            || (p.frozen
                                && crate::search_filter::matches_enum(
                                    "frozen",
                                    Some(&frozen_label),
                                    value,
                                ))
                            || (!p.suspended
                                && !p.efficiency
                                && !p.frozen
                                && crate::search_filter::matches_enum(
                                    "normal",
                                    Some(&normal_label),
                                    value,
                                ))
                    }
                    _ => false,
                },
                crate::search_filter::Clause::Text(term) => {
                    let digits_only = crate::search_filter::Clause::is_digits(term);
                    // Standalone digit terms ask for a process ID; command lines are
                    // full of numbers that would match unrelated processes. When
                    // combined with another term in the same branch (`port 4200`),
                    // command lines are searched too.
                    let cmd_allowed = !digits_only || branch_len > 1;
                    (digits_only && crate::search_fold::pid_starts_with(p.pid, term))
                        || contains(&p.name, term)
                        || p.description.as_deref().is_some_and(|d| contains(d, term))
                        || p.company.as_deref().is_some_and(|c| contains(c, term))
                        || p.path.as_deref().is_some_and(|path| contains(path, term))
                        || (cmd_allowed
                            && p.facts
                                .command_line
                                .as_deref()
                                .is_some_and(|line| contains(line, term)))
                        || p.web_view.as_deref().is_some_and(|w| {
                            w.host_name.as_deref().is_some_and(|h| contains(h, term))
                                || w.host_description
                                    .as_deref()
                                    .is_some_and(|d| contains(d, term))
                        })
                        || web_role(p).is_some_and(|role| contains(&role, term))
                        || p.subprocess.as_deref().is_some_and(|sub| {
                            sub.work_units.iter().any(|u| contains(&u.title, term))
                                || sub
                                    .role
                                    .and_then(subprocess_role_text)
                                    .is_some_and(|role| contains(&role, term))
                        })
                        || options
                            .hosted
                            .get(&u64::from(p.pid))
                            .is_some_and(|names| names.iter().any(|name| contains(name, term)))
                        || window_matches(idx, term)
                }
            }
        };
    let matches = |idx: u32| query.matches(|clause, len| matches_process_clause(idx, clause, len));
    let compare = |a: &Row, b: &Row| compare_rows(a, b, options.sort, options.descending);
    // One of the process's windows has a title the search finds.
    let titled = |idx: u32| {
        !query.is_empty()
            && windows.is_some_and(|windows| {
                !windows.of_process(idx).is_empty()
                    && query.branches().iter().any(|branch| {
                        branch.iter().any(|clause| match clause {
                            crate::search_filter::Clause::Field {
                                field: "win",
                                value,
                            }
                            | crate::search_filter::Clause::Text(value) => {
                                window_matches(idx, value)
                            }
                            _ => false,
                        }) && branch
                            .iter()
                            .all(|clause| matches_process_clause(idx, clause, branch.len()))
                    })
            })
    };
    let named_process = |idx: u32, depth: usize| {
        let p = &processes[idx as usize];
        let name = p.name.as_ref();
        if !options.open
            && p.web_view.is_none()
            && let Some(sub) = p.subprocess.as_deref()
            && let Some(label) = subprocess_label(p)
        {
            // A browser launched by another application is still the host,
            // even several levels down the process tree.
            if !sub.is_browser_host() && (depth > 0 || !sub.work_units.is_empty()) {
                return Row::labeled(Arc::clone(snapshot), idx, depth, label, name.to_owned());
            }
            let primary = service_title(p, options.hosted).unwrap_or_else(|| title(p));
            return Row::labeled(
                Arc::clone(snapshot),
                idx,
                depth,
                primary,
                format!("{name} · {label}"),
            );
        }
        let primary = service_title(p, options.hosted).unwrap_or_else(|| title(p));
        let detail = if p.web_view.is_some() {
            process_detail(p, options.open)
        } else if primary != name {
            name.to_owned()
        } else {
            String::new()
        };
        Row::labeled(Arc::clone(snapshot), idx, depth, primary, detail)
    };
    let mut top = Vec::new();
    match options.mode {
        ProcessView::Apps | ProcessView::Treemap => {
            let computed;
            let keys = match keys {
                Some(keys) => keys,
                None => {
                    computed = AppKeys::of_shown(processes, |p| super::shown_process(options, p));
                    &computed
                }
            };
            // AppKeys outlives this pass. Borrow its strings for the index
            // and keep the member lists in first-seen order. Only a row
            // with multiple members needs an owned group key.
            let mut index = HashMap::with_capacity(indices.len());
            let mut groups = Vec::new();
            for &idx in indices {
                if !visible(idx) {
                    continue;
                }
                let key = keys.get(idx as usize);
                let slot = *index.entry(key).or_insert_with(|| {
                    groups.push((key, Vec::new()));
                    groups.len() - 1
                });
                groups[slot].1.push(idx);
            }
            let is_search_folded = |members: &[u32], group_key: &str| {
                if options.search_folds.is_empty() {
                    return false;
                }
                let matched_group = match user {
                    Some(group) => options
                        .search_folds
                        .contains(&scoped_key(group_key, &group.id)),
                    None => options.search_folds.contains(group_key),
                };
                matched_group
                    || members.iter().any(|&idx| {
                        let p = &processes[idx as usize];
                        match p.instance_key.as_deref() {
                            Some(id) => options.search_folds.contains(id),
                            None => options.search_folds.contains(&super::identity(p)),
                        }
                    })
            };
            top.reserve(groups.len());
            for (key, mut members) in groups {
                // The first member stands for the app (`lead_order`); the
                // details panel reads it too.
                members.sort_by_key(|&idx| lead_order(&processes[idx as usize]));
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
                // A plain branch naming the app shows all of it. A branch with
                // fields always checks each member individually.
                let shown = if !query.is_empty()
                    && !query.matches_plain_text(&label)
                    && !query.matches_plain_text(name)
                {
                    let shown: Vec<u32> = members
                        .iter()
                        .copied()
                        .filter(|&idx| matches(idx))
                        .collect();
                    if shown.is_empty() {
                        continue;
                    }
                    Some(shown)
                } else {
                    None
                };
                // Count each retained app before folding any category or user.
                // A search can narrow the children shown under a matching app,
                // while its totals and category still cover the whole app.
                app_counts.entries += 1;
                app_counts.processes += members.len();
                if members.len() == 1 {
                    let detail = if first.web_view.is_none() {
                        detail
                    } else {
                        process_detail(first, options.open)
                    };
                    let mut row = Row::labeled(Arc::clone(snapshot), first_idx, 0, label, detail);
                    // An app of one process unfolds to its windows.
                    if windows.is_some_and(|windows| !windows.of_process(first_idx).is_empty()) {
                        row.expandable = true;
                        row.expanded = options.expanded.contains(&row.key)
                            || (titled(first_idx) && !is_search_folded(&members, key));
                    }
                    top.push(row);
                    continue;
                }
                let scoped_key =
                    user.map_or_else(|| key.to_owned(), |group| scoped_key(key, &group.id));
                let gpu = gpu_usage::aggregate(
                    members
                        .iter()
                        .map(|&idx| GpuUsage::of_process(&processes[idx as usize])),
                );
                // A search unfolds an app to the processes or windows it found,
                // unless the user folded that row during the current search.
                let auto_expanded = shown
                    .as_ref()
                    .is_some_and(|items| items.len() < members.len())
                    || shown
                        .as_deref()
                        .unwrap_or(&members)
                        .iter()
                        .any(|&idx| titled(idx));
                let expanded = options.open
                    || options.expanded.contains(&scoped_key)
                    || (auto_expanded && !is_search_folded(&members, key));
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
        ProcessView::Tree => {
            return tree_rows(
                snapshot,
                indices,
                options,
                query,
                &matches,
                &named_process,
                user.is_some(),
            );
        }
        ProcessView::List => {
            top = indices
                .iter()
                .copied()
                .filter(|&idx| visible(idx))
                .filter(|&idx| matches(idx))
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
    // Like Windows Task Manager: apps come first under their own heading
    // when the grouping shows. Other sorts keep one list unless the user
    // always groups by category.
    let grouped_by_type = options.type_grouping.groups(options.sort);
    if !grouped_by_type
        && options.sort != ProcessColumn::Name
        && !top.iter().any(|row| row.expanded && row.expandable)
    {
        return Listed {
            rows: top,
            members,
            gpu,
        };
    }
    let mut out = Vec::with_capacity(top.len() + 3);
    if grouped_by_type {
        let mut buckets: [Vec<Row>; 3] = Default::default();
        for row in top {
            let slot = match SectionKind::of(row.members()) {
                SectionKind::Apps => 0,
                SectionKind::Windows => 2,
                _ => 1,
            };
            buckets[slot].push(row);
        }
        for (section, grouped) in [
            SectionKind::Apps,
            SectionKind::Background,
            SectionKind::Windows,
        ]
        .into_iter()
        .zip(buckets)
        {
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
                        by_app: options.mode == ProcessView::Apps,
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
                append_groups(snapshot, grouped, &compare, windows, options.open, &mut out);
            }
        }
    } else {
        append_groups(snapshot, top, &compare, windows, options.open, &mut out);
    }
    Listed {
        rows: out,
        members,
        gpu,
    }
}

/// Each process's taskbar windows (`Snapshot::windows`), by process index:
/// what an app row unfolds to before its processes.
pub(super) struct Windows(HashMap<u32, Vec<u32>>);

impl Windows {
    pub(super) fn of(snapshot: &Snapshot) -> Self {
        if snapshot.windows.is_empty() {
            return Self(HashMap::new());
        }
        // A PID an exited process still listed (`stale`) held names the
        // running process that has it now.
        let mut owners = HashMap::<u32, u32>::with_capacity(snapshot.processes.len());
        for (index, p) in snapshot.processes.iter().enumerate() {
            owners
                .entry(p.pid)
                .and_modify(|owner| {
                    if snapshot.processes[*owner as usize].stale && !p.stale {
                        *owner = index as u32;
                    }
                })
                .or_insert(index as u32);
        }
        let mut windows: HashMap<u32, Vec<u32>> = HashMap::new();
        for (index, window) in snapshot.windows.iter().enumerate() {
            if let Some(&owner) = owners.get(&window.pid) {
                windows.entry(owner).or_default().push(index as u32);
            }
        }
        Self(windows)
    }

    /// The windows of the process at `index` in the snapshot.
    pub(super) fn of_process(&self, index: u32) -> &[u32] {
        self.0.get(&index).map_or(&[], Vec::as_slice)
    }

    /// The window rows under an app of the processes `members`, ordered by
    /// title whatever the list's sort: they have no figures to sort by.
    fn rows(&self, snapshot: &Arc<Snapshot>, members: &[u32]) -> Vec<Row> {
        let mut rows: Vec<Row> = members
            .iter()
            .flat_map(|&owner| {
                self.of_process(owner)
                    .iter()
                    .map(move |&window| window_row(snapshot, window, owner))
            })
            .collect();
        rows.sort_by(|a, b| {
            a.sort_name
                .cmp(&b.sort_name)
                .then_with(|| a.key.cmp(&b.key))
        });
        rows
    }
}

/// The row of the taskbar window `window`, which the process `owner` shows.
/// A window without a title goes by its app's name.
fn window_row(snapshot: &Arc<Snapshot>, window: u32, owner: u32) -> Row {
    let shown = &snapshot.windows[window as usize];
    let title = if shown.title.is_empty() {
        title(&snapshot.processes[owner as usize])
    } else {
        shown.title.as_ref().to_owned()
    };
    Row {
        key: window_key(shown.handle),
        kind: RowKind::Window {
            snapshot: Arc::clone(snapshot),
            window,
            owner,
        },
        sort_name: collation::key(&title),
        title,
        detail: String::new(),
        depth: 1,
        expanded: false,
        expandable: false,
        section: None,
        mark_key: None,
        note: None,
        pinned: false,
        gpu: None,
        user: None,
        nested: false,
    }
}

/// `w:<handle>`: the row key of a taskbar window.
pub fn window_key(handle: isize) -> String {
    format!("w:{handle}")
}

fn append_groups(
    snapshot: &Arc<Snapshot>,
    rows: Vec<Row>,
    compare: &impl Fn(&Row, &Row) -> Ordering,
    windows: Option<&Windows>,
    open_for_width: bool,
    out: &mut Vec<Row>,
) {
    for row in rows {
        let children = if row.expanded && row.expandable {
            // An app's windows come first, as in Windows Task Manager.
            let mut shown = match (&row.kind, windows) {
                (RowKind::Process { index, .. }, Some(windows)) => {
                    windows.rows(snapshot, std::slice::from_ref(index))
                }
                (
                    RowKind::ProcessGroup {
                        indices,
                        visible,
                        group: GroupKind::App,
                        ..
                    },
                    Some(windows),
                ) => windows.rows(snapshot, visible.as_deref().unwrap_or(indices)),
                _ => Vec::new(),
            };
            let webview_group = row
                .primary_process()
                .is_some_and(|lead| lead.web_view.is_some());
            let group_title = row.title.as_str();
            let mut children: Vec<_> = match &row.kind {
                RowKind::ProcessGroup {
                    indices, visible, ..
                } => visible
                    .as_deref()
                    .unwrap_or(indices)
                    .iter()
                    .map(|&idx| {
                        let p = &snapshot.processes[idx as usize];
                        let sub = if open_for_width {
                            subprocess_static_role(p)
                        } else {
                            subprocess_label(p)
                        };
                        let (label, detail) = if let Some(sub) = sub {
                            let detail = if p.web_view.is_some() && webview_group {
                                title(p)
                            } else {
                                p.name.as_ref().to_owned()
                            };
                            (sub, detail)
                        } else {
                            let label = web_role(p).unwrap_or_else(|| p.name.as_ref().to_owned());
                            let detail = if p.web_view.is_none() {
                                p.description
                                    .as_deref()
                                    .filter(|d| !d.is_empty() && *d != group_title && *d != label)
                                    .unwrap_or("")
                                    .to_owned()
                            } else if webview_group {
                                title(p)
                            } else {
                                p.name.as_ref().to_owned()
                            };
                            (label, detail)
                        };
                        Row::labeled(Arc::clone(snapshot), idx, 1, label, detail)
                    })
                    .collect(),
                _ => Vec::new(),
            };
            children.sort_by(compare);
            shown.append(&mut children);
            shown
        } else {
            Vec::new()
        };
        out.push(row);
        out.extend(children);
    }
}

#[cfg(test)]
mod tests {
    use std::collections::{HashMap, HashSet};
    use std::sync::Arc;

    use argus_core::sessions::LogonSession;
    use argus_core::{ProcessRow, Snapshot};
    use serde_json::{Value, json};

    use super::super::{ProcessOptions, Row, TypeGrouping, UserGroups, app_key};
    use super::{AppCounts, process_listing, process_rows};
    use crate::columns::ProcessColumn;
    use crate::views::ProcessView;

    fn snapshot(processes: &[Value]) -> Arc<Snapshot> {
        Arc::new(Snapshot {
            processes: processes
                .iter()
                .map(|p| serde_json::from_value::<ProcessRow>(p.clone()).unwrap())
                .collect(),
            ..Default::default()
        })
    }

    /// The list a view shows, sorted by `sort` (figures from the highest),
    /// with the app groups and process branches in `open` unfolded.
    fn listed(
        snapshot: &Arc<Snapshot>,
        mode: ProcessView,
        sort: ProcessColumn,
        open: &HashSet<String>,
    ) -> Vec<Row> {
        listed_by(snapshot, mode, sort, open, None)
    }

    /// As `listed`, grouped by `users` when given.
    fn listed_by(
        snapshot: &Arc<Snapshot>,
        mode: ProcessView,
        sort: ProcessColumn,
        open: &HashSet<String>,
        users: Option<&UserGroups>,
    ) -> Vec<Row> {
        let none = HashSet::new();
        let hosted = HashMap::new();
        process_rows(
            snapshot,
            ProcessOptions {
                mode,
                query: "",
                sort,
                descending: sort != ProcessColumn::Name,
                expanded: open,
                search_folds: &none,
                tree_expanded: open,
                sections: &none,
                hosted: &hosted,
                visibility: None,
                featured: None,
                users,
                user_folds: &none,
                type_grouping: TypeGrouping::Auto,
                open: false,
            },
        )
    }

    fn keys(rows: &[Row]) -> Vec<&str> {
        rows.iter().map(|row| row.key.as_str()).collect()
    }

    /// The heading (a category or a user) each row is listed under.
    fn headings(rows: &[Row]) -> HashMap<&str, Option<&str>> {
        let mut heading = None;
        rows.iter()
            .map(|row| {
                if row.section.is_some() {
                    heading = Some(row.key.as_str());
                }
                (row.key.as_str(), heading)
            })
            .collect()
    }

    /// The row each row is drawn under: the nearest row above it that is
    /// less deep.
    fn parents(rows: &[Row]) -> HashMap<&str, Option<&str>> {
        let mut above: Vec<&Row> = Vec::new();
        rows.iter()
            .map(|row| {
                while above.last().is_some_and(|last| last.depth >= row.depth) {
                    above.pop();
                }
                let parent = above.last().map(|parent| parent.key.as_str());
                above.push(row);
                (row.key.as_str(), parent)
            })
            .collect()
    }

    fn process(pid: u32, ppid: u32, created: i64, name: &str, cpu: f64) -> Value {
        json!({"pid": pid, "ppid": ppid, "createTime": created, "name": format!("{name}.exe"),
            "description": name, "path": format!("C:/Examples/{name}.exe"), "cpu": cpu})
    }

    #[test]
    fn a_new_process_held_in_place_follows_a_whole_app_group() {
        // An app of two processes, unfolded, then another app.
        let before = snapshot(&[
            process(400, 0, 5, "alpha", 3.),
            process(401, 400, 6, "alpha", 1.),
            process(500, 0, 5, "beta", 0.5),
        ]);
        let group = app_key(&before.processes, &before.processes[0]);
        let open = HashSet::from([group.clone()]);
        let held = listed(&before, ProcessView::Apps, ProcessColumn::Cpu, &open);
        assert_eq!(keys(&held), [group.as_str(), "400:5", "401:6", "500:5"]);
        // The app's processes trade places as a new process starts that
        // sorts between the two apps.
        let after = snapshot(&[
            process(400, 0, 5, "alpha", 1.),
            process(401, 400, 6, "alpha", 3.),
            process(500, 0, 5, "beta", 0.5),
            process(600, 0, 7, "gamma", 2.),
        ]);
        let fresh = listed(&after, ProcessView::Apps, ProcessColumn::Cpu, &open);
        assert_eq!(
            keys(&fresh),
            [group.as_str(), "401:6", "400:5", "600:7", "500:5"]
        );
        let kept = Row::keep_places(&held, fresh.clone());
        // The rows on screen keep their places, and the new one comes after
        // the app's processes, not between them.
        assert_eq!(
            keys(&kept),
            [group.as_str(), "400:5", "401:6", "600:7", "500:5"]
        );
        assert_eq!(parents(&kept), parents(&fresh));
    }

    #[test]
    fn a_new_process_held_in_place_follows_a_whole_branch() {
        // A parent with two children, the first with a child of its own.
        let open = HashSet::from(["10:1".to_owned(), "11:2".to_owned()]);
        let before = snapshot(&[
            process(10, 0, 1, "root", 9.),
            process(11, 10, 2, "first", 3.),
            process(12, 11, 3, "grandchild", 0.5),
            process(13, 10, 4, "second", 2.),
            process(20, 0, 1, "other", 1.),
        ]);
        let held = listed(&before, ProcessView::Tree, ProcessColumn::Cpu, &open);
        assert_eq!(keys(&held), ["10:1", "11:2", "12:3", "13:4", "20:1"]);
        // The children trade places; a new process starts at the top level.
        let after = snapshot(&[
            process(10, 0, 1, "root", 9.),
            process(11, 10, 2, "first", 1.),
            process(12, 11, 3, "grandchild", 0.5),
            process(13, 10, 4, "second", 4.),
            process(20, 0, 1, "other", 1.),
            process(30, 0, 5, "new", 5.),
        ]);
        let fresh = listed(&after, ProcessView::Tree, ProcessColumn::Cpu, &open);
        assert_eq!(
            keys(&fresh),
            ["10:1", "13:4", "11:2", "12:3", "30:5", "20:1"]
        );
        let kept = Row::keep_places(&held, fresh.clone());
        assert_eq!(
            keys(&kept),
            ["10:1", "11:2", "12:3", "13:4", "30:5", "20:1"]
        );
        assert_eq!(parents(&kept), parents(&fresh));
    }

    #[test]
    fn a_process_held_in_place_goes_with_the_group_it_joins() {
        let before = snapshot(&[process(70, 0, 1, "x", 5.), process(50, 0, 1, "b", 3.)]);
        let group = app_key(&before.processes, &before.processes[0]);
        let open = HashSet::from([group.clone()]);
        let held = listed(&before, ProcessView::Apps, ProcessColumn::Cpu, &open);
        assert_eq!(keys(&held), ["70:1", "50:1"]);
        // A second process of the first app makes it a group, unfolded
        // since it was before, while the other app rises above it.
        let after = snapshot(&[
            process(70, 0, 1, "x", 5.),
            process(71, 70, 2, "x", 4.),
            process(50, 0, 1, "b", 10.),
        ]);
        let fresh = listed(&after, ProcessView::Apps, ProcessColumn::Cpu, &open);
        assert_eq!(keys(&fresh), ["50:1", group.as_str(), "70:1", "71:2"]);
        let kept = Row::keep_places(&held, fresh.clone());
        assert_eq!(keys(&kept), ["50:1", group.as_str(), "70:1", "71:2"]);
        assert_eq!(parents(&kept), parents(&fresh));
    }

    #[test]
    fn a_new_process_held_in_place_stays_in_its_category() {
        let mut app = process(40, 0, 1, "alpha", 0.);
        app["appWindow"] = json!(true);
        let mut windows = process(44, 0, 1, "winlogon", 0.);
        windows["windowsCore"] = json!(true);
        let background = |pid, name| process(pid, 0, 1, name, 0.);
        let before = snapshot(&[
            app.clone(),
            background(41, "bravo"),
            background(43, "delta"),
            windows.clone(),
        ]);
        let none = HashSet::new();
        let held = listed(&before, ProcessView::Apps, ProcessColumn::Name, &none);
        let after = snapshot(&[
            app,
            background(41, "bravo"),
            background(42, "charlie"),
            background(43, "delta"),
            windows,
        ]);
        let fresh = listed(&after, ProcessView::Apps, ProcessColumn::Name, &none);
        assert_eq!(
            keys(&fresh),
            [
                "s:apps",
                "40:1",
                "s:background",
                "41:1",
                "42:1",
                "43:1",
                "s:windows",
                "44:1"
            ]
        );
        assert_eq!(keys(&held).len() + 1, fresh.len());
        // Among the background processes, not at the end of the list.
        assert_eq!(keys(&Row::keep_places(&held, fresh.clone())), keys(&fresh));
    }

    #[test]
    fn a_process_held_in_place_shows_under_the_category_it_moves_to() {
        let windowed = |pid, name| {
            let mut app = process(pid, 0, 1, name, 0.);
            app["appWindow"] = json!(true);
            app
        };
        let background = |pid, name| process(pid, 0, 1, name, 0.);
        let none = HashSet::new();
        let before = snapshot(&[
            windowed(40, "alpha"),
            background(41, "bravo"),
            background(43, "charlie"),
        ]);
        let held = listed(&before, ProcessView::Apps, ProcessColumn::Name, &none);
        assert_eq!(
            keys(&held),
            ["s:apps", "40:1", "s:background", "41:1", "43:1"]
        );
        // Bravo shows its first window as Delta starts with one.
        let after = snapshot(&[
            windowed(40, "alpha"),
            windowed(41, "bravo"),
            background(43, "charlie"),
            windowed(44, "delta"),
        ]);
        let fresh = listed(&after, ProcessView::Apps, ProcessColumn::Name, &none);
        let kept = Row::keep_places(&held, fresh.clone());
        // The headings count the new sample, and each process shows under
        // the one it counts in.
        assert_eq!(
            keys(&kept),
            ["s:apps", "40:1", "41:1", "44:1", "s:background", "43:1"]
        );
        assert_eq!(headings(&kept), headings(&fresh));
    }

    #[test]
    fn a_process_held_in_place_shows_under_its_user_once_the_list_groups_by_user() {
        let in_session = |pid, cpu, session: u32| {
            let mut p = process(pid, 0, 1, &format!("p{pid}"), cpu);
            p["sessionId"] = json!(session);
            p
        };
        let none = HashSet::new();
        // A service busier than the two processes of the user signed in.
        let before = snapshot(&[
            in_session(10, 9., 0),
            in_session(20, 3., 1),
            in_session(21, 2., 1),
        ]);
        let held = listed(&before, ProcessView::List, ProcessColumn::Cpu, &none);
        assert_eq!(keys(&held), ["10:1", "20:1", "21:1"]);
        // A second user signs in, so the list groups by user, as the user's
        // processes trade places.
        let user = |id, name: &str, current| LogonSession {
            id,
            user: name.into(),
            domain: "PC".into(),
            current,
            disconnected: false,
        };
        let users = UserGroups::new(&[user(1, "alice", true), user(2, "bob", false)]);
        let after = snapshot(&[
            in_session(10, 9., 0),
            in_session(20, 1., 1),
            in_session(21, 4., 1),
        ]);
        let fresh = listed_by(
            &after,
            ProcessView::List,
            ProcessColumn::Cpu,
            &none,
            Some(&users),
        );
        assert_eq!(
            keys(&fresh),
            ["u:user:pc\\alice", "21:1", "20:1", "u:system", "10:1"]
        );
        let kept = Row::keep_places(&held, fresh.clone());
        // Each process under its user's heading, in its place there.
        assert_eq!(
            keys(&kept),
            ["u:user:pc\\alice", "20:1", "21:1", "u:system", "10:1"]
        );
        assert_eq!(headings(&kept), headings(&fresh));
    }

    #[test]
    fn categories_follow_task_managers_rules() {
        let with = |mut p: Value, fields: Value| {
            p.as_object_mut()
                .unwrap()
                .extend(fields.as_object().unwrap().clone());
            p
        };
        let snapshot = snapshot(&[
            // A Windows component Task Manager does not list as Windows'.
            with(
                process(10, 0, 1, "broker", 0.),
                json!({"windowsProcess": true}),
            ),
            with(
                process(11, 0, 1, "session", 0.),
                json!({"windowsProcess": true, "windowsCore": true}),
            ),
            // Windows' minimized suspended app, still visible for switching on
            // the taskbar (`appWindow: true`, `frozen: true`).
            with(
                process(12, 0, 1, "settings", 0.),
                json!({"appWindow": true, "frozen": true, "listedApp": true}),
            ),
            // A prelaunched or closed suspended UWP app cached in memory with
            // no taskbar/switcher window stays under Background processes.
            with(
                process(16, 0, 1, "prelaunched", 0.),
                json!({"frozen": true, "listedApp": true}),
            ),
            // A suspended shell part that Start does not list.
            with(process(13, 0, 1, "shell", 0.), json!({"frozen": true})),
            // A Windows process with an app's WebView2 is still Windows'.
            with(
                process(14, 0, 1, "explorer", 0.),
                json!({"windowsCore": true}),
            ),
            with(
                process(15, 14, 2, "msedgewebview2", 0.),
                json!({"webView": {"browserPid": 15, "browserCreateTime": 2, "hostName": "explorer.exe", "role": "browser"}}),
            ),
        ]);
        let none = HashSet::new();
        let rows = listed(&snapshot, ProcessView::Apps, ProcessColumn::Name, &none);
        let headings = headings(&rows);
        let heading = |pid: u32| {
            let row = rows
                .iter()
                .find(|row| row.section.is_none() && row.members().any(|p| p.pid == pid))
                .unwrap();
            headings[row.key.as_str()]
        };
        assert_eq!(heading(10), Some("s:background"));
        assert_eq!(heading(11), Some("s:windows"));
        assert_eq!(heading(12), Some("s:apps"));
        assert_eq!(heading(16), Some("s:background"));
        assert_eq!(heading(13), Some("s:background"));
        assert_eq!(heading(14), Some("s:windows"));
        // Explorer's WebView2 is a row of its own, as Task Manager shows it.
        assert_eq!(heading(15), Some("s:background"));
        assert_eq!(rows.iter().filter(|row| row.section.is_none()).count(), 7);
    }

    #[test]
    fn an_app_row_goes_by_the_app_not_a_service_started_before_it() {
        let with = |mut p: Value, fields: Value| {
            p.as_object_mut()
                .unwrap()
                .extend(fields.as_object().unwrap().clone());
            p
        };
        let package = "Contoso.Notes_1.0.0.0_x64__8wekyb3d8bbwe";
        let app = "Contoso.Notes_8wekyb3d8bbwe!App";
        let snapshot = snapshot(&[
            // The package's service, started at boot, has no app ID of its own.
            with(
                process(10, 0, 1, "notes-service", 0.),
                json!({"package": package}),
            ),
            with(
                process(20, 0, 5, "notes-helper", 0.),
                json!({"package": package, "appId": app}),
            ),
            with(
                process(21, 0, 6, "notes", 0.),
                json!({"package": package, "appId": app, "appWindow": true, "listedApp": true}),
            ),
        ]);
        let none = HashSet::new();
        let rows = listed(&snapshot, ProcessView::Apps, ProcessColumn::Name, &none);
        let rows: Vec<&Row> = rows.iter().filter(|row| row.section.is_none()).collect();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].member_count(), 3);
        assert_eq!(rows[0].title, "notes");
        assert_eq!(rows[0].primary_process().map(|p| p.pid), Some(21));
        // Adding an unrelated OR branch must not hide the other members of
        // an application whose name alone matches the first branch.
        let plain = searched(&snapshot, "notes.exe", &none);
        let mixed = searched(&snapshot, "notes.exe | pid:999", &none);
        assert_eq!(keys(&mixed), keys(&plain));
    }

    /// `processes` with the taskbar windows `windows` (owner PID, handle, title).
    fn windowed(processes: &[Value], windows: &[(u32, isize, &str)]) -> Arc<Snapshot> {
        let mut snapshot = Arc::unwrap_or_clone(snapshot(processes));
        snapshot.windows = windows
            .iter()
            .map(
                |&(pid, handle, title)| argus_core::app_windows::TaskbarWindow {
                    pid,
                    handle,
                    title: title.into(),
                    hung_since: None,
                },
            )
            .collect();
        Arc::new(snapshot)
    }

    /// The Apps view sorted by name, searching for `query`.
    fn searched(snapshot: &Arc<Snapshot>, query: &str, open: &HashSet<String>) -> Vec<Row> {
        let none = HashSet::new();
        let hosted = HashMap::new();
        process_rows(
            snapshot,
            ProcessOptions {
                mode: ProcessView::Apps,
                query,
                sort: ProcessColumn::Name,
                descending: false,
                expanded: open,
                search_folds: &none,
                tree_expanded: open,
                sections: &none,
                hosted: &hosted,
                visibility: None,
                featured: None,
                users: None,
                user_folds: &none,
                type_grouping: TypeGrouping::Auto,
                open: false,
            },
        )
    }

    #[test]
    fn app_counts_follow_the_retained_groups_before_folds_and_windows() {
        let mut browser = process(40, 1, 4, "browser", 0.);
        browser["appWindow"] = json!(true);
        let mut core = process(60, 1, 7, "core", 0.);
        core["windowsCore"] = json!(true);
        let snapshot = windowed(
            &[
                browser,
                process(41, 40, 5, "browser", 9.),
                process(50, 1, 6, "service", 0.),
                core,
            ],
            &[(40, 0x40, "News"), (40, 0x41, "Music")],
        );
        let open = HashSet::from([app_key(&snapshot.processes, &snapshot.processes[0])]);
        let folds = HashSet::from(["apps".to_owned(), "windows".to_owned(), "system".to_owned()]);
        let none = HashSet::new();
        let hosted = HashMap::new();
        let users = UserGroups::new(&[]);
        let featured = crate::featured::Featured::new(vec!["browser".into()]);
        let options = || ProcessOptions {
            mode: ProcessView::Apps,
            query: "",
            sort: ProcessColumn::Name,
            descending: false,
            expanded: &open,
            search_folds: &none,
            tree_expanded: &none,
            sections: &none,
            hosted: &hosted,
            visibility: None,
            featured: None,
            users: None,
            user_folds: &none,
            type_grouping: TypeGrouping::Auto,
            open: false,
        };
        let full = AppCounts {
            entries: 3,
            processes: 4,
        };
        let browser = AppCounts {
            entries: 1,
            processes: 2,
        };
        let single = AppCounts {
            entries: 1,
            processes: 1,
        };
        for sections in [&none, &folds] {
            let result = process_listing(
                &snapshot,
                ProcessOptions {
                    sections,
                    ..options()
                },
            );
            assert_eq!(result.app_counts, full);
            assert_eq!(
                result
                    .rows
                    .iter()
                    .filter_map(Row::app_section_counts)
                    .collect::<Vec<_>>(),
                [browser, single, single]
            );
            let windows = result.rows.iter().filter(|r| r.window().is_some()).count();
            assert_eq!(windows, if sections.is_empty() { 2 } else { 0 });
        }
        let folded = process_listing(
            &snapshot,
            ProcessOptions {
                users: Some(&users),
                user_folds: &folds,
                ..options()
            },
        );
        assert_eq!(folded.rows.len(), 1);
        assert_eq!(folded.app_counts, full);
        for opts in [
            ProcessOptions {
                query: "pid:41",
                ..options()
            },
            ProcessOptions {
                query: "win:Music",
                ..options()
            },
            ProcessOptions {
                featured: Some(&featured),
                type_grouping: TypeGrouping::Off,
                ..options()
            },
        ] {
            assert_eq!(process_listing(&snapshot, opts).app_counts, browser);
        }
        assert_eq!(
            process_listing(
                &snapshot,
                ProcessOptions {
                    query: "pid:999",
                    ..options()
                }
            )
            .app_counts,
            AppCounts::default()
        );
        let list = process_listing(
            &snapshot,
            ProcessOptions {
                mode: ProcessView::List,
                ..options()
            },
        );
        assert!(list.rows.iter().all(|r| r.app_section_counts().is_none()));
    }

    #[test]
    fn an_app_unfolds_to_its_windows_before_its_processes() {
        let mut explorer = process(30, 1, 3, "explorer", 0.);
        explorer["appWindow"] = json!(true);
        let mut browser = process(40, 1, 4, "browser", 0.);
        browser["appWindow"] = json!(true);
        let snapshot = windowed(
            &[
                explorer,
                browser,
                process(41, 40, 5, "browser", 9.),
                process(50, 1, 6, "service", 0.),
            ],
            &[
                (30, 0x30, "Pictures"),
                (40, 0x40, "News"),
                (30, 0x31, "Documents"),
            ],
        );
        let browser_key = app_key(&snapshot.processes, &snapshot.processes[1]);

        // Folded, a one-process app with windows can unfold; its windows wait.
        let rows = listed(
            &snapshot,
            ProcessView::Apps,
            ProcessColumn::Name,
            &HashSet::new(),
        );
        let explorer = rows.iter().find(|row| row.key == "30:3").unwrap();
        assert!(explorer.expandable && !explorer.expanded);
        assert!(!keys(&rows).iter().any(|key| key.starts_with("w:")));
        let service = rows.iter().find(|row| row.key == "50:6").unwrap();
        assert!(!service.expandable);

        let open = HashSet::from(["30:3".to_owned(), browser_key.clone()]);
        let rows = listed(&snapshot, ProcessView::Apps, ProcessColumn::Cpu, &open);
        let shown = keys(&rows);
        let at = |key: &str| shown.iter().position(|shown| *shown == key).unwrap();
        // By title whatever the sort, then the app's processes.
        assert_eq!(at("w:49"), at("30:3") + 1, "Documents");
        assert_eq!(at("w:48"), at("30:3") + 2, "Pictures");
        assert_eq!(at("w:64"), at(&browser_key) + 1);
        assert!(at("40:4") > at("w:64") && at("41:5") > at("w:64"));
        let parents = parents(&rows);
        assert_eq!(parents["w:49"], Some("30:3"));
        assert_eq!(parents["w:64"], Some(browser_key.as_str()));

        // A window stands for no process: nothing that acts on processes takes it.
        let window = &rows[at("w:64")];
        assert_eq!(window.title, "News");
        assert_eq!(window.pid(), None);
        assert_eq!(window.member_count(), 0);
        assert!(window.primary_process().is_none());
        assert_eq!(window.metric(ProcessColumn::Cpu), None);
        assert_eq!(window.metric(ProcessColumn::Mem), None);
        let (taskbar, owner) = window.window().unwrap();
        assert_eq!((taskbar.handle, owner.pid), (0x40, 40));

        // Only the Apps view lists windows.
        for mode in [ProcessView::List, ProcessView::Tree] {
            let rows = listed(&snapshot, mode, ProcessColumn::Name, &open);
            assert!(rows.iter().all(|row| row.window().is_none()), "{mode:?}");
        }
    }

    #[test]
    fn the_type_and_the_app_mark_follow_task_managers_apps() {
        use crate::model::AppMark;
        let mut explorer = process(30, 1, 3, "explorer", 0.);
        explorer["appWindow"] = json!(true);
        let mut browser = process(40, 1, 4, "browser", 0.);
        browser["appWindow"] = json!(true);
        let mut settings = process(60, 1, 7, "settings", 0.);
        settings["appWindow"] = json!(true);
        settings["frozen"] = json!(true);
        settings["listedApp"] = json!(true);
        let mut prelaunched = process(61, 1, 7, "prelaunched", 0.);
        prelaunched["frozen"] = json!(true);
        prelaunched["listedApp"] = json!(true);
        let mut core = process(70, 1, 8, "core", 0.);
        core["windowsCore"] = json!(true);
        let snapshot = windowed(
            &[
                explorer,
                browser,
                process(41, 40, 5, "browser", 0.),
                process(50, 1, 6, "service", 0.),
                settings,
                prelaunched,
                core,
            ],
            &[
                (30, 0x30, "Pictures"),
                (30, 0x31, "Documents"),
                (40, 0x40, "News"),
            ],
        );
        let browser_key = app_key(&snapshot.processes, &snapshot.processes[1]);
        let open = HashSet::from([browser_key.clone()]);
        let rows = listed(&snapshot, ProcessView::Apps, ProcessColumn::Type, &open);
        let row = |key: &str| rows.iter().find(|row| row.key == key).unwrap();
        let kind = |key: &str| row(key).column_text(ProcessColumn::Type);
        // A group is an app if any of its processes is; unfolded, only that
        // process is.
        assert_eq!(kind(&browser_key), Some("apps"));
        assert_eq!(kind("40:4"), Some("apps"));
        assert_eq!(kind("41:5"), Some("background"));
        assert_eq!(kind("30:3"), Some("apps"));
        assert_eq!(kind("50:6"), Some("background"));
        assert_eq!(kind("60:7"), Some("apps"));
        assert_eq!(kind("61:7"), Some("background"));
        assert_eq!(kind("70:8"), Some("windows"));
        assert_eq!(kind("w:64"), None);

        assert_eq!(row(&browser_key).app_mark(), Some(AppMark::Windows));
        assert_eq!(row("40:4").app_mark(), Some(AppMark::Windows));
        assert_eq!(row("41:5").app_mark(), None);
        assert_eq!(row("50:6").app_mark(), None);
        assert_eq!(row("60:7").app_mark(), Some(AppMark::Suspended));
        assert_eq!(row("61:7").app_mark(), None);
        assert_eq!(row("w:64").app_mark(), None);
        assert_eq!(row("30:3").app_window_count(), 2);
        assert_eq!(row(&browser_key).app_window_count(), 1);
        assert_eq!(row("60:7").app_window_count(), 0);

        // Sorted by type in the order the list sorted by name files them
        // (here descending), equal types by name.
        let shown = keys(&rows);
        let at = |key: &str| shown.iter().position(|shown| *shown == key).unwrap();
        assert!(at("70:8") < at("50:6"));
        assert!(at("50:6") < at(&browser_key));
        assert!(at(&browser_key) < at("30:3"));
        assert!(at("30:3") < at("60:7"));

        // A heading has no type and no mark.
        let named = listed(&snapshot, ProcessView::Apps, ProcessColumn::Name, &open);
        let headings: Vec<_> = named.iter().filter(|row| row.section.is_some()).collect();
        assert!(!headings.is_empty());
        for heading in headings {
            assert_eq!(heading.column_text(ProcessColumn::Type), None);
            assert_eq!(heading.app_mark(), None);
        }
    }

    #[test]
    fn a_window_without_a_title_goes_by_its_app_and_an_exited_pid_owns_none() {
        let mut stale = process(30, 1, 1, "old", 0.);
        stale["stale"] = json!(true);
        let snapshot = windowed(
            &[stale, process(30, 1, 9, "editor", 0.)],
            &[(30, 0x30, ""), (77, 0x77, "No process")],
        );
        let open = HashSet::from(["30:9".to_owned(), "30:1".to_owned()]);
        let rows = listed(&snapshot, ProcessView::Apps, ProcessColumn::Name, &open);
        let windows: Vec<_> = rows.iter().filter(|row| row.window().is_some()).collect();
        assert_eq!(windows.len(), 1);
        assert_eq!(windows[0].title, "editor");
        assert_eq!(windows[0].window().unwrap().1.create_time.0, 9);
        assert!(
            !rows
                .iter()
                .find(|row| row.key == "30:1")
                .unwrap()
                .expandable
        );
    }

    #[test]
    fn a_search_finds_an_app_by_its_window_title_and_unfolds_to_it() {
        let snapshot = windowed(
            &[
                process(10, 1, 1, "console", 0.),
                process(20, 1, 2, "viewer", 0.),
                process(21, 20, 3, "viewer", 0.),
                process(30, 1, 4, "other", 0.),
            ],
            &[(10, 0x10, "Task Scheduler"), (21, 0x21, "Quarterly report")],
        );
        let rows = searched(&snapshot, "schedul", &HashSet::new());
        let shown = keys(&rows);
        assert!(
            shown.contains(&"10:1") && shown.contains(&"w:16"),
            "{shown:?}"
        );
        assert!(!shown.contains(&"30:4"));

        // In an app of several processes, the process with the window shows.
        let rows = searched(&snapshot, "quarterly", &HashSet::new());
        let shown = keys(&rows);
        assert!(
            shown.contains(&"w:33") && shown.contains(&"21:3"),
            "{shown:?}"
        );
        assert!(!shown.contains(&"20:2") && !shown.contains(&"10:1"));
    }

    /// The rows a view shows for `query`, sorted by CPU.
    fn searched_in(snapshot: &Arc<Snapshot>, mode: ProcessView, query: &str) -> Vec<Row> {
        let none = HashSet::new();
        let hosted = HashMap::new();
        process_rows(
            snapshot,
            ProcessOptions {
                mode,
                query,
                sort: ProcessColumn::Cpu,
                descending: true,
                expanded: &none,
                search_folds: &none,
                tree_expanded: &none,
                sections: &none,
                hosted: &hosted,
                visibility: None,
                featured: None,
                users: None,
                user_folds: &none,
                type_grouping: TypeGrouping::Auto,
                open: false,
            },
        )
    }

    #[test]
    fn a_search_finds_a_process_by_its_command_line() {
        let with_line = |mut p: Value, line: &str| {
            p["commandLine"] = json!(line);
            p
        };
        let snapshot = snapshot(&[
            with_line(
                process(10, 1, 1, "shell", 0.),
                r"C:\Windows\System32\cmd.exe",
            ),
            with_line(
                process(20, 10, 2, "node", 3.),
                r#""C:\Program Files\nodejs\node.exe" mcp-server.js --stdio"#,
            ),
            with_line(
                process(21, 10, 3, "node", 1.),
                r#""C:\Program Files\nodejs\node.exe" build.js --port 2000"#,
            ),
            process(30, 1, 4, "editor", 0.),
        ]);
        let pids = |rows: Vec<Row>| -> Vec<u32> { rows.iter().filter_map(Row::pid).collect() };
        // The list keeps only the process whose arguments match, ignoring case.
        let rows = searched_in(&snapshot, ProcessView::List, "MCP-SERVER");
        assert_eq!(pids(rows), [20]);
        // The tree keeps the ancestors of the match, and no other process.
        let rows = searched_in(&snapshot, ProcessView::Tree, "mcp-server");
        assert_eq!(pids(rows), [10, 20]);
        // A process without a command line is found by the other fields only.
        let rows = searched_in(&snapshot, ProcessView::List, "editor");
        assert_eq!(pids(rows), [30]);
        assert!(pids(searched_in(&snapshot, ProcessView::List, "nonexistent")).is_empty());
        // Digits alone find process IDs, not the numbers in a command line.
        let rows = searched_in(&snapshot, ProcessView::List, "20");
        assert_eq!(pids(rows), [20]);
        let rows = searched_in(&snapshot, ProcessView::List, "port 2000");
        assert_eq!(pids(rows), [21]);
    }

    #[test]
    fn the_widths_measured_with_everything_open_leave_the_windows_out() {
        let snapshot = windowed(
            &[process(10, 1, 1, "console", 0.)],
            &[(
                10,
                0x10,
                "A very long window title that should not widen the column",
            )],
        );
        let none = HashSet::new();
        let hosted = HashMap::new();
        let rows = process_rows(
            &snapshot,
            ProcessOptions {
                mode: ProcessView::Apps,
                query: "",
                sort: ProcessColumn::Name,
                descending: false,
                expanded: &none,
                search_folds: &none,
                tree_expanded: &none,
                sections: &none,
                hosted: &hosted,
                visibility: None,
                featured: None,
                users: None,
                user_folds: &none,
                type_grouping: TypeGrouping::Auto,
                open: true,
            },
        );
        assert!(rows.iter().all(|row| row.window().is_none()));
    }

    #[test]
    fn browser_subprocesses_display_work_units_and_roles_across_views_and_search() {
        crate::catalog::register();
        let with = |mut p: Value, fields: Value| {
            p.as_object_mut()
                .unwrap()
                .extend(fields.as_object().unwrap().clone());
            p
        };
        let snapshot = snapshot(&[
            with(
                process(10, 1, 1, "msedge", 0.),
                json!({
                    "description": "Contoso Browser",
                    "appWindow": true,
                    "subprocess": {
                        "workUnits": [{"kind": 1000, "title": "Browser"}],
                        "role": "browser"
                    }
                }),
            ),
            with(
                process(11, 10, 2, "msedge", 0.),
                json!({
                    "description": "Contoso Browser",
                    "subprocess": {
                        "workUnits": [
                            {"kind": 1005, "title": "Tab: Docs"},
                            {"kind": 1023, "title": "Subframe: https://cdn.example/"}
                        ],
                        "role": "renderer"
                    }
                }),
            ),
            with(
                process(12, 10, 3, "msedge", 0.),
                json!({
                    "description": "Contoso Browser",
                    "subprocess": {
                        "workUnits": [{"kind": 1001, "title": "Extension: Contoso Adblock"}],
                        "role": "extension"
                    }
                }),
            ),
            with(
                process(20, 1, 4, "chrome", 0.),
                json!({
                    "description": "Other Browser",
                    "appWindow": true,
                    "subprocess": {"role": "browser"}
                }),
            ),
            with(
                process(21, 20, 5, "chrome", 0.),
                json!({
                    "description": "Other Browser",
                    "subprocess": {"role": "extension"}
                }),
            ),
            process(1, 0, 1, "launcher", 0.),
            with(
                process(30, 1, 6, "msedgewebview2", 0.),
                json!({
                    "webView": {"browserPid": 30, "hostName": "Contoso", "role": "renderer"},
                    "subprocess": {
                        "workUnits": [{"kind": 1005, "title": "Embedded document"}]
                    }
                }),
            ),
            with(
                process(31, 999, 7, "msedgewebview2", 0.),
                json!({
                    "webView": {"browserPid": 31, "hostName": "Orphan", "role": "renderer"},
                    "subprocess": {
                        "workUnits": [{"kind": 1005, "title": "Orphaned document"}]
                    }
                }),
            ),
        ]);

        // Apps view: group header stays the browser name; expanded children show tasks/roles.
        let group_key = app_key(&snapshot.processes, &snapshot.processes[0]);
        let chrome_key = app_key(&snapshot.processes, &snapshot.processes[3]);
        let launcher_key = app_key(&snapshot.processes, &snapshot.processes[5]);
        let expanded: HashSet<String> =
            [group_key.clone(), chrome_key.clone(), launcher_key].into();
        let rows = listed(&snapshot, ProcessView::Apps, ProcessColumn::Pid, &expanded);
        let by_pid = |pid: u32| {
            rows.iter()
                .find(|r| r.member_count() == 1 && r.pid() == Some(pid))
                .unwrap()
        };
        let header = rows.iter().find(|r| r.key == group_key).unwrap();
        assert_eq!(header.title, "Contoso Browser");
        assert_eq!(by_pid(10).title, "Browser");
        assert_eq!(by_pid(10).detail, "msedge.exe");
        assert!(by_pid(11).title.contains("Tab: Docs"));
        assert!(by_pid(11).title.contains("+1"));
        assert_eq!(by_pid(12).title, "Extension: Contoso Adblock");
        assert_eq!(by_pid(12).detail, "msedge.exe");
        assert_ne!(by_pid(21).title, "chrome.exe");
        assert_eq!(by_pid(21).detail, "chrome.exe");
        // Hosted WebView2 unfolds under its launcher; orphaned WebView2 stays a lone row.
        assert_eq!(by_pid(30).title, "Embedded document");
        assert_eq!(by_pid(30).detail, "msedgewebview2.exe");
        assert!(by_pid(31).detail.contains("Orphaned document"));

        // Both kinds of host keep the app name under a launcher.
        let tree_expanded: HashSet<String> = ["1:1".into(), "10:1".into(), "20:4".into()].into();
        let hosted = HashMap::new();
        let none = HashSet::new();
        let tree = process_rows(
            &snapshot,
            ProcessOptions {
                mode: ProcessView::Tree,
                query: "",
                sort: ProcessColumn::Pid,
                descending: false,
                expanded: &none,
                search_folds: &none,
                tree_expanded: &tree_expanded,
                sections: &none,
                hosted: &hosted,
                visibility: None,
                featured: None,
                users: None,
                user_folds: &none,
                type_grouping: TypeGrouping::Auto,
                open: false,
            },
        );
        let t_by_pid = |pid: u32| tree.iter().find(|r| r.pid() == Some(pid)).unwrap();
        assert_eq!(t_by_pid(10).depth, 1);
        assert_eq!(t_by_pid(20).depth, 1);
        assert_eq!(t_by_pid(10).title, "Contoso Browser");
        assert!(t_by_pid(10).detail.contains("Browser"));
        assert_eq!(t_by_pid(12).title, "Extension: Contoso Adblock");
        assert_eq!(t_by_pid(12).detail, "msedge.exe");
        assert_eq!(t_by_pid(20).title, "Other Browser");
        assert_ne!(t_by_pid(21).title, "Other Browser");
        assert_eq!(t_by_pid(21).detail, "chrome.exe");

        // List view: non-host Work Units surface directly; browser host & fallback role keep browser title.
        let flat = listed(&snapshot, ProcessView::List, ProcessColumn::Pid, &none);
        let f_by_pid = |pid: u32| flat.iter().find(|r| r.pid() == Some(pid)).unwrap();
        assert_eq!(f_by_pid(10).title, "Contoso Browser");
        assert_eq!(f_by_pid(12).title, "Extension: Contoso Adblock");
        assert_eq!(f_by_pid(21).title, "Other Browser");
        assert!(f_by_pid(21).detail.starts_with("chrome.exe · "));

        // Search finds secondary Work Units (not just the first) and unfolds the group.
        let found = searched(&snapshot, "cdn.example", &none);
        let found_keys = keys(&found);
        assert!(found_keys.contains(&"11:2"), "{found_keys:?}");
        assert!(!found_keys.contains(&"12:3"), "{found_keys:?}");

        // Width measurement (`open: true`) skips dynamic Work Unit titles.
        let measured = process_rows(
            &snapshot,
            ProcessOptions {
                mode: ProcessView::Apps,
                query: "",
                sort: ProcessColumn::Pid,
                descending: false,
                expanded: &none,
                search_folds: &none,
                tree_expanded: &none,
                sections: &none,
                hosted: &hosted,
                visibility: None,
                featured: None,
                users: None,
                user_folds: &none,
                type_grouping: TypeGrouping::Auto,
                open: true,
            },
        );
        assert!(
            measured
                .iter()
                .all(|r| !r.title.contains("Extension: Contoso Adblock")
                    && !r.detail.contains("Embedded document"))
        );
    }

    #[test]
    fn structured_field_queries_filter_processes_and_combine_with_and_or() {
        let mut p1 = process(10068, 100, 1, "chrome", 5.);
        p1["path"] = json!(r"C:\Program Files\Chrome\chrome.exe");
        p1["commandLine"] = json!(r#""chrome.exe" --type=gpu-process --port 4200"#);
        p1["company"] = json!("Contoso");
        p1["architecture"] = json!("x64");
        p1["elevated"] = json!(false);
        p1["sessionId"] = json!(1);

        let mut p2 = process(10069, 10068, 2, "chrome", 2.);
        p2["path"] = json!(r"C:\Program Files\Chrome\chrome.exe");
        p2["commandLine"] = json!(r#""chrome.exe" --type=renderer"#);
        p2["company"] = json!("Contoso");
        p2["architecture"] = json!("x64");
        p2["elevated"] = json!(false);
        p2["sessionId"] = json!(1);
        p2["efficiency"] = json!(true);

        let mut p3 = process(2048, 4, 3, "svchost", 1.);
        p3["path"] = json!(r"C:\Windows\System32\svchost.exe");
        p3["company"] = json!("Microsoft");
        p3["architecture"] = json!("x64");
        p3["elevated"] = json!(true);
        p3["sessionId"] = json!(0);

        let snapshot: Arc<Snapshot> = Arc::new(
            serde_json::from_value(json!({
                "processes": [p1, p2, p3],
                "sessions": [{
                    "id": 1,
                    "user": "Alice",
                    "domain": "WORKSTATION",
                    "current": true,
                    "disconnected": false
                }],
                "windows": [{
                    "pid": 10068,
                    "handle": 100,
                    "title": "Design Review"
                }]
            }))
            .unwrap(),
        );
        let pids = |mode, query| -> Vec<u32> {
            searched_in(&snapshot, mode, query)
                .iter()
                .filter_map(Row::pid)
                .collect()
        };

        // Prefix PID filter isolates a single member even inside an app group.
        assert_eq!(pids(ProcessView::List, "pid:10068"), [10068]);
        assert_eq!(pids(ProcessView::List, "pid:100"), [10068, 10069]);
        let app_rows = searched_in(&snapshot, ProcessView::Apps, "pid:10068");
        let app_member_pids: Vec<u32> = app_rows
            .iter()
            .filter(|r| r.depth > 0)
            .filter_map(Row::pid)
            .collect();
        assert_eq!(app_member_pids, [10068]);

        // Field + fuzzy term (AND), plus `|` (OR).
        assert_eq!(pids(ProcessView::List, "company:contoso renderer"), [10069]);
        assert_eq!(
            pids(ProcessView::List, "pid:10068 | elevated:true"),
            [10068, 2048]
        );
        assert_eq!(pids(ProcessView::List, "ppid:10068"), [10069]);
        assert_eq!(pids(ProcessView::List, "cmd:4200"), [10068]);
        assert_eq!(pids(ProcessView::List, "win:design"), [10068]);
        assert_eq!(pids(ProcessView::List, "design"), [10068]);
        assert_eq!(pids(ProcessView::Tree, "design"), [10068]);
        assert_eq!(pids(ProcessView::Tree, "pid:10069"), [10068, 10069]);
        assert_eq!(pids(ProcessView::List, "user:alice"), [10068, 10069]);
        assert_eq!(pids(ProcessView::List, "user:system"), [2048]);
        assert_eq!(pids(ProcessView::List, "status:efficiency"), [10069]);

        // Plain path with colon falls back to normal search.
        assert_eq!(pids(ProcessView::List, r"C:\Windows\System32"), [2048]);

        // Incomplete field leaves list unfiltered.
        assert_eq!(pids(ProcessView::List, "pid:").len(), 3);
    }

    #[test]
    fn search_auto_expanded_apps_can_be_folded_and_reexpanded() {
        let mut browser = process(20, 1, 2, "browser", 2.);
        browser["description"] = json!("Contoso Browser");
        browser["appWindow"] = json!(true);
        let mut console = process(30, 1, 4, "console", 1.);
        console["description"] = json!("Management Console");
        console["appWindow"] = json!(true);
        let snapshot = windowed(
            &[browser, process(21, 20, 3, "browser", 1.), console],
            &[
                (20, 0x20, "Contoso Browser - Start"),
                (30, 0x30, "Task Scheduler"),
            ],
        );
        let browser_key = app_key(&snapshot.processes, &snapshot.processes[0]);
        let console_key = "30:4".to_owned();
        let none = HashSet::new();
        let hosted = HashMap::new();
        let run = |query: &str,
                   expanded: &HashSet<String>,
                   search_folds: &HashSet<String>,
                   open: bool| {
            process_rows(
                &snapshot,
                ProcessOptions {
                    mode: ProcessView::Apps,
                    query,
                    sort: ProcessColumn::Cpu,
                    descending: true,
                    expanded,
                    search_folds,
                    tree_expanded: &none,
                    sections: &none,
                    hosted: &hosted,
                    visibility: None,
                    featured: None,
                    users: None,
                    user_folds: &none,
                    type_grouping: TypeGrouping::Auto,
                    open,
                },
            )
        };

        // 1. Multi-process app auto-expanded by a matching window title.
        let rows = run("contoso", &none, &none, false);
        assert!(rows[0].expanded);
        assert_eq!(rows.len(), 4);

        let folded_browser = HashSet::from([browser_key.clone()]);
        let rows = run("contoso", &none, &folded_browser, false);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].key, browser_key);
        assert!(!rows[0].expanded);

        // Re-expanding clears the search fold and adds to `expanded`.
        let rows = run("contoso", &folded_browser, &none, false);
        assert!(rows[0].expanded);
        assert_eq!(rows.len(), 4);

        // 2. Multi-process app auto-expanded by a partial member match.
        let rows = run("pid:21", &none, &none, false);
        assert!(rows[0].expanded);
        assert_eq!(rows.len(), 2);

        let rows = run("pid:21", &none, &folded_browser, false);
        assert_eq!(rows.len(), 1);
        assert!(!rows[0].expanded);

        // 3. Single-process windowed app auto-expanded by a matching window title.
        let rows = run("scheduler", &none, &none, false);
        assert!(rows[0].expanded);
        assert_eq!(keys(&rows), [console_key.as_str(), "w:48"]);

        let folded_console = HashSet::from([console_key.clone()]);
        let rows = run("scheduler", &none, &folded_console, false);
        assert_eq!(keys(&rows), [console_key.as_str()]);
        assert!(!rows[0].expanded);

        let rows = run("scheduler", &folded_console, &none, false);
        assert!(rows[0].expanded);
        assert_eq!(keys(&rows), [console_key.as_str(), "w:48"]);

        // 4. Column width measurement (`open: true`) still expands groups.
        let rows = run("contoso", &none, &folded_browser, true);
        assert!(rows[0].expanded);
    }

    #[test]
    fn search_folds_persist_across_single_and_multi_process_transitions() {
        let mut main_proc = process(20, 1, 2, "browser", 2.);
        main_proc["description"] = json!("Contoso Browser");
        main_proc["appWindow"] = json!(true);
        let child_proc = process(21, 20, 3, "browser", 1.);
        let single_snapshot = windowed(
            std::slice::from_ref(&main_proc),
            &[(20, 0x20, "Contoso Browser - Start")],
        );
        let multi_snapshot = windowed(
            &[main_proc, child_proc],
            &[(20, 0x20, "Contoso Browser - Start")],
        );
        let single_key = "20:2".to_owned();
        let group_key = app_key(&multi_snapshot.processes, &multi_snapshot.processes[0]);
        let none = HashSet::new();
        let hosted = HashMap::new();
        let run = |snap: &Arc<Snapshot>, query: &str, search_folds: &HashSet<String>| {
            process_rows(
                snap,
                ProcessOptions {
                    mode: ProcessView::Apps,
                    query,
                    sort: ProcessColumn::Cpu,
                    descending: true,
                    expanded: &none,
                    search_folds,
                    tree_expanded: &none,
                    sections: &none,
                    hosted: &hosted,
                    visibility: None,
                    featured: None,
                    users: None,
                    user_folds: &none,
                    type_grouping: TypeGrouping::Auto,
                    open: false,
                },
            )
        };

        // 1 -> N: a single-process row folded under its process key stays
        // folded when a child process joins and promotes it to an app group.
        let single_fold = HashSet::from([single_key.clone()]);
        let rows = run(&single_snapshot, "contoso", &single_fold);
        assert_eq!(rows.len(), 1);
        assert!(!rows[0].expanded);
        let rows = run(&multi_snapshot, "contoso", &single_fold);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].key, group_key);
        assert!(!rows[0].expanded);

        // N -> 1: a multi-process group folded under its group key stays
        // folded when the child exits and the row shrinks to one process.
        let group_fold = HashSet::from([group_key]);
        let rows = run(&multi_snapshot, "contoso", &group_fold);
        assert_eq!(rows.len(), 1);
        assert!(!rows[0].expanded);
        let rows = run(&single_snapshot, "contoso", &group_fold);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].key, single_key);
        assert!(!rows[0].expanded);
    }
}
