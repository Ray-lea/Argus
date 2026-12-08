use std::cmp::Ordering;
use std::collections::{BTreeMap, HashMap, HashSet};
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
            // `hosted` is keyed by Windows PIDs; a WSL PID is a different
            // namespace and must not borrow a Windows service host's names.
            let Some(p) = row.primary_process().filter(|p| p.wsl_distro.is_none()) else {
                continue;
            };
            let Some(names) = options.hosted.get(&u64::from(p.pid)) else {
                continue;
            };
            if !names.is_empty() && p.name.eq_ignore_ascii_case("svchost.exe") {
                row.detail = p.name.as_ref().to_owned();
            } else if !(options.mode == ProcessView::Apps && row.depth == 0) {
                row.detail = summarize_services(names);
            }
        }
    }
    rows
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
    let query = crate::search_fold::fold(options.query.trim());
    let numeric = !query.is_empty() && query.bytes().all(|b| b.is_ascii_digit());
    let matches = |p: &ProcessRow| {
        let contains = |value: &str| super::contains_folded(value, &query);
        query.is_empty()
            || (numeric && super::pid_starts_with(p.pid, &query))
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
        ProcessView::Apps => {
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
                    && !super::contains_folded(&label, &query)
                    && !super::contains_folded(name, &query)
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
        ProcessView::Tree => {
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
        ProcessView::List => {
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
        let mut buckets: [Vec<Row>; 3] = Default::default();
        for row in top {
            let app = row.members().any(|p| p.app_window);
            let slot = if app {
                0
            } else if row.members().all(|p| p.windows_process) {
                2
            } else {
                1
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

/// How penetrated WSL 2 processes for a distribution are displayed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum WslDisplayMode {
    #[default]
    VmmemOnly,
    UnderVmmem,
    Standalone,
}

/// Effective WSL process display policy derived from user settings.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WslViewPolicy {
    pub default: WslDisplayMode,
    pub overrides: HashMap<String, WslDisplayMode>,
}

impl WslViewPolicy {
    pub fn mode_for(&self, distro: &str) -> WslDisplayMode {
        self.overrides.get(distro).copied().unwrap_or(self.default)
    }

    pub fn any_visible(&self) -> bool {
        self.default != WslDisplayMode::VmmemOnly
            || self
                .overrides
                .values()
                .any(|&mode| mode != WslDisplayMode::VmmemOnly)
    }
}

/// The row key of a distribution's group under `vmmemWSL`.
pub fn wsl_group_key(distro: &str) -> String {
    format!("{WSL_GROUP_PREFIX}{distro}")
}

/// The distribution a row key names the group of.
pub fn wsl_group_distro(key: &str) -> Option<&str> {
    key.strip_prefix(WSL_GROUP_PREFIX)
}

const WSL_GROUP_PREFIX: &str = "wsl-distro:";

fn is_vmmem_row(row: &Row) -> bool {
    row.section.is_none()
        && row.primary_process().is_some_and(|p| {
            p.wsl_distro.is_none()
                && (p.name.eq_ignore_ascii_case("vmmemWSL") || p.name.eq_ignore_ascii_case("vmmem"))
        })
}

fn wsl_matches_query(p: &ProcessRow, query: &str) -> bool {
    if query.is_empty() {
        return true;
    }
    super::contains_folded(&p.name, query)
        || p.description
            .as_deref()
            .is_some_and(|d| super::contains_folded(d, query))
        || p.path
            .as_deref()
            .is_some_and(|path| super::contains_folded(path, query))
        || p.facts
            .command_line
            .as_deref()
            .is_some_and(|cmd| super::contains_folded(cmd, query))
        || p.wsl_distro
            .as_deref()
            .is_some_and(|d| super::contains_folded(d, query))
        || super::pid_starts_with(p.pid, query)
}

fn build_wsl_process_row(snapshot: &Arc<Snapshot>, idx: u32, depth: usize, nested: bool) -> Row {
    let p = snapshot
        .process_at(idx)
        .expect("wsl process index out of bounds");
    let title = p.name.as_ref().to_owned();
    let detail = p
        .description
        .as_deref()
        .map(ToOwned::to_owned)
        .unwrap_or_default();
    let sort_name = collation::key(&title);
    let mut row = Row::new_process(Arc::clone(snapshot), idx, depth, title, detail, sort_name);
    row.nested = nested;
    row
}

fn build_wsl_tree_rows(
    snapshot: &Arc<Snapshot>,
    indices: &[u32],
    base_depth: usize,
    nested: bool,
    compare: &impl Fn(&Row, &Row) -> Ordering,
    out: &mut Vec<Row>,
) {
    let mut pid_to_idx: HashMap<u32, u32> = HashMap::with_capacity(indices.len());
    for &idx in indices {
        if let Some(p) = snapshot.process_at(idx) {
            pid_to_idx.insert(p.pid, idx);
        }
    }
    let mut children_map: HashMap<u32, Vec<u32>> = HashMap::new();
    let mut roots: Vec<u32> = Vec::new();
    for &idx in indices {
        let Some(p) = snapshot.process_at(idx) else {
            continue;
        };
        if p.ppid != 0 && p.ppid != p.pid && pid_to_idx.contains_key(&p.ppid) {
            children_map.entry(p.ppid).or_default().push(idx);
        } else {
            roots.push(idx);
        }
    }

    struct Walk<'a, C> {
        snapshot: &'a Arc<Snapshot>,
        nested: bool,
        children_map: &'a HashMap<u32, Vec<u32>>,
        compare: &'a C,
        visited: HashSet<u32>,
    }

    impl<C: Fn(&Row, &Row) -> Ordering> Walk<'_, C> {
        fn emit(&mut self, list: &[u32], depth: usize, out: &mut Vec<Row>) {
            let mut rows: Vec<(u32, Row)> = list
                .iter()
                .filter_map(|&idx| {
                    let p = self.snapshot.process_at(idx)?;
                    if !self.visited.insert(p.pid) {
                        return None;
                    }
                    let row = build_wsl_process_row(self.snapshot, idx, depth, self.nested);
                    Some((p.pid, row))
                })
                .collect();
            rows.sort_by(|a, b| (self.compare)(&a.1, &b.1));
            for (pid, row) in rows {
                out.push(row);
                if let Some(kids) = self.children_map.get(&pid) {
                    self.emit(kids, depth + 1, out);
                }
            }
        }
    }

    Walk {
        snapshot,
        nested,
        children_map: &children_map,
        compare,
        visited: HashSet::with_capacity(indices.len()),
    }
    .emit(&roots, base_depth, out);
}

/// Whether the row `key` is unfolded: by the set of the view shown, the one
/// folding the row changes.
fn is_expanded(key: &str, options: &ProcessOptions<'_>, searching: bool) -> bool {
    let unfolded = if options.mode == ProcessView::Tree {
        options.tree_expanded
    } else {
        options.expanded
    };
    options.open || searching || unfolded.contains(key)
}

/// What every distro group of one `apply_wsl_rows` pass shares.
struct DistroGroups<'a, 'o, C> {
    snapshot: &'a Arc<Snapshot>,
    options: &'a ProcessOptions<'o>,
    searching: bool,
    compare: &'a C,
}

impl<C: Fn(&Row, &Row) -> Ordering> DistroGroups<'_, '_, C> {
    fn emit(
        &self,
        under_vmmem: &BTreeMap<String, Vec<u32>>,
        base_depth: usize,
        nested: bool,
        out: &mut Vec<Row>,
    ) {
        let Self {
            snapshot,
            options,
            searching,
            compare,
        } = *self;
        for (distro, indices) in under_vmmem {
            let key = wsl_group_key(distro);
            let expanded = is_expanded(&key, options, searching);
            let mut group = Row::process_group(
                snapshot,
                indices.clone(),
                GroupKind::App,
                key,
                distro.clone(),
                "WSL".to_owned(),
            );
            group.depth = base_depth;
            group.nested = nested;
            group.expandable = true;
            group.expanded = expanded;
            out.push(group);

            if expanded {
                if options.mode == ProcessView::Tree && !searching {
                    build_wsl_tree_rows(snapshot, indices, base_depth + 1, nested, compare, out);
                } else {
                    let mut rows: Vec<Row> = indices
                        .iter()
                        .map(|&idx| build_wsl_process_row(snapshot, idx, base_depth + 1, nested))
                        .collect();
                    rows.sort_by(compare);
                    out.extend(rows);
                }
            }
        }
    }
}

/// Integrates penetrated WSL 2 processes into the already-built Windows
/// process rows according to `policy`, without modifying Windows section or
/// host totals.
pub fn apply_wsl_rows(
    rows: Vec<Row>,
    snapshot: &Arc<Snapshot>,
    options: &ProcessOptions<'_>,
    policy: &WslViewPolicy,
) -> Vec<Row> {
    if snapshot.wsl_processes.is_empty() || !policy.any_visible() {
        return rows;
    }

    let query = crate::search_fold::fold(options.query.trim());
    let searching = !query.is_empty();
    let base = snapshot.processes.len() as u32;
    let mut under_vmmem: BTreeMap<String, Vec<u32>> = BTreeMap::new();
    let mut standalone: Vec<u32> = Vec::new();

    for (offset, p) in snapshot.wsl_processes.iter().enumerate() {
        let Some(distro) = p.wsl_distro.as_deref() else {
            continue;
        };
        if !wsl_matches_query(p, &query) {
            continue;
        }
        // The hiding rules, while they are on, hide Linux processes by name
        // like any other, listed on their own or in a distribution's group.
        if options
            .visibility
            .is_some_and(|rules| rules.hides_process(p))
        {
            continue;
        }
        let idx = base + offset as u32;
        match policy.mode_for(distro) {
            WslDisplayMode::VmmemOnly => {}
            WslDisplayMode::UnderVmmem => {
                under_vmmem.entry(distro.to_owned()).or_default().push(idx);
            }
            WslDisplayMode::Standalone => standalone.push(idx),
        }
    }

    if under_vmmem.is_empty() && standalone.is_empty() {
        return rows;
    }

    let compare = |a: &Row, b: &Row| compare_rows(a, b, options.sort, options.descending);
    let has_sections = rows.iter().any(|r| r.section.is_some());
    let groups = DistroGroups {
        snapshot,
        options,
        searching,
        compare: &compare,
    };

    let mut out = Vec::with_capacity(rows.len() + standalone.len() + under_vmmem.len() * 4);
    let mut attached_vmmem = false;

    for mut row in rows {
        if !attached_vmmem && !under_vmmem.is_empty() && is_vmmem_row(&row) {
            attached_vmmem = true;
            let expanded = is_expanded(&row.key, options, searching);
            let child_depth = row.depth + 1;
            let nested = row.nested;
            row.expandable = true;
            row.expanded = expanded;
            out.push(row);
            if expanded {
                groups.emit(&under_vmmem, child_depth, nested, &mut out);
            }
        } else {
            out.push(row);
        }
    }

    // When searching for a Linux process, `vmmemWSL` itself may not match the
    // query; still surface the matching distro groups.
    if !attached_vmmem && !under_vmmem.is_empty() && searching {
        groups.emit(&under_vmmem, 0, false, &mut out);
    }

    if !standalone.is_empty() {
        let mut extra: Vec<Row> = standalone
            .iter()
            .map(|&idx| build_wsl_process_row(snapshot, idx, 0, false))
            .collect();
        extra.sort_by(&compare);
        if !has_sections && options.mode != ProcessView::Tree {
            // Merge into the flat order when no category/user sections exist.
            // Only top-level rows take part: an unfolded row keeps the rows
            // drawn under it (an app's processes, `vmmemWSL`'s distro groups).
            out = merge_top_level(out, extra, &compare);
        } else {
            out.extend(extra);
        }
    }

    out
}

/// Merges the sorted top-level `extra` rows into `rows`, moving each top-level
/// row of `rows` together with the deeper rows that follow it.
fn merge_top_level(
    rows: Vec<Row>,
    extra: Vec<Row>,
    compare: &impl Fn(&Row, &Row) -> Ordering,
) -> Vec<Row> {
    let mut out = Vec::with_capacity(rows.len() + extra.len());
    let mut extra = extra.into_iter().peekable();
    let mut rows = rows.into_iter().peekable();
    while let Some(head) = rows.next() {
        while extra
            .peek()
            .is_some_and(|row| compare(row, &head) == Ordering::Less)
        {
            out.extend(extra.next());
        }
        let depth = head.depth;
        out.push(head);
        while let Some(child) = rows.next_if(|row| row.depth > depth) {
            out.push(child);
        }
    }
    out.extend(extra);
    out
}

#[cfg(test)]
mod tests {
    use std::collections::{HashMap, HashSet};
    use std::sync::Arc;

    use argus_core::sessions::LogonSession;
    use argus_core::{ProcessRow, Snapshot};
    use serde_json::{Value, json};

    use super::super::{ProcessOptions, Row, UserGroups, application_key};
    use super::{WslDisplayMode, WslViewPolicy, apply_wsl_rows, process_rows};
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
                tree_expanded: open,
                sections: &none,
                hosted: &hosted,
                visibility: None,
                users,
                user_folds: &none,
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
            process(401, 0, 6, "alpha", 1.),
            process(500, 0, 5, "beta", 0.5),
        ]);
        let group = application_key(&before.processes[0]);
        let open = HashSet::from([group.clone()]);
        let held = listed(&before, ProcessView::Apps, ProcessColumn::Cpu, &open);
        assert_eq!(keys(&held), [group.as_str(), "400:5", "401:6", "500:5"]);
        // The app's processes trade places as a new process starts that
        // sorts between the two apps.
        let after = snapshot(&[
            process(400, 0, 5, "alpha", 1.),
            process(401, 0, 6, "alpha", 3.),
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
        let group = application_key(&before.processes[0]);
        let open = HashSet::from([group.clone()]);
        let held = listed(&before, ProcessView::Apps, ProcessColumn::Cpu, &open);
        assert_eq!(keys(&held), ["70:1", "50:1"]);
        // A second process of the first app makes it a group, unfolded
        // since it was before, while the other app rises above it.
        let after = snapshot(&[
            process(70, 0, 1, "x", 5.),
            process(71, 0, 2, "x", 4.),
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
        windows["windowsProcess"] = json!(true);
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
    fn hiding_rules_and_unmeasured_rates_apply_to_wsl_rows() {
        let wsl = |pid: u32, distro: &str, unmeasured: u8| {
            json!({"pid": pid, "ppid": 0, "createTime": -1, "name": format!("p{pid}"),
                "instanceKey": format!("wsl:{distro}:{pid}:1"), "wslDistro": distro,
                "ioRead": 4096, "unmeasured": unmeasured})
        };
        let mut snap = Snapshot {
            processes: vec![
                serde_json::from_value(json!({"pid": 20, "createTime": 1, "name": "vmmemWSL"}))
                    .unwrap(),
            ],
            ..Default::default()
        };
        // I/O (flag 2) is unmeasured on the first sample of process 2.
        snap.wsl_processes = [wsl(1, "Under", 0), wsl(2, "Under", 2), wsl(3, "Alone", 0)]
            .iter()
            .map(|p| serde_json::from_value::<ProcessRow>(p.clone()).unwrap())
            .collect();
        let snap = Arc::new(snap);
        let open = HashSet::from(["20:1".to_owned(), super::wsl_group_key("Under")]);
        let none = HashSet::new();
        let hosted = HashMap::new();
        let rules = crate::visibility::Rules {
            keep: Default::default(),
            hide: ["p1".to_owned(), "p3".to_owned()].into(),
        };
        let policy = WslViewPolicy {
            default: WslDisplayMode::UnderVmmem,
            overrides: HashMap::from([("Alone".to_owned(), WslDisplayMode::Standalone)]),
        };
        let build = |visibility| {
            let options = ProcessOptions {
                mode: ProcessView::List,
                query: "",
                sort: ProcessColumn::Cpu,
                descending: true,
                expanded: &open,
                tree_expanded: &open,
                sections: &none,
                hosted: &hosted,
                visibility,
                users: None,
                user_folds: &none,
                open: false,
            };
            apply_wsl_rows(process_rows(&snap, options), &snap, &options, &policy)
        };
        let all = build(None);
        assert_eq!(
            keys(&all),
            [
                "wsl:Alone:3:1",
                "20:1",
                "wsl-distro:Under",
                "wsl:Under:1:1",
                "wsl:Under:2:1"
            ]
        );
        assert_eq!(all[3].metric(ProcessColumn::Io), Some(4096.));
        assert_eq!(all[4].metric(ProcessColumn::Io), None);
        // The group adds up what was measured.
        assert_eq!(all[2].metric(ProcessColumn::Io), Some(4096.));
        assert_eq!(
            keys(&build(Some(&rules))),
            ["20:1", "wsl-distro:Under", "wsl:Under:2:1"]
        );
        // Unfolded in the tree view only: the list view, whose own set
        // folding changes, shows the host row folded.
        let options = ProcessOptions {
            mode: ProcessView::List,
            query: "",
            sort: ProcessColumn::Cpu,
            descending: true,
            expanded: &none,
            tree_expanded: &open,
            sections: &none,
            hosted: &hosted,
            visibility: None,
            users: None,
            user_folds: &none,
            open: false,
        };
        let folded = apply_wsl_rows(process_rows(&snap, options), &snap, &options, &policy);
        assert_eq!(keys(&folded), ["wsl:Alone:3:1", "20:1"]);
        assert_eq!(super::wsl_group_distro(&all[2].key), Some("Under"));
        assert_eq!(super::wsl_group_distro("20:1"), None);
    }

    #[test]
    fn standalone_wsl_rows_merge_without_splitting_an_unfolded_vmmem_row() {
        let wsl = |pid: u32, distro: &str, cpu: f64| {
            json!({"pid": pid, "ppid": 0, "createTime": -1, "name": format!("p{pid}"),
                "instanceKey": format!("wsl:{distro}:{pid}:1"), "wslDistro": distro, "cpu": cpu})
        };
        let mut snap = Snapshot {
            processes: [
                process(10, 0, 1, "big", 9.),
                json!({"pid": 20, "ppid": 0, "createTime": 1, "name": "vmmemWSL", "cpu": 5.}),
                process(30, 0, 1, "small", 1.),
            ]
            .iter()
            .map(|p| serde_json::from_value::<ProcessRow>(p.clone()).unwrap())
            .collect(),
            ..Default::default()
        };
        snap.wsl_processes = [
            wsl(1, "Under", 8.),
            wsl(2, "Under", 0.5),
            wsl(3, "Alone", 4.),
            wsl(4, "Alone", 0.1),
        ]
        .iter()
        .map(|p| serde_json::from_value::<ProcessRow>(p.clone()).unwrap())
        .collect();
        let snap = Arc::new(snap);
        let open = HashSet::from(["20:1".to_owned(), "wsl-distro:Under".to_owned()]);
        let none = HashSet::new();
        let hosted = HashMap::new();
        let options = ProcessOptions {
            mode: ProcessView::List,
            query: "",
            sort: ProcessColumn::Cpu,
            descending: true,
            expanded: &open,
            tree_expanded: &open,
            sections: &none,
            hosted: &hosted,
            visibility: None,
            users: None,
            user_folds: &none,
            open: false,
        };
        let policy = WslViewPolicy {
            default: WslDisplayMode::VmmemOnly,
            overrides: HashMap::from([
                ("Under".to_owned(), WslDisplayMode::UnderVmmem),
                ("Alone".to_owned(), WslDisplayMode::Standalone),
            ]),
        };
        let rows = apply_wsl_rows(process_rows(&snap, options), &snap, &options, &policy);
        assert_eq!(
            keys(&rows),
            [
                "10:1",
                "20:1",
                "wsl-distro:Under",
                "wsl:Under:1:1",
                "wsl:Under:2:1",
                "wsl:Alone:3:1",
                "30:1",
                "wsl:Alone:4:1",
            ]
        );
        let parents = parents(&rows);
        assert_eq!(parents["wsl-distro:Under"], Some("20:1"));
        assert_eq!(parents["wsl:Under:1:1"], Some("wsl-distro:Under"));
        assert_eq!(parents["wsl:Alone:3:1"], None);
    }
}
