//! Renderer-independent view state and deterministic process identity/grouping.
use crate::collation::{self, SortKey};
use crate::columns::{Format, ProcessColumn};
use crate::cores;
use crate::gpu_usage::GpuUsage;
use crate::views::ProcessView;
use argus_core::actions::CoreLimits;
use argus_core::app_windows::TaskbarWindow;
use argus_core::connections::Connection;
use argus_core::hardware::DiskStats;
use argus_core::services::ServiceInfo;
use argus_core::startup::StartupItem;
use argus_core::{ProcessRow, Snapshot, SubprocessRole, WebViewRole};
use serde_json::Value;
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
mod app_keys;
mod core_grid;
mod power_chart;
mod process_rows;
mod process_tree;
mod sensor_layout;
mod timeline;
mod type_grouping;
mod user_groups;
pub use app_keys::{AppKeys, app_key, lead_order};
pub use core_grid::{CoreArrangement, CoreCaption, CoreGrid, core_grid_columns};
pub use power_chart::{PowerChart, PowerLine};
pub use process_rows::{
    AppCounts, ProcessListing, process_listing, process_rows, scoped_key, split_scope,
    summarize_services, window_key,
};
pub use process_tree::tree_parents;
pub use sensor_layout::{
    PresentedCpuSensors, PresentedLimit, PresentedMetric, SensorFieldMask, sensor_group_rows,
};
pub use timeline::{CPU_TEMPERATURE_SERIES, SeriesKey, Timeline, battery_power, cpu_temperature};
pub use type_grouping::{TYPE_GROUPING, TypeGrouping};
pub use user_groups::{
    USER_FOLDS, USER_GROUPING, USER_SECTION, UserGroup, UserGrouping, UserGroups, UserHeading,
};

pub fn number(value: &Value, key: &str) -> f64 {
    value.get(key).and_then(Value::as_f64).unwrap_or(0.)
}
pub fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value.get(key).and_then(Value::as_str).unwrap_or("")
}
/// Match the rule engine's Unicode lowercase comparison for executable names.
pub fn same_executable_name(left: &str, right: &str) -> bool {
    if left.is_ascii() && right.is_ascii() {
        left.eq_ignore_ascii_case(right)
    } else {
        left.to_lowercase() == right.to_lowercase()
    }
}

/// Case-insensitive substring match against a `needle` already folded with
/// [`crate::search_fold::fold`], avoiding heap allocation when both strings
/// are ASCII.
pub fn contains_folded(haystack: &str, needle: &str) -> bool {
    crate::search_fold::contains(haystack, needle)
}

/// Whether the process list shows `process` at all, search aside: neither
/// hidden by the visibility rules nor left out by the featured filter.
pub(crate) fn shown_process(options: &ProcessOptions<'_>, process: &ProcessRow) -> bool {
    options
        .visibility
        .is_none_or(|rules| !rules.hides_process(process))
        && options
            .featured
            .is_none_or(|featured| featured.features(process))
}

/// Lives with the search terms that use it (`search_fold::Query::finds_pid`),
/// which this module depends on rather than the other way round.
pub use crate::search_fold::pid_starts_with;

pub fn boolean(value: &Value, key: &str) -> bool {
    value.get(key).and_then(Value::as_bool).unwrap_or(false)
}

/// A whole-machine disk rate is unknown if any present disk lacks counters.
pub fn disk_rate(disks: &[DiskStats]) -> Option<f64> {
    if disks.is_empty() {
        return None;
    }
    disks.iter().try_fold(0., |sum, disk| {
        Some(sum + disk.read? as f64 + disk.write? as f64)
    })
}

pub fn values(value: &Value) -> &[Value] {
    value.as_array().map(Vec::as_slice).unwrap_or_default()
}
/// The priority class a process's base priority stands for. Windows also
/// gives some system processes base priorities between the classes (9 for
/// services.exe, 11 for smss.exe): those match no class.
pub fn priority_class(process: &ProcessRow) -> Option<&'static str> {
    let base = i64::from(process.base_priority);
    PRIORITY_CLASSES
        .iter()
        .find(|(value, _)| *value == base)
        .map(|(_, class)| *class)
}

/// A priority class: the base priority it gives, and its name.
pub type PriorityClass = (i64, &'static str);

/// The priority classes by the base priority each gives.
pub const PRIORITY_CLASSES: [PriorityClass; 6] = [
    (4, "idle"),
    (6, "belowNormal"),
    (8, "normal"),
    (10, "aboveNormal"),
    (13, "high"),
    (24, "realtime"),
];

/// The classes either side of a base priority that matches none.
pub fn priority_neighbours(base: i64) -> (Option<PriorityClass>, Option<PriorityClass>) {
    let below = PRIORITY_CLASSES
        .iter()
        .rev()
        .find(|(value, _)| *value < base);
    let above = PRIORITY_CLASSES.iter().find(|(value, _)| *value > base);
    (below.copied(), above.copied())
}

pub fn identity(p: &ProcessRow) -> String {
    if let Some(key) = p.instance_key.as_deref() {
        return key.to_owned();
    }
    format!("{}:{}", p.pid, p.create_time.0)
}

pub fn parent_predates(parent: &ProcessRow, child: &ProcessRow) -> bool {
    if let Some((parent, child)) = parent.sequence_number.zip(child.sequence_number) {
        return parent <= child;
    }
    parent.create_time.0 >= 0 && child.create_time.0 >= 0 && parent.create_time <= child.create_time
}

pub fn normalized_image_path(path: &str) -> String {
    let bytes = path.as_bytes();
    let is_sep = |b: u8| b == b'\\' || b == b'/';
    let has_extended = bytes.len() >= 4
        && is_sep(bytes[0])
        && is_sep(bytes[1])
        && bytes[2] == b'?'
        && is_sep(bytes[3]);
    let (lead, rest) = if has_extended
        && bytes.len() >= 8
        && bytes[4..7].eq_ignore_ascii_case(b"unc")
        && is_sep(bytes[7])
    {
        (r"\\", &path[8..])
    } else if has_extended {
        ("", &path[4..])
    } else {
        ("", path)
    };
    let mut out = String::with_capacity(lead.len() + rest.len());
    out.push_str(lead);
    if rest.is_ascii() {
        for b in rest.bytes() {
            out.push(if b == b'/' {
                '\\'
            } else {
                char::from(b.to_ascii_lowercase())
            });
        }
    } else {
        for ch in rest.chars() {
            if ch == '/' {
                out.push('\\');
            } else {
                out.extend(ch.to_lowercase());
            }
        }
    }
    out
}
/// "WebView2: <host app>" for a WebView2 process, from the app that hosts it.
fn web_title(p: &ProcessRow) -> Option<String> {
    let web = p.web_view.as_deref()?;
    let host = web
        .host_description
        .as_deref()
        .filter(|host| !host.is_empty())
        .or_else(|| web.host_name.as_deref().filter(|host| !host.is_empty()))?;
    Some(argus_core::tr!("processes.webView.host", name = host))
}
/// A process's own title: its WebView2 host, its description, or its name.
pub fn title(p: &ProcessRow) -> String {
    web_title(p).unwrap_or_else(
        || match p.description.as_deref().filter(|d| !d.is_empty()) {
            Some(description) => description.to_owned(),
            None => p.name.as_ref().to_owned(),
        },
    )
}
pub(super) fn web_role(p: &ProcessRow) -> Option<String> {
    let web = p.web_view.as_deref()?;
    if matches!(web.role, WebViewRole::Unknown) {
        return None;
    }
    Some(argus_core::i18n::text(&format!(
        "processes.webView.role.{}",
        web.role.as_str()
    )))
}
/// Localized label for a command-line inferred subprocess role.
pub fn subprocess_role_text(role: SubprocessRole) -> Option<String> {
    let key = match role {
        SubprocessRole::Browser => "processes.webView.role.browser",
        SubprocessRole::Renderer => "processes.webView.role.renderer",
        SubprocessRole::Extension => "processes.subprocess.role.extension",
        SubprocessRole::Gpu => "processes.webView.role.gpu",
        SubprocessRole::Network => "processes.webView.role.network",
        SubprocessRole::Storage => "processes.webView.role.storage",
        SubprocessRole::Audio => "processes.webView.role.audio",
        SubprocessRole::Media => "processes.subprocess.role.media",
        SubprocessRole::Utility => "processes.webView.role.utility",
        SubprocessRole::Crashpad => "processes.webView.role.crashpad",
        SubprocessRole::Plugin => "processes.subprocess.role.plugin",
        SubprocessRole::Unknown => return None,
    };
    Some(argus_core::i18n::text(key))
}
/// Summary label for a subprocess: its primary Work Unit (with `+N` when more
/// share the same process), or its fallback command-line role.
pub fn subprocess_label(p: &ProcessRow) -> Option<String> {
    let sub = p.subprocess.as_deref()?;
    if let Some(first) = sub.work_units.first() {
        let extra = sub.work_units.len() - 1;
        return Some(if extra == 0 {
            first.title.as_ref().to_owned()
        } else {
            argus_core::tr!(
                "processes.subprocess.more",
                title = first.title.as_ref(),
                count = extra
            )
        });
    }
    sub.role.and_then(subprocess_role_text)
}
/// Fallback role label without dynamic Work Unit titles (used for column-width
/// measurement so long tab titles do not widen the Name column).
pub(super) fn subprocess_static_role(p: &ProcessRow) -> Option<String> {
    p.subprocess
        .as_deref()
        .and_then(|s| s.role)
        .and_then(subprocess_role_text)
}
/// The text beside a process titled by its executable name or WebView2 host.
pub(super) fn process_detail(p: &ProcessRow, for_width: bool) -> String {
    let label = if for_width {
        subprocess_static_role(p)
    } else {
        subprocess_label(p)
    };
    match label.or_else(|| web_role(p)) {
        Some(role) => format!("{} · {role}", p.name),
        None if web_title(p).is_some() => p.name.as_ref().to_owned(),
        None => p.description.as_deref().unwrap_or("").to_owned(),
    }
}
/// "Service Host: DNS Client" for a service host, which its description does not tell apart.
pub(super) fn service_title(p: &ProcessRow, hosted: &HashMap<u64, Vec<String>>) -> Option<String> {
    if !p.name.eq_ignore_ascii_case("svchost.exe") {
        return None;
    }
    let names = hosted
        .get(&u64::from(p.pid))
        .filter(|names| !names.is_empty())?;
    Some(argus_core::tr!(
        "processes.serviceHost",
        names = summarize_services(names)
    ))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SectionKind {
    Apps,
    Background,
    Windows,
    User,
}

impl SectionKind {
    /// The category a row of these processes goes under when the list is
    /// sorted by name, as Task Manager files it: an app if any is one
    /// (`ProcessRow::in_apps`); Windows if every process but the WebView2
    /// an app started is one Task Manager lists as Windows'
    /// (`ProcessRow::windows_core`); otherwise background.
    pub fn of<'a>(members: impl IntoIterator<Item = &'a ProcessRow>) -> Self {
        let mut windows = None;
        for p in members {
            if p.in_apps() {
                return Self::Apps;
            }
            if p.web_view.is_none() {
                windows = Some(windows.unwrap_or(true) && p.windows_core);
            }
        }
        if windows == Some(true) {
            Self::Windows
        } else {
            Self::Background
        }
    }

    pub const fn key(self) -> &'static str {
        match self {
            Self::Apps => "apps",
            Self::Background => "background",
            Self::Windows => "windows",
            Self::User => USER_SECTION,
        }
    }
}

/// Why a row is one of Task Manager's apps (`Row::app_mark`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppMark {
    /// One of its processes owns a taskbar window.
    Windows,
    /// A packaged app listed in Start that Windows has suspended in the
    /// background, its window taken away.
    Suspended,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GroupKind {
    App,
    Section {
        kind: SectionKind,
        entry_count: usize,
        by_app: bool,
    },
}

#[derive(Clone)]
pub enum RowKind {
    Process {
        snapshot: Arc<Snapshot>,
        index: u32,
    },
    ProcessGroup {
        snapshot: Arc<Snapshot>,
        indices: Vec<u32>,
        visible: Option<Vec<u32>>,
        group: GroupKind,
    },
    /// A taskbar window under its app's row (`Snapshot::windows[window]`),
    /// owned by `snapshot.processes[owner]`. It stands for no process: what
    /// acts on processes passes it by.
    Window {
        snapshot: Arc<Snapshot>,
        window: u32,
        owner: u32,
    },
    Service(Arc<ServiceInfo>),
    Startup(Arc<StartupItem>),
    Connection(Arc<Connection>),
    ConnectionGroup {
        pid: Option<u32>,
        /// The first owner supplies the icon even when actions need a single PID.
        icon_pid: Option<u32>,
        icon: Option<u32>,
        count: usize,
        app_key: String,
    },
}

pub struct RowMembers<'a> {
    processes: &'a [ProcessRow],
    indices: &'a [u32],
    pos: usize,
}

impl<'a> Iterator for RowMembers<'a> {
    type Item = &'a ProcessRow;

    fn next(&mut self) -> Option<Self::Item> {
        let idx = *self.indices.get(self.pos)? as usize;
        self.pos += 1;
        self.processes.get(idx)
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let rem = self.indices.len().saturating_sub(self.pos);
        (rem, Some(rem))
    }
}

impl ExactSizeIterator for RowMembers<'_> {}

#[derive(Clone)]
pub struct Row {
    pub key: String,
    pub kind: RowKind,
    pub title: String,
    /// The title's collation key; set where process lists are built.
    sort_name: SortKey,
    pub detail: String,
    pub depth: usize,
    pub expanded: bool,
    pub expandable: bool,
    pub section: Option<&'static str>,
    pub mark_key: Option<String>,
    /// The user's note and pin from the row marks.
    pub note: Option<String>,
    pub pinned: bool,
    /// An app group's or section's GPU usage, aggregated per physical engine;
    /// a process row reads its own.
    gpu: Option<GpuUsage>,
    /// The heading of a user's group (its `section` is `USER_SECTION`).
    pub user: Option<UserHeading>,
    /// Inside a user's group: drawn one step in from its heading.
    pub nested: bool,
}

impl Row {
    fn new_process(
        snapshot: Arc<Snapshot>,
        index: u32,
        depth: usize,
        title: String,
        detail: String,
        sort_name: SortKey,
    ) -> Self {
        let p = &snapshot.processes[index as usize];
        Self {
            key: identity(p),
            kind: RowKind::Process { snapshot, index },
            sort_name,
            title,
            detail,
            depth,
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

    fn empty_item(kind: RowKind, key: String, title: String) -> Self {
        Self {
            key,
            kind,
            title,
            sort_name: SortKey::default(),
            detail: String::new(),
            depth: 0,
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

    pub fn service(service: Arc<ServiceInfo>, key: String, title: String) -> Self {
        Self::empty_item(RowKind::Service(service), key, title)
    }

    pub fn startup(item: Arc<StartupItem>, key: String, title: String) -> Self {
        Self::empty_item(RowKind::Startup(item), key, title)
    }

    pub fn connection(conn: Arc<Connection>, key: String, title: String) -> Self {
        Self::empty_item(RowKind::Connection(conn), key, title)
    }

    pub fn connection_group(
        pid: Option<u32>,
        icon_pid: Option<u32>,
        icon: Option<u32>,
        count: usize,
        app_key: String,
        key: String,
        title: String,
    ) -> Self {
        Self::empty_item(
            RowKind::ConnectionGroup {
                pid,
                icon_pid,
                icon,
                count,
                app_key,
            },
            key,
            title,
        )
    }

    pub fn process_row(snapshot: Arc<Snapshot>, index: u32, depth: usize) -> Self {
        let p = &snapshot.processes[index as usize];
        let title = title(p);
        let detail = if title != p.name.as_ref() {
            p.name.as_ref().to_owned()
        } else {
            String::new()
        };
        Self::new_process(snapshot, index, depth, title, detail, SortKey::default())
    }

    pub fn process(
        snapshot: &Arc<Snapshot>,
        index: u32,
        key: String,
        title: String,
        detail: String,
    ) -> Self {
        let mut row = Self::new_process(
            Arc::clone(snapshot),
            index,
            0,
            title,
            detail,
            SortKey::default(),
        );
        row.key = key;
        row
    }

    pub fn process_group(
        snapshot: &Arc<Snapshot>,
        indices: Vec<u32>,
        group: GroupKind,
        key: String,
        title: String,
        detail: String,
    ) -> Self {
        let sort_name = collation::key(&title);
        Self {
            key,
            kind: RowKind::ProcessGroup {
                snapshot: Arc::clone(snapshot),
                indices,
                visible: None,
                group,
            },
            sort_name,
            title,
            detail,
            depth: 0,
            expanded: false,
            expandable: true,
            section: None,
            mark_key: None,
            note: None,
            pinned: false,
            gpu: None,
            user: None,
            nested: false,
        }
    }

    pub fn section(
        snapshot: &Arc<Snapshot>,
        indices: Vec<u32>,
        section: &'static str,
        title: String,
    ) -> Self {
        let kind = match section {
            "apps" => SectionKind::Apps,
            "background" => SectionKind::Background,
            "windows" => SectionKind::Windows,
            _ => SectionKind::User,
        };
        let entry_count = indices.len();
        let mut row = Self::process_group(
            snapshot,
            indices,
            GroupKind::Section {
                kind,
                entry_count,
                by_app: false,
            },
            format!("s:{section}"),
            title,
            String::new(),
        );
        row.section = Some(section);
        row
    }

    /// A process row of the process list, ordered by `title` when sorted by name.
    fn labeled(
        snapshot: Arc<Snapshot>,
        index: u32,
        depth: usize,
        title: String,
        detail: String,
    ) -> Self {
        let sort_name = collation::key(&title);
        Self::new_process(snapshot, index, depth, title, detail, sort_name)
    }

    pub fn primary_process(&self) -> Option<&ProcessRow> {
        match &self.kind {
            RowKind::Process { snapshot, index } => snapshot.processes.get(*index as usize),
            RowKind::ProcessGroup {
                snapshot,
                indices,
                group: GroupKind::App,
                ..
            } => indices
                .first()
                .and_then(|&idx| snapshot.processes.get(idx as usize)),
            _ => None,
        }
    }

    pub fn snapshot(&self) -> Option<&Arc<Snapshot>> {
        match &self.kind {
            RowKind::Process { snapshot, .. } | RowKind::ProcessGroup { snapshot, .. } => {
                Some(snapshot)
            }
            _ => None,
        }
    }

    pub fn member_indices(&self) -> &[u32] {
        match &self.kind {
            RowKind::Process { index, .. } => std::slice::from_ref(index),
            RowKind::ProcessGroup { indices, .. } => indices,
            _ => &[],
        }
    }

    pub fn member_count(&self) -> usize {
        self.member_indices().len()
    }

    pub fn members(&self) -> RowMembers<'_> {
        match &self.kind {
            RowKind::Process { snapshot, index } => RowMembers {
                processes: &snapshot.processes,
                indices: std::slice::from_ref(index),
                pos: 0,
            },
            RowKind::ProcessGroup {
                snapshot, indices, ..
            } => RowMembers {
                processes: &snapshot.processes,
                indices,
                pos: 0,
            },
            _ => RowMembers {
                processes: &[],
                indices: &[],
                pos: 0,
            },
        }
    }

    pub fn pid(&self) -> Option<u32> {
        match &self.kind {
            RowKind::Process { .. } => self.primary_process().map(|p| p.pid),
            RowKind::ProcessGroup {
                group: GroupKind::App,
                ..
            } => self.primary_process().map(|p| p.pid),
            RowKind::ProcessGroup { .. } | RowKind::Window { .. } => None,
            RowKind::Service(s) => Some(s.pid),
            RowKind::Startup(_) => None,
            RowKind::Connection(c) => Some(c.pid),
            RowKind::ConnectionGroup { pid, .. } => *pid,
        }
    }

    /// Only app categories distinguish top-level entries from processes.
    pub fn app_section_counts(&self) -> Option<AppCounts> {
        match &self.kind {
            RowKind::ProcessGroup {
                group:
                    GroupKind::Section {
                        entry_count,
                        by_app: true,
                        ..
                    },
                indices,
                ..
            } => Some(AppCounts {
                entries: *entry_count,
                processes: indices.len(),
            }),
            _ => None,
        }
    }

    pub fn entry_count(&self) -> Option<usize> {
        match &self.kind {
            RowKind::ProcessGroup {
                group: GroupKind::Section { entry_count, .. },
                ..
            } => Some(*entry_count),
            RowKind::ConnectionGroup { count, .. } => Some(*count),
            _ => None,
        }
    }

    /// Whether the row is one of Task Manager's apps, and why
    /// (`ProcessRow::in_apps`): what the mark beside its icon shows. A
    /// heading and a window row are not.
    pub fn app_mark(&self) -> Option<AppMark> {
        if self.section.is_some() {
            return None;
        }
        let mut suspended = false;
        for p in self.members() {
            if p.app_window {
                if p.frozen {
                    suspended = true;
                } else {
                    return Some(AppMark::Windows);
                }
            } else if p.is_pwa_helper() {
                return Some(AppMark::Windows);
            }
        }
        suspended.then_some(AppMark::Suspended)
    }

    /// How many taskbar windows the row's processes own.
    pub fn app_window_count(&self) -> usize {
        let snapshot = match &self.kind {
            RowKind::Process { snapshot, .. } | RowKind::ProcessGroup { snapshot, .. } => snapshot,
            _ => return 0,
        };
        let pids: HashSet<u32> = self.members().map(|p| p.pid).collect();
        snapshot
            .windows
            .iter()
            .filter(|window| pids.contains(&window.pid))
            .count()
    }

    /// A window row's window and the process that owns it.
    pub fn window(&self) -> Option<(&TaskbarWindow, &ProcessRow)> {
        match &self.kind {
            RowKind::Window {
                snapshot,
                window,
                owner,
            } => Some((
                snapshot.windows.get(*window as usize)?,
                snapshot.processes.get(*owner as usize)?,
            )),
            _ => None,
        }
    }

    pub fn service_info(&self) -> Option<&Arc<ServiceInfo>> {
        match &self.kind {
            RowKind::Service(s) => Some(s),
            _ => None,
        }
    }

    pub fn startup_info(&self) -> Option<&Arc<StartupItem>> {
        match &self.kind {
            RowKind::Startup(s) => Some(s),
            _ => None,
        }
    }

    pub fn connection_info(&self) -> Option<&Arc<Connection>> {
        match &self.kind {
            RowKind::Connection(c) => Some(c),
            _ => None,
        }
    }

    pub fn metric(&self, col: ProcessColumn) -> Option<f64> {
        self.metric_value(col)
    }

    /// The value is the last successful reading while its source is pending.
    /// Independent GPU/network samples and static identity fields remain current;
    /// of the text columns, only the sampled priority levels wait on it.
    pub fn native_pending(&self, col: ProcessColumn) -> bool {
        !matches!(
            col,
            ProcessColumn::Pid
                | ProcessColumn::Ppid
                | ProcessColumn::SessionId
                | ProcessColumn::CreateTime
                | ProcessColumn::Elevated
                | ProcessColumn::Type
                | ProcessColumn::Gpu
                | ProcessColumn::Npu
                | ProcessColumn::GpuDedicated
                | ProcessColumn::GpuShared
                | ProcessColumn::Net
                | ProcessColumn::NetSent
                | ProcessColumn::NetReceived
                | ProcessColumn::NetLoopback
        ) && (!matches!(col.format(), Format::Name | Format::Text) || col.rank_levels().is_some())
            && self
                .members()
                .any(|member| member.stale || member.sample_reused || member.counters_pending)
    }

    /// Both display and sorting use the last successful counters; null stays unknown.
    fn metric_value(&self, col: ProcessColumn) -> Option<f64> {
        if matches!(col, ProcessColumn::GpuDedicated | ProcessColumn::GpuShared) {
            let mut sum = 0.0;
            let mut any = false;
            for member in self.members() {
                sum += col.process_metric(member)?;
                any = true;
            }
            return any.then_some(sum);
        }
        if !col.aggregate() {
            if self.section.is_some() || self.member_count() != 1 {
                return None;
            }
            return self.primary_process().and_then(|p| col.process_metric(p));
        }
        if col == ProcessColumn::Io {
            return self
                .members()
                .filter(|p| !p.counters_pending)
                .map(|p| (p.io_read + p.io_write + p.io_other) as f64)
                .reduce(|sum, value| sum + value);
        }
        if col == ProcessColumn::Net {
            return self
                .members()
                .filter(|p| p.create_time.0 >= 0)
                .map(|p| (p.net_received + p.net_sent) as f64)
                .reduce(|sum, value| sum + value);
        }
        if col == ProcessColumn::Npu
            && let Some(usage) = &self.gpu
        {
            return usage.npu.as_deref().map(|n| n.gpu);
        }
        if col == ProcessColumn::Gpu
            && let Some(usage) = &self.gpu
        {
            return Some(usage.gpu);
        }
        self.members()
            .filter_map(|p| col.process_metric(p))
            .reduce(|sum, value| sum + value)
    }

    /// Shared identity text is shown for an app group; mixed values stay unknown.
    pub fn column_text(&self, col: ProcessColumn) -> Option<&str> {
        if self.section.is_some() {
            return None;
        }
        if col == ProcessColumn::NpuEngine
            && let Some(usage) = &self.gpu
        {
            return usage.npu.as_deref()?.engine.as_deref();
        }
        if col == ProcessColumn::GpuEngine
            && let Some(usage) = &self.gpu
        {
            return usage.engine.as_deref();
        }
        // A group is what the list sorted by name files it under: an app
        // if any of its processes is one. A window row has no type.
        if col == ProcessColumn::Type {
            return (self.member_count() > 0).then(|| SectionKind::of(self.members()).key());
        }
        let first = col.process_text(self.members().next()?)?;
        self.members()
            .all(|member| col.process_text(member) == Some(first))
            .then_some(first)
    }

    /// What the row's processes are kept to (`ProcessColumn::Cores`): what
    /// all of an app's share, and `None` when they differ or one can't be read.
    pub fn core_limits(&self) -> Option<&CoreLimits> {
        if self.section.is_some() {
            return None;
        }
        cores::shared(self.members().map(|member| member.core_limits.as_ref()))
    }

    /// The GPU usage a heading folds in: a group's aggregate or the process's own reading.
    pub fn gpu_usage(&self) -> Cow<'_, GpuUsage> {
        match &self.gpu {
            Some(usage) => Cow::Borrowed(usage),
            None => match self.primary_process() {
                Some(p) => Cow::Owned(GpuUsage::of_process(p)),
                None => Cow::Owned(GpuUsage::default()),
            },
        }
    }
}

pub struct ProcessOptions<'a> {
    pub mode: ProcessView,
    pub query: &'a str,
    pub sort: ProcessColumn,
    pub descending: bool,
    pub expanded: &'a HashSet<String>,
    /// App rows the user explicitly folded during the current search, overriding
    /// search auto-expansion until the query changes.
    pub search_folds: &'a HashSet<String>,
    pub tree_expanded: &'a HashSet<String>,
    pub sections: &'a HashSet<String>,
    /// When the list shows its categories (`SectionKind`).
    pub type_grouping: TypeGrouping,
    /// Display names of the services each service-hosting process runs, by PID.
    pub hosted: &'a HashMap<u64, Vec<String>>,
    pub visibility: Option<&'a crate::visibility::Rules>,
    /// Only the processes these entries name; none shows every process.
    pub featured: Option<&'a crate::featured::Featured>,
    /// The users to group the list by, outside every other grouping and
    /// order; none leaves the list as it is without them.
    pub users: Option<&'a UserGroups>,
    /// The folded user groups, by `UserGroup::id`.
    pub user_folds: &'a HashSet<String>,
    /// Every group, heading and branch open, whatever the folds: the list as
    /// the automatic column widths measure it.
    pub open: bool,
}

#[cfg(test)]
mod tests {
    use super::core_grid::CORE_PLOT_FLATTEST;
    use super::process_rows::pid;
    use super::*;
    use crate::columns;

    fn core_grid(count: usize, width: f32, height: f32) -> CoreGrid {
        CoreGrid {
            count,
            width,
            height,
            caption_width: 131.,
            short_caption_width: 79.,
            plot_width: 52.,
            plot_height: 38.,
            header_height: 22.,
            gap: 6.,
        }
    }

    fn core_arrangement(count: usize, width: f32, height: f32) -> CoreArrangement {
        core_grid_columns(&core_grid(count, width, height), 0)
    }

    fn core_columns(count: usize, width: f32, height: f32, previous: usize) -> usize {
        core_grid_columns(&core_grid(count, width, height), previous).columns
    }

    #[test]
    fn processor_grid_fills_its_rows_where_a_full_grid_fits() {
        // 32 processors: seven columns give larger plots and three empty
        // slots, eight fill four rows.
        assert_eq!(core_columns(32, 1265., 600., 0), 8);
        assert_eq!(core_columns(32, 1265., 600., 7), 8);
        for (count, columns) in [(20, 5), (24, 6), (16, 4), (12, 4), (8, 4), (4, 2)] {
            let arrangement = core_arrangement(count, 1265., 600.);
            assert_eq!(arrangement.columns, columns, "{count}");
            // With room to spare, the whole caption shows.
            assert_eq!(arrangement.caption, CoreCaption::Full, "{count}");
        }
        // The full grid of two rows is kept over a larger plot with a gap.
        assert_eq!(core_columns(14, 1265., 600., 0), 7);
    }

    #[test]
    fn processor_grid_leaves_slots_empty_where_no_full_grid_fits() {
        // 22 processors fill 2 × 11 or 11 × 2: too tall and too wide here.
        assert_eq!(core_columns(22, 1265., 600., 0), 6);
        // A prime count fills one row only, which is too wide here.
        assert_eq!(core_columns(13, 1265., 600., 0), 5);
        // Where that row fits, its narrow cards give way to larger plots in
        // two rows of seven and six.
        assert_eq!(core_columns(13, 2100., 600., 0), 7);
        // 20 processors in the default window: three rows of seven cards of
        // the native task manager's shape, short of the frequency, rather
        // than four rows of strips with whole captions.
        let default = core_arrangement(20, 904., 330.);
        assert_eq!((default.columns, default.caption), (7, CoreCaption::Short));
    }

    #[test]
    fn processor_grid_takes_columns_rather_than_flat_rows() {
        // 20 processors in a short area: four columns would give five rows
        // of plots four times as wide as tall, five give four rows.
        let short = core_arrangement(20, 750., 340.);
        assert_eq!((short.columns, short.caption), (5, CoreCaption::Full));
        // A wide, short area: two rows of ten, short of the frequency.
        let wide = core_arrangement(20, 1265., 200.);
        assert_eq!((wide.columns, wide.caption), (10, CoreCaption::Short));
        // Eight processors in a very short area: one row of narrow cards
        // rather than two of strips.
        assert_eq!(core_columns(8, 1100., 180., 0), 8);
        assert_eq!(core_columns(8, 1100., 250., 0), 4);
        // 32 processors in a short area: eight columns, short of the frequency.
        let many = core_arrangement(32, 860., 330.);
        assert_eq!((many.columns, many.caption), (8, CoreCaption::Short));
    }

    #[test]
    fn processor_grid_hides_captions_where_space_runs_short() {
        // A narrow, short area: five columns of plots alone, about the
        // native task manager's size, rather than captions over strips.
        let narrow = core_arrangement(20, 490., 250.);
        assert_eq!((narrow.columns, narrow.caption), (5, CoreCaption::Hidden));
        // The plot takes the caption's row: the rows hold the plot alone.
        assert_eq!(narrow.row_min, 38.);
        // A little more height: the short caption over the same columns.
        let roomier = core_arrangement(20, 445., 270.);
        assert_eq!((roomier.columns, roomier.caption), (5, CoreCaption::Short));
        // Rows hold plots no flatter than 2.8:1 until they are 64 px tall,
        // and no lower than the least plot height.
        let grid = core_grid(20, 750., 340.);
        assert_eq!(
            grid.arrangement(5).row_min,
            22. + grid.card_width(5) / CORE_PLOT_FLATTEST
        );
        assert_eq!(core_grid(16, 1265., 600.).arrangement(4).row_min, 22. + 64.);
        assert_eq!(core_grid(32, 860., 300.).arrangement(8).row_min, 22. + 38.);
    }

    #[test]
    fn processor_grid_reclaims_the_caption_row_when_turned_off() {
        let mut grid = core_grid(20, 904., 330.);
        assert_eq!(core_grid_columns(&grid, 0).caption, CoreCaption::Short);
        // No text measurement is needed when captions are off.
        grid.header_height = 0.;
        grid.caption_width = 0.;
        grid.short_caption_width = 0.;
        let layout = core_grid_columns(&grid, 0);
        assert_eq!((layout.columns, layout.rows), (5, 4));
        assert_eq!(layout.caption, CoreCaption::Hidden);
        assert_eq!(layout.row_min, grid.card_width(5) / CORE_PLOT_FLATTEST);
        grid.height = 600.;
        assert_eq!(grid.arrangement(4).caption, CoreCaption::Hidden);
    }

    #[test]
    fn processor_grid_leaves_narrow_columns_when_resized_back() {
        let mut grid = core_grid(16, 715., 300.);
        grid.short_caption_width = 60.;
        let wide = core_grid_columns(&grid, 0);
        assert_eq!((wide.columns, wide.caption), (8, CoreCaption::Short));
        grid.width = 641.;
        let back = core_grid_columns(&grid, wide.columns);
        assert_eq!(back, core_grid_columns(&grid, 0));
        assert_eq!((back.columns, back.rows), (4, 4));
        // Widening past the score crossover by a pixel keeps four columns.
        grid.width = 654.;
        assert_eq!(core_grid_columns(&grid, 0).columns, 8);
        assert_eq!(core_grid_columns(&grid, back.columns).columns, 4);
        grid.width = 715.;
        assert_eq!(core_grid_columns(&grid, back.columns).columns, 8);
    }

    #[test]
    fn processor_grid_keeps_its_columns_within_the_dead_band() {
        // Both fill their rows and their plots differ by a few percent.
        assert_eq!(core_columns(24, 1265., 560., 0), 6);
        assert_eq!(core_columns(24, 1265., 560., 8), 8);
        // It does not keep captions hidden that a near arrangement shows:
        // five columns fit the default window only without captions.
        assert_eq!(
            core_grid(20, 904., 330.).arrangement(5).caption,
            CoreCaption::Hidden
        );
        assert_eq!(core_columns(20, 904., 330., 5), 7);
        // No room at all: the fewest rows of the narrowest plots.
        let none = core_arrangement(32, 1265., 0.);
        assert_eq!((none.columns, none.caption), (21, CoreCaption::Hidden));
    }

    #[test]
    fn executable_names_match_case_variants_in_non_ascii_names() {
        for (left, right) in [
            ("EDITOR.EXE", "editor.exe"),
            ("Редактор.exe", "РЕДАКТОР.EXE"),
            ("Éditeur.exe", "éditeur.EXE"),
            ("ΟΣ-1.EXE", "ος-1.exe"),
        ] {
            assert!(same_executable_name(left, right), "{left} != {right}");
        }
        assert!(!same_executable_name("Редактор.exe", "Другой.exe"));
        assert!(!same_executable_name("editor.exe", "editor.exe.bak"));
    }

    #[test]
    fn name_and_image_columns_keep_their_roles_in_every_view() {
        let processes = procs_from(&[
            json!({"pid":1,"createTime":1,"name":"zeta.exe","description":"Alpha App","appWindow":true}),
            json!({"pid":2,"createTime":2,"name":"alpha.exe","description":"Zulu App","appWindow":true}),
        ]);
        for mode in ["apps", "list", "tree"] {
            let rows = rows_of(&processes, mode, "", "name", false, &HashMap::new());
            assert_eq!(pids(&rows), [1, 2]);
            let first = rows.iter().find(|row| row.section.is_none()).unwrap();
            assert_eq!(first.title, "Alpha App");
            assert_eq!(first.detail, "zeta.exe");
            assert_eq!(first.column_text(col("imageName")), Some("zeta.exe"));
        }
        let unknown = rows_of(
            &[proc_from(
                json!({"pid":3,"createTime":1,"name":"unknown.exe"}),
            )],
            "list",
            "",
            "cpu",
            false,
            &HashMap::new(),
        );
        assert_eq!(unknown[0].title, "unknown.exe");
        assert!(unknown[0].detail.is_empty());
    }

    #[test]
    fn priority_columns_sort_by_level_not_by_name() {
        let io = ["normal", "veryLow", "high", "low", "critical"];
        let processes = ["normal", "veryLow", "belowNormal", "low", "medium"]
            .iter()
            .enumerate()
            .map(|(i, level)| {
                proc_from(
                    json!({"pid":i + 1,"createTime":i + 1,"name":format!("p{i}.exe"),
                    "memoryPriority":level,"ioPriority":io[i]}),
                )
            })
            .collect::<Vec<_>>();
        let order = |key: &str, descending| {
            rows_of(&processes, "list", "", key, descending, &HashMap::new())
                .iter()
                .map(|row| row.column_text(col(key)).unwrap().to_owned())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            order("memoryPriority", false),
            ["veryLow", "low", "medium", "belowNormal", "normal"]
        );
        assert_eq!(
            order("ioPriority", true),
            ["critical", "high", "normal", "low", "veryLow"]
        );
    }

    #[test]
    fn cores_are_told_where_all_agree_and_the_most_limited_sort_first() {
        let processes = procs_from(&[
            json!({"pid":1,"createTime":1,"name":"free.exe","path":"C:/free.exe","coreLimits":{}}),
            json!({"pid":2,"createTime":2,"name":"half.exe","path":"C:/half.exe","coreLimits":{"sets":[255]}}),
            json!({"pid":3,"createTime":3,"name":"one.exe","path":"C:/one.exe","coreLimits":{"affinity":[2]}}),
            json!({"pid":4,"createTime":4,"name":"unread.exe","path":"C:/unread.exe"}),
        ]);
        let order = |descending| {
            pids(&rows_of(
                &processes,
                "list",
                "",
                "cores",
                descending,
                &HashMap::new(),
            ))
        };
        assert_eq!(order(false), [3, 2, 1, 4]);
        assert_eq!(order(true), [1, 2, 3, 4]);

        // An app tells what all its processes have in common, or nothing.
        let shared = |second: Value| {
            let snapshot = snap_of(procs_from(&[
                json!({"pid":1,"createTime":1,"name":"app.exe","coreLimits":{"sets":[15]}}),
                json!({"pid":2,"createTime":2,"name":"app.exe","coreLimits":second}),
            ]));
            let app = Row::process_group(
                &snapshot,
                vec![0, 1],
                GroupKind::App,
                "g:app".into(),
                "app".into(),
                String::new(),
            );
            app.core_limits().cloned()
        };
        assert_eq!(
            shared(json!({"sets":[15]})).map(|limits| limits.sets.len()),
            Some(4)
        );
        assert_eq!(shared(json!({})), None);
        assert_eq!(shared(Value::Null), None);
    }

    #[test]
    fn power_sums_over_an_app_and_sorts_by_the_level_it_shows() {
        let process = |pid: u64, name: &str, power: f64, trend: Value| {
            proc_from(
                json!({"pid":pid,"createTime":pid,"name":name,"path":format!("C:/{name}"),
                "power":power,"powerTrend":trend}),
            )
        };
        let mut processes = vec![
            // Two "low" processes: together "moderate".
            process(1, "app.exe", 0.2, json!(0.2)),
            process(2, "app.exe", 0.2, Value::Null),
            // The same level as the app sorts by name; a higher estimate
            // within that level does not come first.
            process(3, "b.exe", 0.7, json!(0.05)),
            process(4, "c.exe", 2.5, json!(3.0)),
            process(5, "d.exe", 0.0, Value::Null),
        ];
        // The second app process is the first's child.
        processes[1].ppid = 1;
        let rows = rows_of(&processes, "list", "", "power", true, &HashMap::new());
        assert_eq!(pids(&rows), [4, 3, 1, 2, 5]);
        let apps = rows_of(&processes, "apps", "", "power", true, &HashMap::new());
        let app = apps.iter().find(|row| row.member_count() == 2).unwrap();
        assert!((app.metric(col("power")).unwrap() - 0.4).abs() < 1e-6);
        // Members without a trend yet leave it to the others.
        assert!((app.metric(col("powerTrend")).unwrap() - 0.2).abs() < 1e-6);
        let names = |rows: &[Row]| {
            rows.iter()
                .filter(|row| row.section.is_none())
                .map(|row| row.primary_process().unwrap().name.as_ref().to_owned())
                .collect::<Vec<_>>()
        };
        assert_eq!(names(&apps), ["c.exe", "app.exe", "b.exe", "d.exe"]);
        let trend = rows_of(&processes, "list", "", "powerTrend", true, &HashMap::new());
        // Missing trends sort last in either direction.
        assert_eq!(pids(&trend)[..3], [4, 1, 3]);
        let rising = rows_of(&processes, "list", "", "powerTrend", false, &HashMap::new());
        assert_eq!(pids(&rising)[..3], [3, 1, 4]);
    }

    #[test]
    fn signatures_sort_what_deserves_a_look_before_the_signers() {
        let signed = |pid: u32, state: &str, signer: Option<&str>| {
            proc_from(
                json!({"pid":pid,"createTime":pid,"name":format!("p{pid}.exe"),
                "signature":{"state":state,"signer":signer}}),
            )
        };
        let processes = [
            signed(1, "embedded", Some("Fabrikam, Inc.")),
            signed(2, "unsigned", None),
            signed(3, "package", Some("Contoso Ltd.")),
            // Whom a broken signature names is not shown, nor sorted by.
            signed(4, "modified", Some("Adatum")),
            proc_from(json!({"pid":5,"createTime":5,"name":"p5.exe"})),
            signed(6, "unknown", None),
        ];
        let pids = |descending| {
            rows_of(
                &processes,
                "list",
                "",
                "signature",
                descending,
                &HashMap::new(),
            )
            .iter()
            .map(|row| row.pid().unwrap())
            .collect::<Vec<_>>()
        };
        assert_eq!(pids(false), [4, 2, 3, 1, 5, 6]);
        // Not known (yet) comes last either way.
        assert_eq!(pids(true), [1, 3, 2, 4, 5, 6]);
    }

    #[test]
    fn architecture_sorts_by_the_label_it_shows() {
        let processes = ["x86", "arm64", "x64", "arm"]
            .iter()
            .enumerate()
            .map(|(i, arch)| {
                proc_from(json!({"pid":i + 1,"createTime":i + 1,"name":format!("p{i}.exe"),"architecture":arch}))
            })
            .collect::<Vec<_>>();
        for descending in [false, true] {
            let shown = rows_of(
                &processes,
                "list",
                "",
                "architecture",
                descending,
                &HashMap::new(),
            )
            .iter()
            .map(|row| {
                columns::shown(
                    "architecture",
                    row.column_text(col("architecture")).unwrap(),
                )
                .into_owned()
            })
            .collect::<Vec<_>>();
            let mut expected = shown.clone();
            expected.sort_by(|a, b| collation::compare(a, b));
            if descending {
                expected.reverse();
            }
            assert_eq!(shown, expected);
        }
    }

    use argus_core::ProcessBirthMs;
    use argus_core::hardware::{
        CoreTemperature, CpuSensors, DiskStats, Hardware, NpuStats, SensorState,
    };
    use argus_core::sessions::LogonSession;
    use serde_json::json;

    fn proc_from(v: Value) -> ProcessRow {
        serde_json::from_value(v).unwrap()
    }

    fn procs_from(list: &[Value]) -> Vec<ProcessRow> {
        list.iter().cloned().map(proc_from).collect()
    }

    fn snap_of(processes: Vec<ProcessRow>) -> Arc<Snapshot> {
        Arc::new(Snapshot {
            processes,
            ..Default::default()
        })
    }

    fn col(key: &str) -> ProcessColumn {
        ProcessColumn::from_key(key).unwrap_or_else(|| panic!("unknown column {key}"))
    }
    fn shown(view: &str) -> ProcessView {
        ProcessView::named(view).unwrap_or_else(|| panic!("unknown view {view}"))
    }

    #[test]
    fn optional_process_columns_keep_instance_identity_and_group_resource_totals() {
        let processes = procs_from(&[
            json!({"pid":1,"ppid":9,"sessionId":1,"basePriority":8,"createTime":100,"name":"sample.exe","path":"C:/sample.exe","company":"Example","version":"1.0","architecture":"x64","elevated":false,"commandLine":"sample.exe --one","workingSet":1000,"cpuUserTime":200,"ioReadTotal":400,"virtualSize":2_199_023_255_552u64,"peakWorkingSet":3000,"gpuDedicated":0,"gpuShared":null}),
            json!({"pid":2,"ppid":1,"sessionId":1,"basePriority":8,"createTime":200,"name":"sample.exe","path":"C:/sample.exe","company":"Example","version":"1.0","architecture":"x64","elevated":true,"commandLine":"sample.exe --two","workingSet":2000,"cpuUserTime":300,"ioReadTotal":600,"virtualSize":2_199_023_255_552u64,"peakWorkingSet":4000,"gpuDedicated":4096,"gpuShared":2048}),
        ]);
        let rows = rows_of(&processes, "apps", "", "workingSet", true, &HashMap::new());
        assert_eq!(rows.len(), 1);
        let row = &rows[0];
        assert_eq!(row.metric(col("workingSet")), Some(3000.));
        assert_eq!(row.metric(col("cpuUserTime")), Some(500.));
        assert_eq!(row.metric(col("ioReadTotal")), Some(1000.));
        assert_eq!(row.metric(col("gpuDedicated")), Some(4096.));
        assert_eq!(row.metric(col("gpuShared")), None);
        for key in [
            "pid",
            "ppid",
            "sessionId",
            "createTime",
            "basePriority",
            "virtualSize",
            "peakWorkingSet",
        ] {
            assert_eq!(row.metric(col(key)), None);
        }
        assert_eq!(row.column_text(col("path")), Some("C:/sample.exe"));
        assert_eq!(row.column_text(col("company")), Some("Example"));
        // Shared facts show on the app row; differing ones only on each process.
        assert_eq!(row.column_text(col("version")), Some("1.0"));
        assert_eq!(row.column_text(col("architecture")), Some("x64"));
        assert_eq!(row.column_text(col("commandLine")), None);
        assert_eq!(row.metric(col("elevated")), None);
        let snap = snap_of(processes.clone());
        let process = Row::process_row(Arc::clone(&snap), 0, 0);
        assert_eq!(process.metric(col("ppid")), Some(9.));
        assert_eq!(process.metric(col("basePriority")), Some(8.));
        assert_eq!(process.metric(col("virtualSize")), Some(2_199_023_255_552.));
        assert_eq!(process.metric(col("peakWorkingSet")), Some(3000.));
        assert_eq!(process.metric(col("gpuDedicated")), Some(0.));
        assert_eq!(process.column_text(col("imageName")), Some("sample.exe"));
        assert_eq!(
            process.column_text(col("commandLine")),
            Some("sample.exe --one")
        );
        assert_eq!(process.metric(col("elevated")), Some(0.));
        // A cached per-instance fact isn't waiting on the counter query.
        let mut reused_p = processes[0].clone();
        reused_p.sample_reused = true;
        let reused = Row::process_row(snap_of(vec![reused_p]), 0, 0);
        assert!(!reused.native_pending(col("elevated")));
        assert!(reused.native_pending(col("workingSet")));
        // Sampled priority levels wait on the query like the figures; the
        // other text columns don't.
        assert!(reused.native_pending(col("ioPriority")));
        assert!(reused.native_pending(col("memoryPriority")));
        assert!(!reused.native_pending(col("version")));
        assert!(!reused.native_pending(col("commandLine")));
    }

    #[test]
    fn user_names_sort_by_process_account_and_only_agreeing_groups_show_one() {
        let mut processes = procs_from(&[
            json!({"pid":1,"createTime":1,"name":"sample.exe","sessionId":1,"userName":"Morgan"}),
            json!({"pid":2,"ppid":1,"createTime":2,"name":"sample.exe","sessionId":1,"userName":"Alex"}),
            json!({"pid":3,"createTime":3,"name":"other.exe","sessionId":1}),
        ]);
        let sorted = |descending| {
            pids(&rows_of(
                &processes,
                "list",
                "",
                "userName",
                descending,
                &HashMap::new(),
            ))
        };
        assert_eq!(sorted(false), [2, 1, 3]);
        assert_eq!(sorted(true), [1, 2, 3]);
        let group = |processes: &[ProcessRow]| {
            let rows = rows_of(processes, "apps", "", "userName", false, &HashMap::new());
            assert_eq!(rows.len(), 1);
            rows[0].column_text(col("userName")).map(str::to_owned)
        };
        assert_eq!(group(&processes[..2]), None);
        processes[1].user_name = None;
        assert_eq!(group(&processes[..2]), None);
        processes[1].user_name = processes[0].user_name.clone();
        assert_eq!(group(&processes[..2]).as_deref(), Some("Morgan"));
    }

    #[test]
    fn extra_text_and_numeric_columns_sort_with_missing_values_last() {
        let processes = procs_from(&[
            json!({"pid":1,"createTime":1,"name":"one.exe","company":"Team10","workingSet":40}),
            json!({"pid":2,"createTime":2,"name":"two.exe","company":"Team2","workingSet":20}),
            json!({"pid":3,"createTime":3,"name":"three.exe","countersPending":true}),
        ]);
        assert_eq!(
            pids(&rows_of(
                &processes,
                "list",
                "",
                "company",
                false,
                &HashMap::new()
            )),
            [2, 1, 3]
        );
        assert_eq!(
            pids(&rows_of(
                &processes,
                "list",
                "",
                "company",
                true,
                &HashMap::new()
            )),
            [1, 2, 3]
        );
        assert_eq!(
            pids(&rows_of(
                &processes,
                "list",
                "",
                "workingSet",
                false,
                &HashMap::new()
            )),
            [2, 1, 3]
        );
        assert_eq!(
            pids(&rows_of(
                &processes,
                "list",
                "",
                "workingSet",
                true,
                &HashMap::new()
            )),
            [1, 2, 3]
        );
    }
    fn rows_of(
        processes: &[ProcessRow],
        mode: &str,
        query: &str,
        sort: &str,
        descending: bool,
        hosted: &HashMap<u64, Vec<String>>,
    ) -> Vec<Row> {
        let empty = HashSet::new();
        let snap = snap_of(processes.to_vec());
        process_rows(
            &snap,
            ProcessOptions {
                mode: shown(mode),
                query,
                sort: col(sort),
                descending,
                expanded: &empty,
                search_folds: &empty,
                tree_expanded: &empty,
                sections: &empty,
                hosted,
                visibility: None,
                featured: None,
                users: None,
                user_folds: &empty,
                type_grouping: TypeGrouping::Auto,
                open: false,
            },
        )
    }
    fn pids(rows: &[Row]) -> Vec<u32> {
        rows.iter()
            .filter(|row| row.section.is_none())
            .map(pid)
            .collect()
    }

    #[test]
    fn visibility_filters_each_view_before_grouping_and_keeps_user_children() {
        let processes = procs_from(&[
            json!({"pid":10,"ppid":0,"createTime":1,"name":"svchost.exe","windowsProcess":true,"cpu":50}),
            json!({"pid":20,"ppid":10,"createTime":2,"name":"worker.exe","cpu":3}),
            json!({"pid":30,"ppid":10,"createTime":3,"name":"cmd.exe","windowsProcess":true,"cpu":2}),
            json!({"pid":40,"ppid":0,"createTime":1,"name":"svchost.exe","windowsProcess":false,"cpu":1}),
        ]);
        let snap = snap_of(processes.clone());
        let rules = crate::visibility::Rules::default();
        let empty = HashSet::new();
        let hosted = HashMap::new();
        for mode in ProcessView::ALL {
            for query in ["", "svchost"] {
                let rows = process_rows(
                    &snap,
                    ProcessOptions {
                        mode: *mode,
                        query,
                        sort: ProcessColumn::Pid,
                        descending: false,
                        expanded: &empty,
                        search_folds: &empty,
                        tree_expanded: &empty,
                        sections: &empty,
                        hosted: &hosted,
                        visibility: Some(&rules),
                        featured: None,
                        users: None,
                        user_folds: &empty,
                        type_grouping: TypeGrouping::Auto,
                        open: false,
                    },
                );
                assert_eq!(
                    pids(&rows),
                    if query.is_empty() {
                        vec![20, 30, 40]
                    } else {
                        vec![40]
                    }
                );
                assert!(rows.iter().all(|row| row.depth == 0));
            }
        }
        assert_eq!(processes.len(), 4);
        assert_eq!(
            pids(&rows_of(&processes, "list", "", "pid", false, &hosted)),
            [10, 20, 30, 40]
        );
    }
    #[test]
    fn service_hosts_sort_by_the_services_they_run() {
        // Titles come from the interface catalogs, in whatever language is current.
        crate::catalog::register();
        let host = |pid: u32| {
            proc_from(
                json!({"pid":pid,"createTime":1,"name":"svchost.exe","description":"Host Process for Windows Services","path":"C:/Windows/System32/svchost.exe"}),
            )
        };
        let processes = vec![host(10), host(20)];
        let hosted = HashMap::from([
            (10, vec!["Zeta Service".to_owned()]),
            (20, vec!["Alpha Service".to_owned()]),
        ]);
        for mode in ["apps", "list", "tree"] {
            let rows = rows_of(&processes, mode, "", "name", false, &hosted);
            assert_eq!(pids(&rows), [20, 10], "{mode}");
            let row = rows.iter().find(|row| pid(row) == 20).unwrap();
            assert!(row.title.contains("Alpha Service"), "{mode}");
            assert_eq!(row.detail, "svchost.exe", "{mode}");
        }
    }
    #[test]
    fn equal_names_follow_the_pid_in_the_sort_direction() {
        let processes = procs_from(&[
            json!({"pid":5,"createTime":1,"name":"same.exe"}),
            json!({"pid":3,"createTime":1,"name":"same.exe"}),
            json!({"pid":4,"createTime":1,"name":"other.exe"}),
        ]);
        let none = HashMap::new();
        assert_eq!(
            pids(&rows_of(&processes, "list", "", "name", false, &none)),
            [4, 3, 5]
        );
        assert_eq!(
            pids(&rows_of(&processes, "list", "", "name", true, &none)),
            [5, 3, 4]
        );
    }
    #[test]
    fn equal_figures_keep_names_ascending_in_either_direction() {
        let processes = procs_from(&[
            json!({"pid":1,"createTime":1,"name":"b.exe","cpu":1.0}),
            json!({"pid":2,"createTime":1,"name":"a.exe","cpu":1.02}),
            json!({"pid":3,"createTime":1,"name":"c.exe","cpu":5.0}),
        ]);
        let none = HashMap::new();
        assert_eq!(
            pids(&rows_of(&processes, "list", "", "cpu", true, &none)),
            [3, 2, 1]
        );
        assert_eq!(
            pids(&rows_of(&processes, "list", "", "cpu", false, &none)),
            [2, 1, 3]
        );
    }
    #[test]
    fn views_title_processes_by_identity_and_role() {
        let processes = procs_from(&[
            json!({"pid":1,"createTime":1,"name":"app.exe","description":"App","path":"C:/app.exe"}),
            json!({"pid":2,"createTime":2,"name":"msedgewebview2.exe","path":"C:/wv/msedgewebview2.exe","webView":{"browserPid":2,"browserCreateTime":2,"hostName":"app.exe","hostDescription":"App","role":"browser"}}),
        ]);
        let none = HashMap::new();
        let apps = rows_of(&processes, "apps", "", "pid", false, &none);
        assert_eq!(
            (apps[0].title.as_str(), apps[0].detail.as_str()),
            ("App", "app.exe")
        );
        // A lone WebView2 process names its role beside the executable.
        assert!(apps[1].detail.starts_with("msedgewebview2.exe · "));
        for mode in ["list", "tree"] {
            let rows = rows_of(&processes, mode, "", "pid", false, &none);
            assert_eq!(
                (rows[0].title.as_str(), rows[0].detail.as_str()),
                ("App", "app.exe")
            );
            assert_eq!(rows[1].title, apps[1].title);
            assert_eq!(rows[1].detail, apps[1].detail);
        }
    }
    #[test]
    fn the_tree_starts_folded_and_expands_only_requested_parents() {
        let processes = procs_from(&[
            json!({"pid":1,"ppid":0,"createTime":1,"name":"root.exe"}),
            json!({"pid":2,"ppid":1,"createTime":2,"name":"child.exe"}),
            json!({"pid":3,"ppid":2,"createTime":3,"name":"leaf.exe"}),
            // Its parent PID was reused by a newer process: a root of its own.
            json!({"pid":4,"ppid":5,"createTime":4,"name":"orphan.exe"}),
            json!({"pid":5,"ppid":0,"createTime":9,"name":"newer.exe"}),
        ]);
        let snap = snap_of(processes.clone());
        let none = HashMap::new();
        let rows = rows_of(&processes, "tree", "", "name", false, &none);
        assert_eq!(pids(&rows), [5, 4, 1]);
        assert!(rows[2].expandable && !rows[2].expanded);
        let empty = HashSet::new();
        let parents = tree_parents(&processes);
        assert_eq!(
            parents,
            HashSet::from([identity(&processes[0]), identity(&processes[1])])
        );
        let expanded = |opened: &HashSet<String>| {
            process_rows(
                &snap,
                ProcessOptions {
                    mode: ProcessView::Tree,
                    query: "",
                    sort: ProcessColumn::Name,
                    descending: false,
                    expanded: &empty,
                    search_folds: &empty,
                    tree_expanded: opened,
                    sections: &empty,
                    hosted: &none,
                    visibility: None,
                    featured: None,
                    users: None,
                    user_folds: &empty,
                    type_grouping: TypeGrouping::Auto,
                    open: false,
                },
            )
        };
        assert_eq!(
            pids(&expanded(&HashSet::from([identity(&processes[0])]))),
            [5, 4, 1, 2]
        );
        let rows = expanded(&parents);
        assert_eq!(pids(&rows), [5, 4, 1, 2, 3]);
        assert_eq!(
            rows.iter().map(|row| row.depth).collect::<Vec<_>>(),
            [0, 0, 0, 1, 2]
        );
        assert!(rows[2].expandable && rows[2].expanded);
        assert!(!rows[4].expandable && !rows[4].expanded);
        let found = rows_of(&processes, "tree", "leaf", "name", false, &none);
        assert_eq!(pids(&found), [1, 2, 3]);
        assert_eq!(
            pids(&rows_of(&processes, "tree", "", "name", false, &none)),
            [5, 4, 1]
        );
    }

    #[test]
    fn a_reused_pid_does_not_inherit_the_previous_tree_expansion() {
        let processes = procs_from(&[
            json!({"pid":1,"ppid":0,"createTime":99,"name":"root.exe"}),
            json!({"pid":2,"ppid":1,"createTime":100,"name":"child.exe"}),
        ]);
        let empty = HashSet::new();
        let old = HashSet::from(["1:1".into()]);
        let rows = process_rows(
            &snap_of(processes),
            ProcessOptions {
                mode: ProcessView::Tree,
                query: "",
                sort: ProcessColumn::Pid,
                descending: false,
                expanded: &empty,
                search_folds: &empty,
                tree_expanded: &old,
                sections: &empty,
                hosted: &HashMap::new(),
                visibility: None,
                featured: None,
                users: None,
                user_folds: &empty,
                type_grouping: TypeGrouping::Auto,
                open: false,
            },
        );
        assert_eq!(pids(&rows), [1]);
        assert!(!rows[0].expanded);
    }

    #[test]
    fn process_disk_sums_measured_rates_and_sorts_missing_last() {
        let processes = procs_from(&[
            json!({"pid":1,"createTime":1,"name":"app.exe","path":"C:/app.exe","diskRead":1024,"diskWrite":2048,"ioOther":8192}),
            json!({"pid":2,"ppid":1,"createTime":2,"name":"app.exe","path":"C:/app.exe","diskWrite":4096}),
            json!({"pid":3,"createTime":3,"name":"idle.exe","diskRead":0,"diskWrite":0}),
            json!({"pid":4,"createTime":4,"name":"missing.exe"}),
            json!({"pid":5,"createTime":5,"name":"pending.exe","diskRead":8192,"countersPending":true}),
        ]);
        let disk = col("disk");
        assert!(disk.is_disk());
        let rows = |mode, desc| rows_of(&processes, mode, "", "disk", desc, &HashMap::new());
        let list = rows("list", true);
        assert_eq!(pids(&list), [2, 1, 3, 4, 5]);
        assert_eq!(pids(&rows("list", false)), [3, 1, 2, 4, 5]);
        assert_eq!(list[0].metric(disk), Some(4096.));
        assert_eq!(list[1].metric(disk), Some(3072.));
        assert_eq!(list[2].metric(disk), Some(0.));
        assert_eq!(list[3].metric(disk), None);
        assert_eq!(list[4].metric(disk), None);
        let apps = rows("apps", true);
        assert_eq!(apps[0].member_count(), 2);
        assert_eq!(apps[0].metric(disk), Some(7168.));
    }

    #[test]
    fn unavailable_disk_counters_do_not_become_zero_or_a_complete_total() {
        let known = DiskStats {
            read: Some(1024),
            write: Some(2048),
            ..Default::default()
        };
        let missing = DiskStats::default();
        assert_eq!(super::disk_rate(&[]), None);
        assert_eq!(super::disk_rate(std::slice::from_ref(&known)), Some(3072.));
        assert_eq!(super::disk_rate(&[known, missing]), None);
        assert_eq!(
            super::disk_rate(&[DiskStats {
                read: Some(0),
                write: Some(0),
                ..Default::default()
            }]),
            Some(0.)
        );
    }

    #[test]
    fn parent_zero_keeps_roots_outside_the_idle_process() {
        let processes = procs_from(&[
            json!({"pid":0,"ppid":0,"createTime":0,"name":"idle"}),
            json!({"pid":4,"ppid":0,"createTime":1,"name":"system"}),
            json!({"pid":8,"ppid":4,"createTime":2,"name":"worker"}),
        ]);
        let rows = rows_of(&processes, "tree", "", "pid", false, &HashMap::new());
        assert_eq!(pids(&rows), [0, 4]);
        assert!(!rows[0].expandable);
        assert!(rows[1].expandable);
        assert_eq!(tree_parents(&processes), HashSet::from(["4:1".into()]));
    }
    #[test]
    fn expanded_members_sort_by_their_displayed_names() {
        let processes = procs_from(&[
            json!({"pid":1,"createTime":1,"name":"zeta.exe","description":"Product","path":"C:/App/zeta.exe","appId":"Contoso.Product_abc!App"}),
            json!({"pid":2,"createTime":2,"name":"alpha.exe","description":"Product","path":"C:/App/alpha.exe","appId":"Contoso.Product_abc!App"}),
        ]);
        let empty = HashSet::new();
        let expanded = HashSet::from([app_key(&processes, &processes[0])]);
        let rows = process_rows(
            &snap_of(processes),
            ProcessOptions {
                mode: ProcessView::Apps,
                query: "",
                sort: ProcessColumn::Name,
                descending: false,
                expanded: &expanded,
                search_folds: &empty,
                tree_expanded: &empty,
                sections: &empty,
                hosted: &HashMap::new(),
                visibility: None,
                featured: None,
                users: None,
                user_folds: &empty,
                type_grouping: TypeGrouping::Auto,
                open: false,
            },
        );
        let members = rows.iter().filter(|row| row.depth == 1).collect::<Vec<_>>();
        assert_eq!(members.len(), 2);
        assert!(
            members
                .windows(2)
                .all(|pair| pair[0].title.to_lowercase() <= pair[1].title.to_lowercase())
        );
    }
    #[test]
    fn expanded_apps_distinguish_members_and_bound_gpu_totals() {
        let processes = procs_from(&[
            json!({"pid":1,"createTime":1,"name":"app.exe","description":"Product","path":"C:/app.exe","gpu":70,"gpuEngine":"GPU 0 - 3D","gpuEngines":[{"id":"1:0:0","name":"GPU 0 - 3D","util":70}]}),
            json!({"pid":2,"ppid":1,"createTime":2,"name":"app.exe","description":"Product","path":"C:/app.exe","gpu":50,"gpuEngine":"GPU 0 - 3D","gpuEngines":[{"id":"1:0:0","name":"GPU 0 - 3D","util":50}]}),
        ]);
        let empty = HashSet::new();
        let expanded = HashSet::from([app_key(&processes, &processes[0])]);
        let rows = process_rows(
            &snap_of(processes),
            ProcessOptions {
                mode: ProcessView::Apps,
                query: "",
                sort: ProcessColumn::Cpu,
                descending: true,
                expanded: &expanded,
                search_folds: &empty,
                tree_expanded: &empty,
                sections: &empty,
                hosted: &HashMap::new(),
                visibility: None,
                featured: None,
                users: None,
                user_folds: &empty,
                type_grouping: TypeGrouping::Auto,
                open: false,
            },
        );
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0].metric(col("gpu")), Some(100.));
        assert_eq!(
            rows[1].title,
            rows[1].primary_process().unwrap().name.as_ref()
        );
        assert!(rows[1].detail.is_empty());
        assert_eq!(rows[1].depth, 1);
        assert_ne!(rows[1].key, rows[2].key);
    }
    #[test]
    fn app_groups_and_headings_take_the_busiest_physical_engine() {
        let process = |pid: u64, path: &str, engines: Value| {
            proc_from(
                json!({"pid":pid,"createTime":pid,"name":"app.exe","description":"Product","path":path,
                "gpu":values(&engines).iter().map(|e| number(e, "util")).fold(0., f64::max),
                "gpuEngines":engines}),
            )
        };
        let mut processes = vec![
            process(
                1,
                "C:/a.exe",
                json!([{"id":"1:0:0","name":"GPU 0 - 3D","util":40}]),
            ),
            process(
                2,
                "C:/a.exe",
                json!([{"id":"2:0:3","name":"GPU 1 - Video Decode","util":35}]),
            ),
            process(
                3,
                "C:/b.exe",
                json!([{"id":"1:0:0","name":"GPU 0 - 3D","util":30}]),
            ),
        ];
        // The second a.exe is the first's child; b.exe is another program.
        processes[1].ppid = 1;
        processes[2].name = "b.exe".into();
        let rows = rows_of(&processes, "apps", "", "name", false, &HashMap::new());
        let group = rows.iter().find(|row| row.member_count() == 2).unwrap();
        assert_eq!(group.metric(col("gpu")), Some(40.));
        assert_eq!(group.column_text(col("gpuEngine")), Some("GPU 0 - 3D"));
        // The heading folds the group in by engine: 40% + 30% on one 3D node.
        assert_eq!(rows[0].section, Some("background"));
        assert_eq!(rows[0].metric(col("gpu")), Some(70.));
        // Rows labelled with one busy engine add up on it, as the interface's heading does.
        let labeled = |pid: u64, gpu: f64| {
            proc_from(
                json!({"pid":pid,"createTime":1,"name":format!("{pid}.exe"),"gpu":gpu,"gpuEngine":"GPU 0 - 3D"}),
            )
        };
        let rows = rows_of(
            &[labeled(1, 40.), labeled(2, 40.), labeled(3, 30.)],
            "list",
            "",
            "name",
            false,
            &HashMap::new(),
        );
        assert_eq!(rows[0].metric(col("gpu")), Some(100.));
    }
    #[test]
    fn unrelated_instances_never_merge() {
        let a = proc_from(json!({"pid":1,"createTime":1,"name":"node.exe","path":"C:/node.exe"}));
        let b = proc_from(json!({"pid":2,"createTime":1,"name":"node.exe","path":"C:/node.exe"}));
        let keys = AppKeys::of(&[a, b]);
        assert_ne!(keys.get(0), keys.get(1));
    }
    #[test]
    fn browser_processes_share_the_recorded_browser_identity() {
        let a = proc_from(
            json!({"pid":1,"createTime":2,"webView":{"browserPid":10,"browserCreateTime":100}}),
        );
        let b = proc_from(
            json!({"pid":2,"createTime":3,"webView":{"browserPid":10,"browserCreateTime":100}}),
        );
        let keys = AppKeys::of(&[a, b]);
        assert_eq!(keys.get(0), keys.get(1));
    }
    #[test]
    fn searching_a_group_member_reveals_the_matching_instance() {
        let processes = procs_from(&[
            json!({"pid":10,"createTime":1,"name":"app.exe","path":"C:/app.exe"}),
            json!({"pid":42,"ppid":10,"createTime":2,"name":"app.exe","path":"C:/app.exe"}),
        ]);
        let empty = HashSet::new();
        let rows = process_rows(
            &snap_of(processes),
            ProcessOptions {
                mode: ProcessView::Apps,
                query: "42",
                sort: ProcessColumn::Cpu,
                descending: true,
                expanded: &empty,
                search_folds: &empty,
                tree_expanded: &empty,
                sections: &empty,
                hosted: &HashMap::new(),
                visibility: None,
                featured: None,
                users: None,
                user_folds: &empty,
                type_grouping: TypeGrouping::Auto,
                open: false,
            },
        );
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].member_count(), 2);
        assert_eq!(rows[1].pid(), Some(42));
    }
    #[test]
    fn identity_only_rows_keep_selection_and_history_when_counters_arrive() {
        let pending = proc_from(
            json!({"pid":42,"ppid":5,"createTime":-1,"sequenceNumber":100,"instanceKey":"42:seq:100","name":"new.exe","cpu":0,"privateWs":0,"ioRead":0,"countersPending":true}),
        );
        let mut ready = pending.clone();
        ready.create_time = ProcessBirthMs(1234);
        ready.cpu = 30.;
        ready.private_ws = 4096;
        ready.counters_pending = false;
        let row = Row::process_row(snap_of(vec![pending.clone()]), 0, 0);
        assert_eq!(row.metric(col("pid")), Some(42.));
        assert_eq!(row.metric(col("cpu")), None);
        assert_eq!(row.metric(col("mem")), None);
        assert_eq!(row.metric(col("io")), None);
        assert_eq!(row.metric(col("createTime")), None);
        assert_eq!(identity(&pending), identity(&ready));
        let mut timeline = Timeline::new();
        timeline.push(
            &Snapshot {
                timestamp: 0,
                processes: vec![pending],
                ..Default::default()
            },
            1000.,
        );
        timeline.push(
            &Snapshot {
                timestamp: 1000,
                processes: vec![ready],
                ..Default::default()
            },
            1000.,
        );
        assert_eq!(
            timeline
                .points(&SeriesKey::ProcessCpu("42:seq:100".into()))
                .unwrap(),
            vec![(0., None), (1000., Some(30.))]
        );
        let parent = proc_from(json!({"pid":5,"sequenceNumber":90,"createTime":-1}));
        let child = proc_from(json!({"pid":42,"sequenceNumber":100,"createTime":-1}));
        assert!(parent_predates(&parent, &child));
        assert!(!parent_predates(&child, &parent));
    }

    #[test]
    fn a_process_query_outage_keeps_the_last_numeric_order() {
        let mut processes = procs_from(&[
            json!({"pid":1,"createTime":1,"name":"z.exe","cpu":80,"privateWs":2000}),
            json!({"pid":2,"createTime":1,"name":"a.exe","cpu":10,"privateWs":1000}),
        ]);
        let before = rows_of(&processes, "list", "", "cpu", true, &HashMap::new());
        for process in &mut processes {
            process.stale = true;
        }
        let after = rows_of(&processes, "list", "", "cpu", true, &HashMap::new());
        assert_eq!(pids(&before), [1, 2]);
        assert_eq!(pids(&after), pids(&before));
        assert_eq!(
            after
                .iter()
                .map(|row| row.metric(col("cpu")))
                .collect::<Vec<_>>(),
            [Some(80.), Some(10.)]
        );
    }

    #[test]
    fn pending_refresh_keeps_values_visible_without_repeating_the_graph() {
        let mut timeline = Timeline::new();
        for (index, reused) in [false, true, false].into_iter().enumerate() {
            let process = proc_from(
                json!({"pid":1,"createTime":1,"name":"app.exe","path":"C:/app.exe","cpu":30,"privateWs":1000,"stale":false,"sampleReused":reused}),
            );
            let row = Row::process_row(snap_of(vec![process.clone()]), 0, 0);
            assert_eq!(row.metric(col("cpu")), Some(30.));
            assert_eq!(row.metric(col("mem")), Some(1000.));
            let mut snap = Snapshot {
                timestamp: index as i64 * 1000,
                processes: vec![process],
                ..Default::default()
            };
            snap.system.cpu = 12.;
            timeline.push(&snap, 1000.);
        }
        for key in [
            SeriesKey::ProcessCpu("1:1".into()),
            SeriesKey::GroupCpu("g:tree:1:1".into()),
        ] {
            assert_eq!(
                timeline.points(&key).unwrap(),
                vec![(0., Some(30.)), (1000., None), (2000., Some(30.))]
            );
        }
    }

    #[test]
    fn stale_process_readings_keep_identity_and_independent_counters() {
        let processes = procs_from(&[
            json!({"pid":1,"ppid":9,"createTime":1,"name":"app.exe","path":"C:/app.exe","cpu":30,"privateWs":1000,"ioRead":100,"gpu":20,"netReceived":1000,"netLoopbackSent":30,"netLoopbackReceived":40,"stale":true}),
            json!({"pid":2,"ppid":1,"createTime":2,"name":"app.exe","path":"C:/app.exe","cpu":10,"privateWs":500,"ioRead":200,"gpu":5,"netReceived":500}),
        ]);
        let row = Row::process_row(snap_of(processes.clone()), 0, 0);
        assert_eq!(row.metric(col("pid")), Some(1.));
        assert_eq!(row.metric(col("cpu")), Some(30.));
        assert_eq!(row.metric(col("mem")), Some(1000.));
        assert_eq!(row.metric(col("io")), Some(100.));
        assert!(row.native_pending(col("cpu")));
        assert!(!row.native_pending(col("pid")));
        assert!(!row.native_pending(col("gpu")));
        assert!(!row.native_pending(col("net")));
        assert_eq!(row.metric(col("diskRead")), None);
        assert_eq!(row.metric(col("gpu")), Some(20.));
        assert_eq!(row.metric(col("net")), Some(1000.));
        assert!(!row.native_pending(col("netLoopback")));
        assert_eq!(row.metric(col("netLoopback")), Some(70.));
        let rows = rows_of(&processes, "apps", "", "cpu", true, &HashMap::new());
        assert_eq!(rows[0].metric(col("cpu")), Some(40.));
        assert_eq!(rows[0].metric(col("mem")), Some(1500.));
        assert_eq!(rows[0].metric(col("net")), Some(1500.));
        // Only measured members count, and none measured is no reading.
        assert_eq!(rows[0].metric(col("netLoopback")), Some(70.));
        let unmeasured = Row::process_row(snap_of(processes.clone()), 1, 1);
        assert_eq!(unmeasured.metric(col("netLoopback")), None);

        let mut timeline = Timeline::new();
        for (index, stale) in [false, true, false].into_iter().enumerate() {
            let mut process = processes[0].clone();
            process.stale = stale;
            let mut snap = Snapshot {
                timestamp: index as i64 * 1000,
                processes: vec![process],
                ..Default::default()
            };
            snap.system.cpu = 12.;
            timeline.push(&snap, 1000.);
        }
        for key in [
            SeriesKey::ProcessCpu("1:1".into()),
            SeriesKey::GroupCpu("g:tree:1:1".into()),
        ] {
            let points = timeline.points(&key).unwrap();
            assert_eq!(
                points,
                vec![(0., Some(30.)), (1000., None), (2000., Some(30.))]
            );
        }
        assert!(
            timeline
                .points(&SeriesKey::SystemCpu)
                .unwrap()
                .iter()
                .all(|(_, value)| *value == Some(12.))
        );
    }

    #[test]
    fn every_process_and_app_keeps_history_from_its_first_sample() {
        let mut timeline = Timeline::new();
        // The second process is the first's child.
        let process = |pid: u32, cpu: f32| ProcessRow {
            pid,
            ppid: if pid == 2 { 1 } else { 0 },
            create_time: ProcessBirthMs(1),
            name: "app.exe".into(),
            path: Some("C:/app.exe".into()),
            cpu,
            private_ws: 1000,
            ..Default::default()
        };
        for index in 0..6u64 {
            let mut processes = vec![process(1, index as f32)];
            if index < 2 {
                processes.push(process(2, 1.));
            }
            // Two samples are missed: the histories join the samples around
            // them, across longer intervals (a minimized window samples less often).
            if !matches!(index, 3 | 4) {
                let mut snap = Snapshot {
                    timestamp: index as i64 * 1000,
                    processes,
                    ..Default::default()
                };
                snap.system.cpu = 1.;
                timeline.push(&snap, 1000.);
            }
        }
        let cpu = timeline
            .points(&SeriesKey::ProcessCpu("1:1".into()))
            .unwrap();
        assert_eq!(cpu.first(), Some(&(0., Some(0.))));
        assert_eq!(cpu.last(), Some(&(5000., Some(5.))));
        assert_eq!(cpu[3], (5000., Some(5.)));
        assert!(cpu.iter().all(|(_, value)| value.is_some()));
        let total = timeline.points(&SeriesKey::SystemCpu).unwrap();
        assert_eq!(total.len(), 4);
        assert!(total.iter().all(|(_, value)| value.is_some()));
        // An exited process is dropped; its app adds up whichever members ran.
        assert!(
            timeline
                .points(&SeriesKey::ProcessCpu("2:1".into()))
                .is_none()
        );
        let app = timeline
            .points(&SeriesKey::GroupCpu("g:tree:1:1".into()))
            .unwrap();
        assert_eq!(app[1], (1000., Some(2.)));
        assert_eq!(app[2], (2000., Some(2.)));
        assert_eq!(
            timeline
                .points(&SeriesKey::GroupMem("g:tree:1:1".into()))
                .unwrap()[0],
            (0., Some(2000.))
        );
    }
    #[test]
    fn a_process_whose_parent_exits_keeps_history_in_its_own_row() {
        let mut timeline = Timeline::new();
        let process = |pid: u32, ppid: u32, created: i64, cpu: f32| ProcessRow {
            pid,
            ppid,
            create_time: ProcessBirthMs(created),
            name: "app.exe".into(),
            path: Some("C:/app.exe".into()),
            cpu,
            private_ws: 1000,
            ..Default::default()
        };
        let samples = [
            vec![process(1, 0, 1, 4.), process(2, 1, 2, 1.)],
            vec![process(2, 1, 2, 3.)],
        ];
        for (index, processes) in samples.into_iter().enumerate() {
            let snap = Snapshot {
                timestamp: index as i64 * 1000,
                processes,
                ..Default::default()
            };
            timeline.push(&snap, 1000.);
        }
        let group = |key: &str| {
            timeline
                .points(&SeriesKey::GroupCpu(key.into()))
                .map(|points| points.into_iter().map(|point| point.1).collect::<Vec<_>>())
        };
        // The child goes on in a row of its own once its parent has exited.
        assert_eq!(group("g:tree:2:2"), Some(vec![Some(3.)]));
        assert_eq!(group("g:tree:1:1"), None);
    }
    #[test]
    fn dense_samples_preserve_the_displayed_time_window() {
        let mut timeline = Timeline::new();
        for index in 0..700 {
            let mut snap = Snapshot {
                timestamp: index * 100,
                ..Default::default()
            };
            snap.system.cpu = index as f32;
            timeline.push(&snap, 1000.);
        }
        assert!(timeline.samples[&SeriesKey::SystemCpu].front().unwrap().0 <= 6000.);
        assert!(timeline.samples[&SeriesKey::SystemCpu].len() > 600);
    }

    #[test]
    fn cpu_temperature_history_survives_source_and_hottest_core_changes() {
        let mut timeline = Timeline::new();
        let readings = [
            CpuSensors {
                package_celsius: Some(68.),
                ..Default::default()
            },
            CpuSensors::unavailable(SensorState::Pending),
            CpuSensors {
                core_temperatures: vec![
                    CoreTemperature {
                        celsius: 67.,
                        ..Default::default()
                    },
                    CoreTemperature {
                        celsius: 65.,
                        ..Default::default()
                    },
                ],
                ..Default::default()
            },
            CpuSensors {
                core_temperatures: vec![
                    CoreTemperature {
                        celsius: 66.,
                        ..Default::default()
                    },
                    CoreTemperature {
                        celsius: 71.,
                        ..Default::default()
                    },
                ],
                ..Default::default()
            },
            CpuSensors {
                package_celsius: Some(69.),
                ..Default::default()
            },
            CpuSensors::unavailable(SensorState::NoData),
        ];
        for (index, sensors) in readings.into_iter().enumerate() {
            let snap = Snapshot {
                timestamp: index as i64 * 1000,
                hardware: Hardware {
                    cpu_sensors: Some(sensors),
                    ..Default::default()
                },
                ..Default::default()
            };
            timeline.push(&snap, 1000.);
        }
        let points = timeline.points(&SeriesKey::CpuTemperature).unwrap();
        assert_eq!(
            points,
            vec![
                (0., Some(68.)),
                (1000., None),
                (2000., Some(67.)),
                (3000., Some(71.)),
                (4000., Some(69.)),
                (5000., None),
            ]
        );
    }
    /// A two-user machine: alice (the interface's user) in session 1, bob
    /// disconnected in session 2, the services in session 0.
    fn two_users() -> Vec<LogonSession> {
        vec![
            LogonSession {
                id: 2,
                user: "bob".into(),
                domain: "PC".into(),
                current: false,
                disconnected: true,
            },
            LogonSession {
                id: 1,
                user: "Alice".into(),
                domain: "PC".into(),
                current: true,
                disconnected: false,
            },
        ]
    }
    /// Megabytes, which the memory column tells apart.
    const MB: u64 = 1 << 20;
    fn user_processes() -> Vec<ProcessRow> {
        procs_from(&[
            json!({"pid":4,"ppid":0,"sessionId":0,"createTime":1,"name":"System","windowsProcess":true,"windowsCore":true,"cpu":1,"privateWs":100 * MB}),
            json!({"pid":10,"ppid":4,"sessionId":0,"createTime":2,"name":"service.exe","path":"C:/svc/service.exe","cpu":2,"privateWs":200 * MB}),
            json!({"pid":20,"ppid":10,"sessionId":1,"createTime":3,"name":"editor.exe","path":"C:/app/editor.exe","appId":"Contoso.Editor_abc!App","appWindow":true,"cpu":30,"privateWs":3000 * MB}),
            json!({"pid":21,"ppid":20,"sessionId":1,"createTime":4,"name":"editor.exe","path":"C:/app/editor.exe","appId":"Contoso.Editor_abc!App","cpu":5,"privateWs":500 * MB}),
            json!({"pid":22,"ppid":10,"sessionId":1,"createTime":5,"name":"zeta.exe","path":"C:/app/zeta.exe","cpu":0,"privateWs":50 * MB}),
            json!({"pid":30,"ppid":10,"sessionId":2,"createTime":6,"name":"editor.exe","path":"C:/app/editor.exe","appId":"Contoso.Editor_abc!App","appWindow":true,"cpu":7,"privateWs":700 * MB}),
            json!({"pid":31,"ppid":30,"sessionId":2,"createTime":7,"name":"editor.exe","path":"C:/app/editor.exe","appId":"Contoso.Editor_abc!App","cpu":8,"privateWs":800 * MB}),
            // No session is known for it, and nobody is signed in to session 3.
            json!({"pid":40,"ppid":0,"createTime":8,"name":"unknown.exe","cpu":0.5,"privateWs":30 * MB}),
            json!({"pid":41,"ppid":0,"sessionId":3,"createTime":9,"name":"logon.exe","cpu":0.25,"privateWs":10 * MB}),
        ])
    }
    struct Grouped<'a> {
        mode: ProcessView,
        query: &'a str,
        sort: &'a str,
        descending: bool,
        folds: &'a [&'a str],
        sections: &'a [&'a str],
        types: TypeGrouping,
        visibility: bool,
        open: bool,
    }
    impl Default for Grouped<'_> {
        fn default() -> Self {
            Self {
                mode: ProcessView::List,
                query: "",
                sort: "cpu",
                descending: true,
                folds: &[],
                sections: &[],
                types: TypeGrouping::Auto,
                visibility: false,
                open: false,
            }
        }
    }
    fn grouped_rows(
        processes: &[ProcessRow],
        sessions: &[LogonSession],
        view: Grouped<'_>,
    ) -> Vec<Row> {
        let empty = HashSet::new();
        let users = UserGroups::new(sessions);
        let folds = view.folds.iter().map(|id| (*id).to_owned()).collect();
        let sections = view.sections.iter().map(|id| (*id).to_owned()).collect();
        let rules = crate::visibility::Rules::default();
        process_rows(
            &snap_of(processes.to_vec()),
            ProcessOptions {
                mode: view.mode,
                query: view.query,
                sort: col(view.sort),
                descending: view.descending,
                expanded: &empty,
                search_folds: &empty,
                tree_expanded: &empty,
                sections: &sections,
                hosted: &HashMap::new(),
                visibility: view.visibility.then_some(&rules),
                featured: None,
                users: Some(&users),
                user_folds: &folds,
                type_grouping: view.types,
                open: view.open,
            },
        )
    }
    /// Each user heading's key with the PIDs listed under it, in order.
    fn by_user(rows: &[Row]) -> Vec<(String, Vec<u32>)> {
        let mut groups: Vec<(String, Vec<u32>)> = Vec::new();
        for row in rows {
            if row.user.is_some() {
                groups.push((row.key.clone(), Vec::new()));
            } else if row.section.is_none() {
                assert!(row.nested, "{} is outside every user group", row.key);
                groups.last_mut().expect("a heading first").1.push(pid(row));
            }
        }
        groups
    }

    #[test]
    fn the_grouping_follows_the_signed_in_users_until_a_choice_is_saved() {
        assert_eq!(UserGrouping::parse(&Value::Null), UserGrouping::Auto);
        assert_eq!(UserGrouping::parse(&json!(true)), UserGrouping::Auto);
        assert_eq!(UserGrouping::parse(&json!("sometimes")), UserGrouping::Auto);
        for mode in UserGrouping::ALL {
            assert_eq!(UserGrouping::parse(&json!(mode.key())), mode);
        }
        // Unsaved: only while several users are signed in.
        assert!(!UserGrouping::Auto.groups(0));
        assert!(!UserGrouping::Auto.groups(1));
        assert!(UserGrouping::Auto.groups(2));
        // A saved choice wins either way; without a known session there is
        // nobody to group by.
        assert!(!UserGrouping::On.groups(0));
        assert!(UserGrouping::On.groups(1));
        assert!(UserGrouping::On.groups(3));
        for users in 0..4 {
            assert!(!UserGrouping::Off.groups(users));
        }
        let one = [LogonSession {
            id: 1,
            user: "alice".into(),
            domain: "PC".into(),
            current: true,
            disconnected: false,
        }];
        assert!(UserGroups::grouping(&one, UserGrouping::Auto).is_none());
        assert!(UserGroups::grouping(&one, UserGrouping::On).is_some());
        assert!(UserGroups::grouping(&two_users(), UserGrouping::Auto).is_some());
        assert!(UserGroups::grouping(&two_users(), UserGrouping::Off).is_none());
        assert!(UserGroups::grouping(&[], UserGrouping::On).is_none());
    }

    #[test]
    fn sessions_of_one_user_are_one_group_and_one_signed_in_user() {
        // The same account at the console and over a remote connection, the
        // name in another case; a session at the sign-in screen has no user.
        let sessions = [
            LogonSession {
                id: 1,
                user: "Alice".into(),
                domain: "PC".into(),
                current: true,
                disconnected: false,
            },
            LogonSession {
                id: 4,
                user: "alice".into(),
                domain: "pc".into(),
                current: false,
                disconnected: true,
            },
            LogonSession {
                id: 5,
                user: "".into(),
                domain: "".into(),
                current: false,
                disconnected: false,
            },
        ];
        let users = UserGroups::new(&sessions);
        assert_eq!(users.users(), 1);
        assert_eq!(users.groups.len(), 2);
        assert_eq!(users.groups[0].id, "user:pc\\alice");
        assert_eq!(users.groups[0].name, "Alice");
        // Connected in one of the sessions: not disconnected.
        assert_eq!(
            users.groups[0].heading,
            UserHeading {
                system: false,
                current: true,
                disconnected: false
            }
        );
        assert!(users.groups[1].heading.system);
        assert!(!UserGrouping::Auto.groups(users.users()));
        let session = |id: u32| ProcessRow {
            pid: 1,
            session_id: id,
            ..Default::default()
        };
        assert_eq!(users.id_of(&session(1)), "user:pc\\alice");
        assert_eq!(users.id_of(&session(4)), "user:pc\\alice");
        for other in [0, 3, 5] {
            assert_eq!(users.id_of(&session(other)), "system");
        }
        assert_eq!(users.id_of(&session(99)), "system");
    }

    #[test]
    fn user_groups_keep_their_order_and_tell_equal_names_apart() {
        let sessions = [
            LogonSession {
                id: 7,
                user: "zoe".into(),
                domain: "PC".into(),
                current: false,
                disconnected: true,
            },
            LogonSession {
                id: 3,
                user: "sam".into(),
                domain: "CORP".into(),
                current: false,
                disconnected: false,
            },
            LogonSession {
                id: 2,
                user: "Sam".into(),
                domain: "PC".into(),
                current: true,
                disconnected: false,
            },
            LogonSession {
                id: 5,
                user: "adam".into(),
                domain: "PC".into(),
                current: false,
                disconnected: false,
            },
        ];
        let users = UserGroups::new(&sessions);
        assert_eq!(users.users(), 4);
        // The interface's user, the others by name, then the system.
        assert_eq!(
            users
                .groups
                .iter()
                .map(|group| group.name.as_str())
                .collect::<Vec<_>>(),
            ["PC\\Sam", "adam", "CORP\\sam", "zoe", ""]
        );
        assert!(users.groups[0].heading.current);
        assert!(users.groups[3].heading.disconnected);
        assert!(!users.groups[2].heading.disconnected);
        assert_eq!(users.groups[4].id, "system");
    }

    #[test]
    fn a_user_group_knows_the_sessions_its_user_is_signed_in_to() {
        let sessions = [
            LogonSession {
                id: 7,
                user: "Sam".into(),
                domain: "PC".into(),
                current: false,
                disconnected: true,
            },
            LogonSession {
                id: 3,
                user: "sam".into(),
                domain: "CORP".into(),
                current: false,
                disconnected: false,
            },
            LogonSession {
                id: 2,
                user: "sam".into(),
                domain: "pc".into(),
                current: true,
                disconnected: false,
            },
        ];
        let users = UserGroups::new(&sessions);
        // One user in two sessions, apart from the same name in another domain.
        assert_eq!(users.sessions_of("user:pc\\sam"), [7, 2]);
        assert_eq!(users.sessions_of("user:corp\\sam"), [3]);
        assert!(users.sessions_of("system").is_empty());
        assert!(users.sessions_of("user:pc\\zoe").is_empty());
    }

    #[test]
    fn every_view_lists_each_users_processes_under_one_heading() {
        let processes = user_processes();
        for &mode in ProcessView::ALL {
            let rows = grouped_rows(
                &processes,
                &two_users(),
                Grouped {
                    mode,
                    sort: "pid",
                    descending: false,
                    ..Default::default()
                },
            );
            let groups = by_user(&rows);
            assert_eq!(
                groups
                    .iter()
                    .map(|group| group.0.as_str())
                    .collect::<Vec<_>>(),
                ["u:user:pc\\alice", "u:user:pc\\bob", "u:system"],
                "{mode}"
            );
            // A process whose parent belongs to another user is a root of its
            // own user's tree; folded branches and app members stay folded.
            let expected: [&[u32]; 3] = match mode {
                ProcessView::List => [&[20, 21, 22], &[30, 31], &[4, 10, 40, 41]],
                ProcessView::Apps => [&[20, 22], &[30], &[4, 10, 40, 41]],
                ProcessView::Tree => [&[20, 22], &[30], &[4, 40, 41]],
                // The treemap draws the rows of the apps view.
                ProcessView::Treemap => [&[20, 22], &[30], &[4, 10, 40, 41]],
            };
            for (group, expected) in groups.iter().zip(expected) {
                assert_eq!(group.1, expected, "{mode} {}", group.0);
            }
            // A heading counts and adds up all of its user's processes.
            let headings: Vec<&Row> = rows.iter().filter(|row| row.user.is_some()).collect();
            assert_eq!(
                headings
                    .iter()
                    .map(|row| (
                        row.member_count(),
                        row.metric(col("cpu")),
                        row.metric(col("mem"))
                    ))
                    .collect::<Vec<_>>(),
                [
                    (3, Some(35.), Some((3550 * MB) as f64)),
                    (2, Some(15.), Some((1500 * MB) as f64)),
                    (4, Some(3.75), Some((340 * MB) as f64)),
                ],
                "{mode}"
            );
            for heading in headings {
                assert_eq!(heading.section, Some(USER_SECTION));
                assert!(heading.expandable && heading.expanded && !heading.nested);
                assert_eq!(heading.entry_count(), Some(heading.member_count()));
                assert_eq!(heading.metric(col("pid")), None);
            }
        }
    }

    #[test]
    fn the_same_app_of_two_users_is_two_rows_with_their_own_keys() {
        let processes = user_processes();
        let rows = grouped_rows(
            &processes,
            &two_users(),
            Grouped {
                mode: ProcessView::Apps,
                ..Default::default()
            },
        );
        let apps: Vec<&Row> = rows
            .iter()
            .filter(|row| row.section.is_none() && row.member_count() == 2)
            .collect();
        let app = app_key(&processes, &processes[2]);
        assert_eq!(
            apps.iter().map(|row| row.key.clone()).collect::<Vec<_>>(),
            [
                scoped_key(&app, "user:pc\\alice"),
                scoped_key(&app, "user:pc\\bob")
            ]
        );
        assert_eq!(apps[0].metric(col("cpu")), Some(35.));
        assert_eq!(apps[1].metric(col("cpu")), Some(15.));
        assert_eq!(
            split_scope(&apps[1].key),
            (app.as_str(), Some("user:pc\\bob"))
        );
        assert_eq!(split_scope(&app), (app.as_str(), None));
        let mut keys: Vec<&str> = rows.iter().map(|row| row.key.as_str()).collect();
        keys.sort_unstable();
        keys.dedup();
        assert_eq!(keys.len(), rows.len());
        // Unfolding one user's app leaves the other user's folded.
        let empty = HashSet::new();
        let users = UserGroups::new(&two_users());
        let expanded = HashSet::from([apps[1].key.clone()]);
        let rows = process_rows(
            &snap_of(processes),
            ProcessOptions {
                mode: ProcessView::Apps,
                query: "",
                sort: ProcessColumn::Cpu,
                descending: true,
                expanded: &expanded,
                search_folds: &empty,
                tree_expanded: &empty,
                sections: &empty,
                hosted: &HashMap::new(),
                visibility: None,
                featured: None,
                users: Some(&users),
                user_folds: &empty,
                type_grouping: TypeGrouping::Auto,
                open: false,
            },
        );
        assert_eq!(
            by_user(&rows),
            [
                ("u:user:pc\\alice".to_owned(), vec![20, 22]),
                ("u:user:pc\\bob".to_owned(), vec![30, 31, 30]),
                ("u:system".to_owned(), vec![10, 4, 40, 41]),
            ]
        );
    }

    #[test]
    fn sorting_categories_search_and_visibility_work_inside_each_user() {
        let processes = user_processes();
        let ordered = |sort: &str, descending: bool| {
            by_user(&grouped_rows(
                &processes,
                &two_users(),
                Grouped {
                    sort,
                    descending,
                    ..Default::default()
                },
            ))
            .into_iter()
            .map(|group| group.1)
            .collect::<Vec<_>>()
        };
        // The order inside a group follows the column; the groups stay put.
        assert_eq!(
            ordered("cpu", true),
            [vec![20, 21, 22], vec![31, 30], vec![10, 4, 40, 41]]
        );
        assert_eq!(
            ordered("cpu", false),
            [vec![22, 21, 20], vec![30, 31], vec![41, 40, 4, 10]]
        );
        assert_eq!(
            ordered("mem", true),
            [vec![20, 21, 22], vec![31, 30], vec![10, 4, 40, 41]]
        );
        // Sorted by name, every user has their own categories; folding a
        // category folds it for every user, and the rows stay unique.
        let named = |sections: &[&str]| {
            grouped_rows(
                &processes,
                &two_users(),
                Grouped {
                    mode: ProcessView::Apps,
                    sort: "name",
                    descending: false,
                    sections,
                    ..Default::default()
                },
            )
        };
        let headings = |rows: &[Row]| {
            rows.iter()
                .filter(|row| row.section.is_some())
                .map(|row| (row.key.clone(), row.nested, row.expanded))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            headings(&named(&[])),
            [
                ("u:user:pc\\alice".to_owned(), false, true),
                ("s:apps|user:pc\\alice".to_owned(), true, true),
                ("s:background|user:pc\\alice".to_owned(), true, true),
                ("u:user:pc\\bob".to_owned(), false, true),
                ("s:apps|user:pc\\bob".to_owned(), true, true),
                ("u:system".to_owned(), false, true),
                ("s:background|system".to_owned(), true, true),
                ("s:windows|system".to_owned(), true, true),
            ]
        );
        // Always grouping keeps the same nested categories for another sort.
        let always_cpu = grouped_rows(
            &processes,
            &two_users(),
            Grouped {
                mode: ProcessView::Apps,
                sort: "cpu",
                descending: true,
                types: TypeGrouping::On,
                ..Default::default()
            },
        );
        assert_eq!(headings(&always_cpu), headings(&named(&[])));
        let folded = named(&["apps"]);
        assert!(
            headings(&folded)
                .iter()
                .all(|(key, _, expanded)| *expanded != key.starts_with("s:apps|"))
        );
        assert_eq!(
            by_user(&folded),
            [
                ("u:user:pc\\alice".to_owned(), vec![22]),
                ("u:user:pc\\bob".to_owned(), vec![]),
                ("u:system".to_owned(), vec![41, 10, 40, 4]),
            ]
        );
        // A search keeps the groups with a match, unfolded; a heading adds up
        // what it lists.
        let found = grouped_rows(
            &processes,
            &two_users(),
            Grouped {
                query: "editor",
                folds: &["user:pc\\bob", "system"],
                ..Default::default()
            },
        );
        assert_eq!(
            by_user(&found),
            [
                ("u:user:pc\\alice".to_owned(), vec![20, 21]),
                ("u:user:pc\\bob".to_owned(), vec![31, 30]),
            ]
        );
        assert_eq!(found[0].member_count(), 2);
        assert_eq!(found[0].metric(col("cpu")), Some(35.));
        // The visibility rules hide Windows components before the grouping.
        let hidden = grouped_rows(
            &processes,
            &two_users(),
            Grouped {
                visibility: true,
                ..Default::default()
            },
        );
        let system = hidden.iter().find(|row| row.key == "u:system").unwrap();
        assert_eq!(system.member_count(), 3);
        assert_eq!(by_user(&hidden)[2].1, [10, 40, 41]);
    }

    #[test]
    fn the_open_list_shows_every_row_whatever_is_folded() {
        let processes = user_processes();
        let every = processes.iter().map(|p| p.pid).collect::<HashSet<_>>();
        for (mode, sort) in [
            (ProcessView::Apps, "name"),
            (ProcessView::Apps, "pid"),
            (ProcessView::Tree, "pid"),
            (ProcessView::List, "name"),
        ] {
            // Every user, category, app and branch folded.
            let view = |open| Grouped {
                mode,
                sort,
                descending: false,
                folds: &["user:pc\\alice", "user:pc\\bob", "system"],
                sections: &["apps", "background", "windows"],
                open,
                ..Default::default()
            };
            let folded = grouped_rows(&processes, &two_users(), view(false));
            let open = grouped_rows(&processes, &two_users(), view(true));
            assert!(folded.iter().all(|row| row.user.is_some()), "{mode} {sort}");
            assert_eq!(
                pids(&open).into_iter().collect::<HashSet<_>>(),
                every,
                "{mode} {sort}"
            );
            assert!(open.iter().all(|row| !row.expandable || row.expanded));
        }
        // The app's members are listed below it.
        let apps = grouped_rows(
            &processes,
            &two_users(),
            Grouped {
                mode: ProcessView::Apps,
                sort: "pid",
                descending: false,
                open: true,
                ..Default::default()
            },
        );
        assert!(apps.iter().any(|row| row.depth == 1 && pid(row) == 21));
    }

    #[test]
    fn a_folded_user_shows_only_a_heading_with_its_totals() {
        let processes = user_processes();
        for &mode in ProcessView::ALL {
            let rows = grouped_rows(
                &processes,
                &two_users(),
                Grouped {
                    mode,
                    folds: &["user:pc\\alice", "nobody"],
                    ..Default::default()
                },
            );
            assert_eq!(rows[0].key, "u:user:pc\\alice", "{mode}");
            assert_eq!(rows[0].member_count(), 3);
            assert_eq!(rows[0].metric(col("cpu")), Some(35.));
            // The treemap draws no headings to unfold: every program shows.
            if mode == ProcessView::Treemap {
                assert!(rows[0].expanded);
                assert_eq!(by_user(&rows)[0].1.len(), 2);
                continue;
            }
            assert!(rows[0].expandable && !rows[0].expanded);
            assert_eq!(rows[1].key, "u:user:pc\\bob", "{mode}");
            assert!(rows[1].expanded);
        }
    }

    #[test]
    fn one_signed_in_user_and_the_system_are_two_groups_when_always_grouped() {
        let processes = user_processes();
        let sessions = [LogonSession {
            id: 1,
            user: "alice".into(),
            domain: "PC".into(),
            current: true,
            disconnected: false,
        }];
        let users = UserGroups::grouping(&sessions, UserGrouping::On).unwrap();
        let empty = HashSet::new();
        let hosted = HashMap::new();
        let options = |users| ProcessOptions {
            mode: ProcessView::List,
            query: "",
            sort: ProcessColumn::Pid,
            descending: false,
            expanded: &empty,
            search_folds: &empty,
            tree_expanded: &empty,
            sections: &empty,
            hosted: &hosted,
            visibility: None,
            featured: None,
            users,
            user_folds: &empty,
            type_grouping: TypeGrouping::Auto,
            open: false,
        };
        let rows = process_rows(&snap_of(processes.clone()), options(Some(&users)));
        // Session 2 has no signed-in user here: its processes are the system's.
        assert_eq!(
            by_user(&rows),
            [
                ("u:user:pc\\alice".to_owned(), vec![20, 21, 22]),
                ("u:system".to_owned(), vec![4, 10, 30, 31, 40, 41]),
            ]
        );
        // Not grouped, the list is what it was: no heading, nothing nested,
        // the keys without a user.
        let plain = process_rows(&snap_of(processes), options(None));
        assert_eq!(pids(&plain), [4, 10, 20, 21, 22, 30, 31, 40, 41]);
        assert!(plain.iter().all(|row| row.user.is_none() && !row.nested));
        assert!(plain.iter().all(|row| split_scope(&row.key).1.is_none()));
    }

    #[test]
    fn task_manager_grouping_can_show_for_other_sorts_and_be_turned_off() {
        let processes = procs_from(&[
            json!({"pid":10,"createTime":1,"name":"editor.exe","appWindow":true,"cpu":1,"privateWs":10}),
            json!({"pid":20,"createTime":2,"name":"helper.exe","cpu":9,"privateWs":90}),
            json!({"pid":30,"createTime":3,"name":"svchost.exe","windowsCore":true,"windowsProcess":true,"cpu":5,"privateWs":50}),
            json!({"pid":40,"createTime":4,"name":"tool.exe","appWindow":true,"cpu":7,"privateWs":70}),
        ]);
        let listed = |sort: &str, grouping: TypeGrouping, folded: &[&str]| {
            let sections: HashSet<String> = folded.iter().map(|id| (*id).to_owned()).collect();
            let empty = HashSet::new();
            process_rows(
                &snap_of(processes.clone()),
                ProcessOptions {
                    mode: ProcessView::List,
                    query: "",
                    sort: col(sort),
                    descending: sort != "name",
                    expanded: &empty,
                    search_folds: &empty,
                    tree_expanded: &empty,
                    sections: &sections,
                    hosted: &HashMap::new(),
                    visibility: None,
                    featured: None,
                    users: None,
                    user_folds: &empty,
                    type_grouping: grouping,
                    open: false,
                },
            )
        };
        let sections = |rows: &[Row]| {
            rows.iter()
                .filter_map(|row| row.section)
                .collect::<Vec<_>>()
        };
        // Automatic keeps the three categories for the name order only.
        let named = listed("name", TypeGrouping::Auto, &[]);
        assert_eq!(sections(&named), ["apps", "background", "windows"]);
        assert_eq!(pids(&named), [10, 40, 20, 30]);
        let by_cpu = listed("cpu", TypeGrouping::Auto, &[]);
        assert!(sections(&by_cpu).is_empty());
        assert_eq!(pids(&by_cpu), [20, 40, 30, 10]);
        // Always keeps them for any sort, with each group sorted on its own.
        let always = listed("cpu", TypeGrouping::On, &[]);
        assert_eq!(sections(&always), ["apps", "background", "windows"]);
        assert_eq!(pids(&always), [40, 10, 20, 30]);
        // A folded category folds its rows, as in the name order.
        let folded = listed("cpu", TypeGrouping::On, &["background"]);
        assert_eq!(sections(&folded), ["apps", "background", "windows"]);
        assert_eq!(pids(&folded), [40, 10, 30]);
        assert!(
            folded
                .iter()
                .find(|row| row.section == Some("background"))
                .is_some_and(|row| !row.expanded)
        );
        // Never leaves the name order as one list too.
        let off = listed("name", TypeGrouping::Off, &[]);
        assert!(sections(&off).is_empty());
        assert_eq!(pids(&off), [10, 20, 30, 40]);
    }

    #[test]
    fn an_app_two_users_run_keeps_a_history_for_each_of_them() {
        // A packaged app: each user's processes run as the same app.
        let process = |pid: u32, session: u32, cpu: f32| ProcessRow {
            pid,
            session_id: session,
            create_time: ProcessBirthMs(1),
            name: "app.exe".into(),
            path: Some("C:/app.exe".into()),
            app_id: Some("Contoso.App_abc!App".into()),
            cpu,
            private_ws: (cpu * 100.) as u64,
            ..Default::default()
        };
        let app = "g:app:contoso.app_abc!app";
        let (alice, bob) = ("user:pc\\alice", "user:pc\\bob");
        let cpu = |timeline: &Timeline, scope: Option<&str>| {
            let id = scope.map_or(app.to_owned(), |user| scoped_key(app, user));
            timeline
                .points(&SeriesKey::GroupCpu(id))
                .map(|points| points.into_iter().map(|point| point.1).collect::<Vec<_>>())
        };
        let mut timeline = Timeline::new();
        let mut at = 0;
        let mut push = |timeline: &mut Timeline, processes: Vec<ProcessRow>| {
            timeline.push(
                &Snapshot {
                    timestamp: at,
                    sessions: two_users(),
                    processes,
                    ..Default::default()
                },
                1000.,
            );
            at += 1000;
        };
        // Alice alone: her history is the app's.
        push(&mut timeline, vec![process(1, 1, 10.), process(2, 1, 5.)]);
        push(&mut timeline, vec![process(1, 1, 20.), process(2, 1, 5.)]);
        assert_eq!(cpu(&timeline, None), Some(vec![Some(15.), Some(25.)]));
        assert_eq!(cpu(&timeline, Some(alice)), cpu(&timeline, None));
        // Bob starts it too: each keeps their own from here on, Alice with
        // what she ran before.
        push(
            &mut timeline,
            vec![process(1, 1, 30.), process(2, 1, 5.), process(3, 2, 40.)],
        );
        assert_eq!(
            cpu(&timeline, None),
            Some(vec![Some(15.), Some(25.), Some(75.)])
        );
        assert_eq!(
            cpu(&timeline, Some(alice)),
            Some(vec![Some(15.), Some(25.), Some(35.)])
        );
        assert_eq!(cpu(&timeline, Some(bob)), Some(vec![Some(40.)]));
        assert_eq!(
            timeline
                .points(&SeriesKey::GroupMem(scoped_key(app, bob)))
                .unwrap()
                .last(),
            Some(&(2000., Some(4000.)))
        );
        // Alice quits: Bob's history goes on, hers ends.
        push(&mut timeline, vec![process(3, 2, 50.)]);
        assert_eq!(cpu(&timeline, Some(bob)), Some(vec![Some(40.), Some(50.)]));
        assert_eq!(cpu(&timeline, Some(alice)), None);
        // The app gone, nothing is kept.
        push(&mut timeline, vec![]);
        assert_eq!(cpu(&timeline, None), None);
        assert_eq!(cpu(&timeline, Some(bob)), None);
        assert!(timeline.shared.is_empty());
    }

    #[test]
    fn base_priorities_name_only_the_classes() {
        let class = |base: i32| {
            priority_class(&ProcessRow {
                base_priority: base,
                ..Default::default()
            })
        };
        assert_eq!(class(4), Some("idle"));
        assert_eq!(class(8), Some("normal"));
        assert_eq!(class(13), Some("high"));
        assert_eq!(class(24), Some("realtime"));
        // services.exe and smss.exe sit between the classes.
        assert_eq!(class(9), None);
        assert_eq!(class(11), None);
        assert_eq!(priority_class(&ProcessRow::default()), None);
        assert_eq!(
            priority_neighbours(9),
            (Some((8, "normal")), Some((10, "aboveNormal")))
        );
        assert_eq!(
            priority_neighbours(11),
            (Some((10, "aboveNormal")), Some((13, "high")))
        );
        assert_eq!(priority_neighbours(2), (None, Some((4, "idle"))));
    }

    #[test]
    fn npu_history_follows_the_adapter_across_missing_samples_and_slot_changes() {
        let mut timeline = Timeline::new();
        let adapter = |id: &str, util: Option<f32>| NpuStats {
            id: id.into(),
            util,
            ..Default::default()
        };
        for (at, devices) in [
            (1, vec![adapter("a", Some(72.)), adapter("b", Some(0.))]),
            (2, vec![adapter("b", None)]),
            (3, vec![]),
            (4, vec![adapter("b", Some(36.))]),
        ] {
            timeline.push(
                &Snapshot {
                    timestamp: at,
                    hardware: Hardware {
                        npus: devices,
                        ..Default::default()
                    },
                    ..Default::default()
                },
                1000.,
            );
        }
        assert_eq!(
            timeline.points(&SeriesKey::NpuUtil("b".into())).unwrap(),
            [(1., Some(0.)), (2., None), (3., None), (4., Some(36.))]
        );
        assert_eq!(timeline.max_value(&SeriesKey::NpuUtil("b".into())), 36.);
        assert_eq!(
            timeline.max_value(&SeriesKey::NpuUtil("missing".into())),
            0.
        );
    }

    #[test]
    fn arm64_emi_power_series_record_without_package_and_preserve_zero_baselines() {
        use argus_core::hardware::{CpuPower, GpuInfo, GpuPowerSource, GpuStats, NpuPowerSource};
        use std::sync::Arc;

        let mut timeline = Timeline::new();
        let mut gpu_info = GpuInfo::default();
        gpu_info.id = "70103".into();
        gpu_info.name = "Adreno 741".into();
        gpu_info.integrated = true;
        let snapshot = Snapshot {
            timestamp: 1000,
            hardware: Hardware {
                power: CpuPower {
                    package: None,
                    cores: Some(10.5),
                    graphics: Some(0.0),
                    memory: Some(0.0),
                    npu: Some(0.0),
                    system: Some(26.0),
                    soc: Some(1.25),
                    ..Default::default()
                },
                gpus: vec![GpuStats {
                    info: Arc::new(gpu_info),
                    board_power: Some(0.0),
                    power_source: Some(GpuPowerSource::EnergyMeter),
                    ..Default::default()
                }],
                npus: vec![NpuStats {
                    id: "72145".into(),
                    name: "Hexagon NPU".into(),
                    util: Some(0.0),
                    power_watts: Some(0.0),
                    power_source: Some(NpuPowerSource::EnergyMeter),
                    ..Default::default()
                }],
                ..Default::default()
            },
            ..Default::default()
        };
        timeline.push(&snapshot, 60_000.);

        assert!(timeline.points(&SeriesKey::PowerPackage).is_none());
        assert_eq!(
            timeline.points(&SeriesKey::PowerCores).unwrap(),
            [(1000., Some(10.5))]
        );
        assert_eq!(
            timeline.points(&SeriesKey::PowerMemory).unwrap(),
            [(1000., Some(0.0))]
        );
        assert_eq!(
            timeline.points(&SeriesKey::PowerNpu).unwrap(),
            [(1000., Some(0.0))]
        );
        assert_eq!(
            timeline.points(&SeriesKey::PowerSystem).unwrap(),
            [(1000., Some(26.0))]
        );
        assert_eq!(
            timeline.points(&SeriesKey::PowerSoc).unwrap(),
            [(1000., Some(1.25))]
        );
        assert_eq!(
            SeriesKey::from_path(&snapshot, "hardware.gpus.0.boardPower"),
            Some(SeriesKey::GpuBoardPower("70103".into()))
        );
        assert_eq!(
            timeline
                .points(&SeriesKey::GpuBoardPower("70103".into()))
                .unwrap(),
            [(1000., Some(0.0))]
        );
        assert_eq!(
            SeriesKey::from_path(&snapshot, "hardware.npus.0.powerWatts"),
            Some(SeriesKey::NpuPower("72145".into()))
        );
        assert_eq!(
            timeline
                .points(&SeriesKey::NpuPower("72145".into()))
                .unwrap(),
            [(1000., Some(0.0))]
        );
    }

    #[test]
    fn folded_search_pid_prefix_and_path_normalization_avoid_allocations_without_changing_matches()
    {
        assert!(contains_folded("System Idle Process", "idle"));
        assert!(contains_folded("SVCHOST.EXE", "svchost.exe"));
        assert!(!contains_folded("abc", "abcd"));
        assert!(contains_folded("文字处理", "处理"));
        assert!(contains_folded("anything", ""));

        assert!(pid_starts_with(0, "0"));
        assert!(pid_starts_with(42108, "421"));
        assert!(!pid_starts_with(42108, "422"));

        assert_eq!(
            normalized_image_path(r"\\?\C:/Program Files/Contoso\App.EXE"),
            r"c:\program files\contoso\app.exe"
        );
        assert_eq!(
            normalized_image_path(r"//?/UNC/Server/Share/Tool.EXE"),
            r"\\server\share\tool.exe"
        );
    }
}
