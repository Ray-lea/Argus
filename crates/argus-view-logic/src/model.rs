//! Renderer-independent view state and deterministic process identity/grouping.
use crate::collation::{self, SortKey};
use crate::columns::{self, Format, ProcessColumn};
use crate::gpu_usage::{self, GpuUsage};
use argus_core::connections::Connection;
use argus_core::hardware::{DiskStats, Hardware};
use argus_core::services::ServiceInfo;
use argus_core::sessions::LogonSession;
use argus_core::startup::StartupItem;
use argus_core::{ProcessRow, Snapshot, WebViewRole};
use serde_json::Value;
use std::borrow::Cow;
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;
mod sensor_layout;
pub use sensor_layout::{PresentedCpuSensors, PresentedLimit, PresentedMetric, SensorFieldMask};

pub fn number(value: &Value, key: &str) -> f64 {
    value.get(key).and_then(Value::as_f64).unwrap_or(0.)
}
/// The processors' grid: the room it has and what a card needs.
pub struct CoreGrid {
    pub count: usize,
    pub width: f32,
    /// The height the grid has before the page scrolls.
    pub height: f32,
    /// The narrowest card with its whole caption on one line, and with its
    /// caption short of the frequency.
    pub caption_width: f32,
    pub short_caption_width: f32,
    /// The narrowest card, its caption hidden.
    pub plot_width: f32,
    /// The lowest plot before the page scrolls.
    pub plot_height: f32,
    /// The caption's row above the plot.
    pub header_height: f32,
    pub gap: f32,
}
/// What a card's caption shows, from the most to the least.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum CoreCaption {
    /// Number, frequency and load.
    Full,
    /// Number and load.
    Short,
    /// None: the plot takes the caption's row.
    Hidden,
}
/// The cards in so many columns and rows, what their captions show, and the
/// lowest the rows go before the page scrolls.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CoreArrangement {
    pub columns: usize,
    pub rows: usize,
    pub caption: CoreCaption,
    pub row_min: f32,
}
impl CoreGrid {
    /// A card's width in `columns`.
    pub fn card_width(&self, columns: usize) -> f32 {
        let columns = columns.max(1) as f32;
        (self.width - (columns - 1.) * self.gap) / columns
    }
    /// The lowest plot `width` wide before the page scrolls: no lower than
    /// `plot_height`, and no flatter than `CORE_PLOT_FLATTEST` until it is
    /// tall enough to read.
    fn plot_min(&self, width: f32) -> f32 {
        self.plot_height
            .max((width / CORE_PLOT_FLATTEST).min(CORE_PLOT_TALL_ENOUGH))
    }
    /// The cards in `columns`. The caption shows where the card is wide
    /// enough for it and the room leaves its row above a plot of readable
    /// shape; otherwise the plot takes the row.
    pub fn arrangement(&self, columns: usize) -> CoreArrangement {
        let columns = columns.max(1);
        let rows = self.count.div_ceil(columns).max(1);
        let width = self.card_width(columns);
        let share = (self.height - (rows - 1) as f32 * self.gap) / rows as f32;
        let plot = self.plot_min(width);
        let caption = if width >= self.short_caption_width && share >= self.header_height + plot {
            if width >= self.caption_width {
                CoreCaption::Full
            } else {
                CoreCaption::Short
            }
        } else {
            CoreCaption::Hidden
        };
        let header = if caption == CoreCaption::Hidden {
            0.
        } else {
            self.header_height
        };
        CoreArrangement {
            columns,
            rows,
            caption,
            row_min: header + plot,
        }
    }
    /// How readable `arrangement` is: its plots' size, less for text it
    /// hides, empty slots and scrolling.
    fn score(&self, arrangement: &CoreArrangement) -> f32 {
        let CoreArrangement {
            columns,
            rows,
            caption,
            row_min,
        } = *arrangement;
        let header = row_min - self.plot_min(self.card_width(columns));
        let share = (self.height - (rows - 1) as f32 * self.gap) / rows as f32;
        let plot = share.max(row_min) - header;
        let mut score = (self.card_width(columns) / CORE_PLOT_BALANCED).min(plot);
        score *= match caption {
            CoreCaption::Full => 1.,
            CoreCaption::Short => CORE_CAPTION_SHORT,
            CoreCaption::Hidden => CORE_CAPTION_HIDDEN,
        };
        let empty = rows * columns - self.count;
        if empty > 0 {
            // A last row of a few cards keeps less than one with a single gap.
            score *= CORE_GRID_GAPPED * (1. - 0.5 * empty as f32 / columns as f32);
        }
        let needed = rows as f32 * (row_min + self.gap) - self.gap;
        if needed > self.height {
            // Scrolling hides part of the grid: the more, the worse.
            score *= (self.height.max(0.) / needed).powi(3);
        }
        score
    }
}
/// A plot this many times as wide as it is tall is as readable as it gets
/// for its height: wider ones count by their height, taller ones by their
/// width (the native task manager's are about as wide).
const CORE_PLOT_BALANCED: f32 = 1.4;
/// The flattest a plot gets before the page scrolls: past it, curves read as
/// lines.
const CORE_PLOT_FLATTEST: f32 = 2.8;
/// A plot this tall reads well however wide it is.
const CORE_PLOT_TALL_ENOUGH: f32 = 64.;
/// What a card keeps of its plot size when its caption leaves out the
/// frequency, or hides: a caption hides only for much larger plots.
const CORE_CAPTION_SHORT: f32 = 0.93;
const CORE_CAPTION_HIDDEN: f32 = 0.72;
/// What a grid with empty slots keeps of its plot size when compared with a
/// full one: a full grid is chosen unless its plots are much smaller.
const CORE_GRID_GAPPED: f32 = 0.8;
/// Prefer full rows of readable plots; keep a near-equal layout while
/// resizing. Cards go narrower than their caption, leaving out the frequency
/// and then the whole caption, so that a small area takes more columns of
/// plots of a readable shape (as the native task manager's) rather than
/// fewer columns of flat strips. Empty slots remain where no full grid fits
/// with plots of a readable shape (a prime count, or one whose divisors are
/// all too wide or too tall), or where its plots would be much smaller.
/// Where nothing fits the height, the grid that needs the least scrolling.
pub fn core_grid_columns(size: &CoreGrid, previous: usize) -> CoreArrangement {
    if size.count <= 1 || size.width <= 0. {
        return size.arrangement(1);
    }
    let limit = (((size.width + size.gap) / (size.plot_width + size.gap)).floor() as usize)
        .max(1)
        .min(size.count);
    let mut best = size.arrangement(limit);
    let mut best_score = 0.;
    for columns in 1..=limit {
        let arrangement = size.arrangement(columns);
        let score = size.score(&arrangement);
        if score > best_score {
            best = arrangement;
            best_score = score;
        }
    }
    if previous > 0 && previous <= limit {
        let current = size.arrangement(previous);
        let score = size.score(&current);
        // A small dead band prevents one-pixel drags from repeatedly moving
        // cores, but does not keep captions hidden that the best shows.
        if score > 0. && best_score <= score * 1.08 && current.caption <= best.caption {
            return current;
        }
    }
    // With no room at all, the fewest rows.
    best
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

/// Identity and independent GPU/network sources can precede native counters.
pub fn process_metric(process: &ProcessRow, col: ProcessColumn) -> Option<f64> {
    col.process_metric(process)
}

pub fn shared_host(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        "msedgewebview2.exe"
            | "svchost.exe"
            | "dllhost.exe"
            | "rundll32.exe"
            | "conhost.exe"
            | "runtimebroker.exe"
            | "applicationframehost.exe"
            | "taskhostw.exe"
            | "taskhost.exe"
            | "wudfhost.exe"
            | "node.exe"
            | "python.exe"
            | "pythonw.exe"
            | "java.exe"
            | "javaw.exe"
            | "dotnet.exe"
            | "wscript.exe"
            | "cscript.exe"
            | "cmd.exe"
            | "powershell.exe"
            | "pwsh.exe"
    )
}
pub fn application_key(p: &ProcessRow) -> String {
    if let Some(web) = &p.web_view {
        return format!("g:webview:{}:{}", web.browser_pid, web.browser_create_time);
    }
    let path = p.path.as_deref().unwrap_or("");
    if path.is_empty() || shared_host(&p.name) {
        return format!("g:instance:{}", identity(p));
    }
    format!("g:image:{}", normalized_image_path(path))
}

pub fn normalized_image_path(path: &str) -> String {
    let path = path.replace('/', "\\").to_lowercase();
    path.strip_prefix(r"\\?\unc\")
        .map(|s| format!(r"\\{s}"))
        .unwrap_or_else(|| path.strip_prefix(r"\\?\").unwrap_or(&path).to_owned())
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
fn web_role(p: &ProcessRow) -> Option<String> {
    let web = p.web_view.as_deref()?;
    if matches!(web.role, WebViewRole::Unknown) {
        return None;
    }
    Some(argus_core::i18n::text(&format!(
        "processes.webView.role.{}",
        web.role.as_str()
    )))
}
/// The text beside a process titled by its executable name or WebView2 host.
fn process_detail(p: &ProcessRow) -> String {
    match web_role(p) {
        Some(role) => format!("{} · {role}", p.name),
        None if web_title(p).is_some() => p.name.as_ref().to_owned(),
        None => p.description.as_deref().unwrap_or("").to_owned(),
    }
}
/// "Service Host: DNS Client" for a service host, which its description does not tell apart.
fn service_title(p: &ProcessRow, hosted: &HashMap<u64, Vec<String>>) -> Option<String> {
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
    pub const fn key(self) -> &'static str {
        match self {
            Self::Apps => "apps",
            Self::Background => "background",
            Self::Windows => "windows",
            Self::User => USER_SECTION,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GroupKind {
    App,
    Section {
        kind: SectionKind,
        entry_count: usize,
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
    Service(Arc<ServiceInfo>),
    Startup(Arc<StartupItem>),
    Connection(Arc<Connection>),
    ConnectionGroup {
        pid: Option<u32>,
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
        icon: Option<u32>,
        count: usize,
        app_key: String,
        key: String,
        title: String,
    ) -> Self {
        Self::empty_item(
            RowKind::ConnectionGroup {
                pid,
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
            GroupKind::Section { kind, entry_count },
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

    pub fn visible_members(&self) -> RowMembers<'_> {
        match &self.kind {
            RowKind::Process { snapshot, index } => RowMembers {
                processes: &snapshot.processes,
                indices: std::slice::from_ref(index),
                pos: 0,
            },
            RowKind::ProcessGroup {
                snapshot,
                indices,
                visible,
                ..
            } => RowMembers {
                processes: &snapshot.processes,
                indices: visible.as_deref().unwrap_or(indices),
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
            RowKind::ProcessGroup { .. } => None,
            RowKind::Service(s) => Some(s.pid),
            RowKind::Startup(_) => None,
            RowKind::Connection(c) => Some(c.pid),
            RowKind::ConnectionGroup { pid, .. } => *pid,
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
                | ProcessColumn::Gpu
                | ProcessColumn::GpuDedicated
                | ProcessColumn::GpuShared
                | ProcessColumn::Net
                | ProcessColumn::NetSent
                | ProcessColumn::NetReceived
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
        if col == ProcessColumn::GpuEngine
            && let Some(usage) = &self.gpu
        {
            return usage.engine.as_deref();
        }
        let first = col.process_text(self.members().next()?)?;
        self.members()
            .all(|member| col.process_text(member) == Some(first))
            .then_some(first)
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
    pub mode: &'a str,
    pub query: &'a str,
    pub sort: ProcessColumn,
    pub descending: bool,
    pub expanded: &'a HashSet<String>,
    pub tree_expanded: &'a HashSet<String>,
    pub sections: &'a HashSet<String>,
    /// Display names of the services each service-hosting process runs, by PID.
    pub hosted: &'a HashMap<u64, Vec<String>>,
    pub visibility: Option<&'a crate::visibility::Rules>,
    /// The users to group the list by, outside every other grouping and
    /// order; none leaves the list as it is without them.
    pub users: Option<&'a UserGroups>,
    /// The folded user groups, by `UserGroup::id`.
    pub user_folds: &'a HashSet<String>,
    /// Every group, heading and branch open, whatever the folds: the list as
    /// the automatic column widths measure it.
    pub open: bool,
}
/// The `section` of a user group's heading.
pub const USER_SECTION: &str = "user";
/// The preference that groups the process list by user (`UserGrouping`).
pub const USER_GROUPING: &str = "groupByUser";
/// The preference listing the folded user groups.
pub const USER_FOLDS: &str = "collapsedUsers";

/// When the process list is grouped by user.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UserGrouping {
    /// While more than one user is signed in; the choice until one is saved.
    Auto,
    On,
    Off,
}
impl UserGrouping {
    pub const ALL: [Self; 3] = [Self::Auto, Self::On, Self::Off];
    pub fn parse(value: &Value) -> Self {
        match value.as_str() {
            Some("on") => Self::On,
            Some("off") => Self::Off,
            _ => Self::Auto,
        }
    }
    pub fn key(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::On => "on",
            Self::Off => "off",
        }
    }
    /// Whether the list is grouped while `users` users are signed in. With no
    /// session known there is nobody to group by.
    pub fn groups(self, users: usize) -> bool {
        match self {
            Self::Auto => users > 1,
            Self::On => users > 0,
            Self::Off => false,
        }
    }
}

/// What a user group's heading shows besides its name.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct UserHeading {
    /// The sessions nobody is signed in to: session 0 with the services, and
    /// a session at the sign-in screen.
    pub system: bool,
    /// The user of the session the interface runs in.
    pub current: bool,
    /// Signed in, with no display or remote client attached to any session.
    pub disconnected: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UserGroup {
    /// Stable across samples and restarts: `user:<domain>\<name>` in
    /// lowercase, or `system`.
    pub id: String,
    /// The account name, after its domain where another user has the same
    /// name; empty for the system's group.
    pub name: String,
    pub heading: UserHeading,
}

/// The users signed in to the snapshot's sessions, as the groups of the
/// process list: a process belongs to the user of its session, and to the
/// system where nobody is signed in to that session. The user of the
/// interface's own session comes first, the others follow by name, the
/// system's group is last.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UserGroups {
    groups: Vec<UserGroup>,
    /// The group of each signed-in session: a few entries, searched in order.
    sessions: Vec<(u32, usize)>,
}
impl UserGroups {
    pub fn new(sessions: &[LogonSession]) -> Self {
        struct User<'a> {
            id: String,
            name: &'a str,
            domain: &'a str,
            heading: UserHeading,
            sessions: Vec<u32>,
        }
        let mut users: Vec<User> = Vec::new();
        for session in sessions {
            if session.user.is_empty() {
                continue;
            }
            let name = session.user.as_ref();
            let domain = session.domain.as_ref();
            // Account names compare without case.
            let key = format!("user:{}\\{}", domain.to_lowercase(), name.to_lowercase());
            let index = users
                .iter()
                .position(|user| user.id == key)
                .unwrap_or_else(|| {
                    users.push(User {
                        id: key,
                        name,
                        domain,
                        heading: UserHeading {
                            disconnected: true,
                            ..Default::default()
                        },
                        sessions: Vec::new(),
                    });
                    users.len() - 1
                });
            let user = &mut users[index];
            user.heading.current |= session.current;
            user.heading.disconnected &= session.disconnected;
            user.sessions.push(session.id);
        }
        users.sort_by(|a, b| {
            b.heading
                .current
                .cmp(&a.heading.current)
                .then_with(|| collation::compare(a.name, b.name))
                .then_with(|| a.id.cmp(&b.id))
        });
        let mut groups = Vec::with_capacity(users.len() + 1);
        let mut by_session = Vec::new();
        for (index, user) in users.iter().enumerate() {
            let shared = users
                .iter()
                .any(|other| other.id != user.id && other.name.eq_ignore_ascii_case(user.name));
            groups.push(UserGroup {
                id: user.id.clone(),
                name: if shared && !user.domain.is_empty() {
                    format!("{}\\{}", user.domain, user.name)
                } else {
                    user.name.to_owned()
                },
                heading: user.heading,
            });
            by_session.extend(user.sessions.iter().map(|session| (*session, index)));
        }
        groups.push(UserGroup {
            id: "system".into(),
            name: String::new(),
            heading: UserHeading {
                system: true,
                ..Default::default()
            },
        });
        Self {
            groups,
            sessions: by_session,
        }
    }
    /// The users to group the list by under `mode`, if it groups the list now.
    pub fn grouping(sessions: &[LogonSession], mode: UserGrouping) -> Option<Self> {
        if mode == UserGrouping::Off {
            return None;
        }
        let users = Self::new(sessions);
        mode.groups(users.users()).then_some(users)
    }
    /// How many users are signed in.
    pub fn users(&self) -> usize {
        self.groups.len() - 1
    }
    fn group_of_session(&self, session: Option<u32>) -> usize {
        session
            .and_then(|session| self.sessions.iter().find(|(id, _)| *id == session))
            .map_or(self.groups.len() - 1, |(_, group)| *group)
    }
    fn group_of(&self, process: &ProcessRow) -> usize {
        self.group_of_session(Some(process.session_id))
    }
    /// The id of the group a process belongs to.
    pub fn id_of(&self, process: &ProcessRow) -> &str {
        &self.groups[self.group_of(process)].id
    }
    /// The sessions the user of group `id` is signed in to; none for the
    /// system's group or an unknown one.
    pub fn sessions_of(&self, id: &str) -> Vec<u32> {
        let Some(group) = self.groups.iter().position(|group| group.id == id) else {
            return Vec::new();
        };
        self.sessions
            .iter()
            .filter(|(_, index)| *index == group)
            .map(|(session, _)| *session)
            .collect()
    }
}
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

fn pid(row: &Row) -> u32 {
    row.pid().unwrap_or(0)
}

/// The interface's comparator: names collate in the interface language with
/// the PID breaking ties; figures compare at their displayed precision, then
/// by name in ascending order whatever the direction.
fn compare_rows(a: &Row, b: &Row, sort: ProcessColumn, descending: bool) -> Ordering {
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
struct Listed {
    rows: Vec<Row>,
    /// Every process index the rows stand for, also those folded away.
    members: Vec<u32>,
    gpu: GpuUsage,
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

fn group_rows(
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
fn tree_rows(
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

pub const CPU_TEMPERATURE_SERIES: &str = "derived.cpuTemperature";

/// Match the live figure for each sample, before the available source changes.
pub fn cpu_temperature(hw: &Hardware) -> Option<f64> {
    let sensors = hw.cpu_sensors.as_ref()?;
    sensors
        .package_celsius
        .map(f64::from)
        .filter(|v| v.is_finite())
        .or_else(|| {
            sensors
                .core_temperatures
                .iter()
                .map(|core| f64::from(core.celsius))
                .filter(|v| v.is_finite())
                .reduce(f64::max)
        })
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum SeriesKey {
    SystemCpu,
    SystemCpuKernel,
    CoreCpu(usize),
    CoreKernel(usize),
    SystemMemUsed,
    TotalsDisk,
    TotalsNetwork,
    TotalsGpu,
    CpuTemperature,
    CpuMhz,
    PowerPackage,
    PowerCores,
    PowerGraphics,
    PowerMemory,
    DiskActive(u32),
    DiskRead(u32),
    DiskWrite(u32),
    DiskResponseMs(u32),
    DiskTemperature(u32),
    NicRx(String),
    NicTx(String),
    GpuUtil(String),
    GpuEngine(String, usize),
    GpuDedicatedUsed(String),
    GpuSharedUsed(String),
    GpuTemperature(String),
    GpuFanRpm(String),
    GpuPower(String),
    GpuBoardPower(String),
    GpuClockMhz(String),
    GpuMemoryClockMhz(String),
    NpuUtil(String),
    BatteryPercent(String),
    BatteryRate(String),
    BatteryCapacity(String),
    BatteryVoltage(String),
    BatteryTemperature(String),
    ProcessCpu(String),
    ProcessMem(String),
    GroupCpu(String),
    GroupMem(String),
}

impl SeriesKey {
    /// Resolves a legacy dotted path against `snapshot`, mapping array slots
    /// on disks/nics/gpus/npus/batteries to their stable device identities.
    pub fn from_path(snapshot: &Snapshot, path: &str) -> Option<Self> {
        if let Some(rest) = path.strip_prefix("hardware.") {
            let mut parts = rest.split('.');
            let collection = parts.next()?;
            if matches!(collection, "disks" | "nics" | "gpus" | "npus" | "batteries") {
                let slot = parts.next()?;
                let remainder: Vec<_> = parts.collect();
                let tail = remainder.join(".");
                if let Ok(index) = slot.parse::<usize>() {
                    return match collection {
                        "disks" => {
                            let disk = snapshot.hardware.disks.get(index)?;
                            Self::disk_field(disk.info.index, &tail)
                        }
                        "nics" => {
                            let nic = snapshot.hardware.nics.get(index)?;
                            Self::nic_field(&nic.info.id, &tail)
                        }
                        "gpus" => {
                            let gpu = snapshot.hardware.gpus.get(index)?;
                            Self::gpu_field(&gpu.info.id, &tail)
                        }
                        "npus" => {
                            let npu = snapshot.hardware.npus.get(index)?;
                            (tail == "util").then(|| Self::NpuUtil(npu.id.clone()))
                        }
                        "batteries" => {
                            let bat = snapshot.hardware.batteries.get(index)?;
                            Self::battery_field(&bat.info.id, &tail)
                        }
                        _ => None,
                    };
                }
            }
        }
        Self::parse(path)
    }

    /// Parses an already-stable key (such as `"system.cpu"`, `"process.<id>.cpu"`,
    /// or `"hardware.disks.<index>.active"`).
    pub fn parse(key: &str) -> Option<Self> {
        match key {
            "system.cpu" => Some(Self::SystemCpu),
            "system.cpuKernel" => Some(Self::SystemCpuKernel),
            "system.memUsed" => Some(Self::SystemMemUsed),
            "totals.disk" => Some(Self::TotalsDisk),
            "totals.network" => Some(Self::TotalsNetwork),
            "totals.gpu" => Some(Self::TotalsGpu),
            "derived.cpuTemperature" => Some(Self::CpuTemperature),
            "hardware.cpuMhz" => Some(Self::CpuMhz),
            "hardware.power.package" => Some(Self::PowerPackage),
            "hardware.power.cores" => Some(Self::PowerCores),
            "hardware.power.graphics" => Some(Self::PowerGraphics),
            "hardware.power.memory" => Some(Self::PowerMemory),
            _ => {
                if let Some(rest) = key.strip_prefix("system.cores.") {
                    return rest.parse::<usize>().ok().map(Self::CoreCpu);
                }
                if let Some(rest) = key.strip_prefix("system.coreKernel.") {
                    return rest.parse::<usize>().ok().map(Self::CoreKernel);
                }
                if let Some(rest) = key.strip_prefix("process.") {
                    let (id, metric) = rest.rsplit_once('.')?;
                    return match metric {
                        "cpu" => Some(Self::ProcessCpu(id.to_owned())),
                        "mem" => Some(Self::ProcessMem(id.to_owned())),
                        _ => None,
                    };
                }
                if let Some(rest) = key.strip_prefix("group.") {
                    let (id, metric) = rest.rsplit_once('.')?;
                    return match metric {
                        "cpu" => Some(Self::GroupCpu(id.to_owned())),
                        "mem" => Some(Self::GroupMem(id.to_owned())),
                        _ => None,
                    };
                }
                if let Some(rest) = key.strip_prefix("hardware.disks.") {
                    let (id, field) = rest.split_once('.')?;
                    return Self::disk_field(id.parse::<u32>().ok()?, field);
                }
                if let Some(rest) = key.strip_prefix("hardware.nics.") {
                    let (id, field) = rest.rsplit_once('.')?;
                    return Self::nic_field(id, field);
                }
                if let Some(rest) = key.strip_prefix("hardware.gpus.") {
                    if let Some((id, engine)) = rest.rsplit_once(".engines.") {
                        return Some(Self::GpuEngine(
                            id.to_owned(),
                            engine.parse::<usize>().ok()?,
                        ));
                    }
                    let (id, field) = rest.rsplit_once('.')?;
                    return Self::gpu_field(id, field);
                }
                if let Some(rest) = key.strip_prefix("hardware.npus.") {
                    let (id, field) = rest.rsplit_once('.')?;
                    return (field == "util").then(|| Self::NpuUtil(id.to_owned()));
                }
                if let Some(rest) = key.strip_prefix("hardware.batteries.") {
                    let (id, field) = rest.rsplit_once('.')?;
                    return Self::battery_field(id, field);
                }
                None
            }
        }
    }

    fn disk_field(index: u32, field: &str) -> Option<Self> {
        match field {
            "active" => Some(Self::DiskActive(index)),
            "read" => Some(Self::DiskRead(index)),
            "write" => Some(Self::DiskWrite(index)),
            "responseMs" => Some(Self::DiskResponseMs(index)),
            "temperature" => Some(Self::DiskTemperature(index)),
            _ => None,
        }
    }

    fn nic_field(id: &str, field: &str) -> Option<Self> {
        match field {
            "rx" => Some(Self::NicRx(id.to_owned())),
            "tx" => Some(Self::NicTx(id.to_owned())),
            _ => None,
        }
    }

    fn gpu_field(id: &str, field: &str) -> Option<Self> {
        if let Some(engine) = field.strip_prefix("engines.") {
            return Some(Self::GpuEngine(
                id.to_owned(),
                engine.parse::<usize>().ok()?,
            ));
        }
        match field {
            "util" => Some(Self::GpuUtil(id.to_owned())),
            "dedicatedUsed" => Some(Self::GpuDedicatedUsed(id.to_owned())),
            "sharedUsed" => Some(Self::GpuSharedUsed(id.to_owned())),
            "temperature" => Some(Self::GpuTemperature(id.to_owned())),
            "fanRpm" => Some(Self::GpuFanRpm(id.to_owned())),
            "power" => Some(Self::GpuPower(id.to_owned())),
            "boardPower" => Some(Self::GpuBoardPower(id.to_owned())),
            "clockMhz" => Some(Self::GpuClockMhz(id.to_owned())),
            "memoryClockMhz" => Some(Self::GpuMemoryClockMhz(id.to_owned())),
            _ => None,
        }
    }

    fn battery_field(id: &str, field: &str) -> Option<Self> {
        match field {
            "percent" => Some(Self::BatteryPercent(id.to_owned())),
            "rate" => Some(Self::BatteryRate(id.to_owned())),
            "capacity" => Some(Self::BatteryCapacity(id.to_owned())),
            "voltage" => Some(Self::BatteryVoltage(id.to_owned())),
            "temperature" => Some(Self::BatteryTemperature(id.to_owned())),
            _ => None,
        }
    }
}

pub struct Timeline {
    pub samples: HashMap<SeriesKey, VecDeque<(f64, Option<f64>)>>,
    /// Sample times of the process and app histories, oldest first.
    times: VecDeque<f64>,
    /// CPU and private working set keyed by a stable process lifetime identity.
    processes: HashMap<String, Usage>,
    /// The same per app (group key): totals of whichever members ran at the time.
    groups: HashMap<String, Usage>,
    /// An app that runs for several users at once keeps a history for each of
    /// them too, by `UserGroup::id`, as long as it runs; an app of one user
    /// has its history in `groups`.
    shared: HashMap<String, Vec<(String, Usage)>>,
    /// Counts pushes; usage not updated in the latest one belongs to an exited process.
    tick: u64,
}

/// Rolling CPU and memory of one process or app, aligned with the end of `Timeline::times`.
#[derive(Default)]
struct Usage {
    /// Newest last; NaN marks an unknown sample.
    cpu: VecDeque<f64>,
    mem: VecDeque<f64>,
    /// The app a process belongs to, when it can share an app row with others.
    /// A process without one is checked again in case its path or WebView
    /// details arrive later.
    app: Option<String>,
    origin: (usize, bool),
    tick: u64,
    /// A process's session, which it keeps for life.
    session: Option<u32>,
    /// An app's usage: the user group its members last all belonged to.
    owner: String,
}
impl Usage {
    fn push(&mut self, cpu: f64, mem: f64, keep: usize) {
        self.cpu.push_back(cpu);
        self.mem.push_back(mem);
        while self.cpu.len() > keep {
            self.cpu.pop_front();
            self.mem.pop_front();
        }
    }
}

impl Default for Timeline {
    fn default() -> Self {
        Self::new()
    }
}

impl Timeline {
    pub fn new() -> Self {
        Self {
            samples: HashMap::new(),
            times: VecDeque::new(),
            processes: HashMap::new(),
            groups: HashMap::new(),
            shared: HashMap::new(),
            tick: 0,
        }
    }

    /// A series by key: device metrics, or `ProcessCpu`/`ProcessMem` and
    /// `GroupCpu`/`GroupMem`, which every live process and app keeps from
    /// its first sample, so a newly selected row's charts are already full.
    pub fn points(&self, key: &SeriesKey) -> Option<Vec<(f64, Option<f64>)>> {
        let points = |usage: &Usage, mem: bool| {
            let values = if mem { &usage.mem } else { &usage.cpu };
            let skip = self.times.len().saturating_sub(values.len());
            Some(
                self.times
                    .iter()
                    .skip(skip)
                    .zip(values)
                    .map(|(&at, &value)| (at, (!value.is_nan()).then_some(value)))
                    .collect(),
            )
        };
        match key {
            SeriesKey::ProcessCpu(id) => points(self.processes.get(id)?, false),
            SeriesKey::ProcessMem(id) => points(self.processes.get(id)?, true),
            SeriesKey::GroupCpu(id) | SeriesKey::GroupMem(id) => {
                let mem = matches!(key, SeriesKey::GroupMem(_));
                let (app, user) = split_scope(id);
                if let Some(user) = user
                    && let Some(users) = self.shared.get(app)
                {
                    return points(&users.iter().find(|(id, _)| id == user)?.1, mem);
                }
                // An app of one user: all of it is that user's.
                points(self.groups.get(app)?, mem)
            }
            _ => self
                .samples
                .get(key)
                .map(|list| list.iter().copied().collect()),
        }
    }

    pub fn push(&mut self, snapshot: &Snapshot, interval: f64) {
        let now = snapshot.timestamp as f64;
        if !now.is_finite() {
            return;
        }
        let last = self
            .samples
            .values()
            .find_map(|v| v.back().map(|p| p.0))
            .or_else(|| self.times.back().copied());
        if last == Some(now) {
            return;
        }
        if last.is_some_and(|previous| now < previous) {
            self.samples.clear();
            self.times.clear();
            self.processes.clear();
            self.groups.clear();
            self.shared.clear();
        }
        let oldest = now - interval * 64. - 250.;
        // Samples further apart than the interval (the slower cadence while the
        // window is minimized or in the tray, a pause, a missed sample) join up,
        // while only an unknown reading breaks a curve.
        let finite = |v: f32| {
            let v = f64::from(v);
            v.is_finite().then_some(v)
        };
        let finite_opt = |v: Option<f32>| v.and_then(finite);
        let samples = &mut self.samples;
        let mut record = |key: SeriesKey, value: Option<f64>| {
            if value.is_some() || samples.contains_key(&key) {
                let list = samples.entry(key).or_default();
                list.push_back((now, value));
                while list.len() > 2 && list[1].0 < oldest {
                    list.pop_front();
                }
            }
        };

        let sys = &snapshot.system;
        record(SeriesKey::SystemCpu, finite(sys.cpu));
        record(SeriesKey::SystemCpuKernel, finite(sys.cpu_kernel));
        for (i, &val) in sys.cores.iter().enumerate() {
            record(SeriesKey::CoreCpu(i), finite_opt(val));
        }
        for (i, &val) in sys.core_kernel.iter().enumerate() {
            record(SeriesKey::CoreKernel(i), finite_opt(val));
        }
        record(SeriesKey::SystemMemUsed, Some(sys.mem_used as f64));

        let hw = &snapshot.hardware;
        record(SeriesKey::CpuMhz, hw.cpu_mhz.map(f64::from));
        record(SeriesKey::PowerPackage, finite_opt(hw.power.package));
        record(SeriesKey::PowerCores, finite_opt(hw.power.cores));
        record(SeriesKey::PowerGraphics, finite_opt(hw.power.graphics));
        record(SeriesKey::PowerMemory, finite_opt(hw.power.memory));

        for disk in &hw.disks {
            let idx = disk.info.index;
            record(SeriesKey::DiskActive(idx), finite_opt(disk.active));
            record(SeriesKey::DiskRead(idx), disk.read.map(|v| v as f64));
            record(SeriesKey::DiskWrite(idx), disk.write.map(|v| v as f64));
            record(SeriesKey::DiskResponseMs(idx), finite_opt(disk.response_ms));
            record(
                SeriesKey::DiskTemperature(idx),
                finite_opt(disk.temperature),
            );
        }
        for nic in &hw.nics {
            let id = &nic.info.id;
            record(SeriesKey::NicRx(id.clone()), Some(nic.rx as f64));
            record(SeriesKey::NicTx(id.clone()), Some(nic.tx as f64));
        }
        for gpu in &hw.gpus {
            let id = &gpu.info.id;
            record(SeriesKey::GpuUtil(id.clone()), finite(gpu.util));
            record(
                SeriesKey::GpuDedicatedUsed(id.clone()),
                Some(gpu.dedicated_used as f64),
            );
            record(
                SeriesKey::GpuSharedUsed(id.clone()),
                Some(gpu.shared_used as f64),
            );
            record(
                SeriesKey::GpuTemperature(id.clone()),
                finite_opt(gpu.temperature),
            );
            record(SeriesKey::GpuFanRpm(id.clone()), gpu.fan_rpm.map(f64::from));
            record(SeriesKey::GpuPower(id.clone()), finite_opt(gpu.power));
            record(
                SeriesKey::GpuBoardPower(id.clone()),
                finite_opt(gpu.board_power),
            );
            record(
                SeriesKey::GpuClockMhz(id.clone()),
                finite_opt(gpu.clock_mhz),
            );
            record(
                SeriesKey::GpuMemoryClockMhz(id.clone()),
                finite_opt(gpu.memory_clock_mhz),
            );
            for (ei, &val) in gpu.engines.iter().enumerate() {
                record(SeriesKey::GpuEngine(id.clone(), ei), finite(val));
            }
        }
        for npu in &hw.npus {
            record(SeriesKey::NpuUtil(npu.id.clone()), finite_opt(npu.util));
        }
        for bat in &hw.batteries {
            let id = &bat.info.id;
            record(SeriesKey::BatteryPercent(id.clone()), finite(bat.percent));
            record(SeriesKey::BatteryRate(id.clone()), bat.rate.map(f64::from));
            record(
                SeriesKey::BatteryCapacity(id.clone()),
                bat.capacity.map(f64::from),
            );
            record(
                SeriesKey::BatteryVoltage(id.clone()),
                bat.voltage.map(f64::from),
            );
            record(
                SeriesKey::BatteryTemperature(id.clone()),
                finite_opt(bat.temperature),
            );
        }

        record(SeriesKey::CpuTemperature, cpu_temperature(hw));
        record(SeriesKey::TotalsDisk, disk_rate(&hw.disks));
        record(
            SeriesKey::TotalsNetwork,
            Some(hw.nics.iter().map(|n| (n.rx + n.tx) as f64).sum()),
        );
        record(
            SeriesKey::TotalsGpu,
            hw.gpus
                .iter()
                .filter_map(|g| finite(g.util))
                .reduce(f64::max),
        );

        self.push_usage(snapshot, now, oldest);
        self.samples.retain(|_, list| {
            if list.back().map(|p| p.0) != Some(now) {
                list.push_back((now, None));
                while list.len() > 2 && list[1].0 < oldest {
                    list.pop_front();
                }
            }
            list.iter().any(|(_, v)| v.is_some())
        });
    }

    /// Records every process and app, dropping exited ones.
    fn push_usage(&mut self, snapshot: &Snapshot, now: f64, oldest: f64) {
        // Sparse samples join up here too (see `push`).
        self.times.push_back(now);
        while self.times.len() > 2 && self.times[1] < oldest {
            self.times.pop_front();
        }
        let keep = self.times.len();
        self.tick = self.tick.wrapping_add(1);
        let tick = self.tick;
        for p in &snapshot.processes {
            let usage = self.processes.entry(identity(p)).or_default();
            if usage.tick == tick {
                continue;
            }
            usage.tick = tick;
            let fresh = usage.cpu.is_empty();
            if fresh {
                usage.session = Some(p.session_id);
            }
            if fresh || usage.app.is_none() {
                let origin = (p.path.as_deref().map_or(0, str::len), p.web_view.is_none());
                if fresh || usage.origin != origin {
                    let app = application_key(p);
                    usage.app = (!app.starts_with("g:instance:")).then_some(app);
                    usage.origin = origin;
                }
            }
            let (cpu, mem) = if p.stale || p.sample_reused || p.counters_pending {
                (f64::NAN, f64::NAN)
            } else {
                let cpu = f64::from(p.cpu);
                (
                    if cpu.is_finite() { cpu } else { f64::NAN },
                    p.private_ws as f64,
                )
            };
            usage.push(cpu, mem, keep);
        }
        self.processes.retain(|_, usage| usage.tick == tick);
        // Missing process readings also leave a gap in their app's aggregate.
        let latest = |values: &VecDeque<f64>| values.back().copied().unwrap_or(f64::NAN);
        // Each app's totals, the user group of its first member and whether
        // another member belongs to another group.
        let users = UserGroups::new(&snapshot.sessions);
        let mut totals: HashMap<&str, (f64, f64, usize, bool)> = HashMap::new();
        for usage in self.processes.values() {
            if let Some(app) = &usage.app {
                let group = users.group_of_session(usage.session);
                let sum = totals.entry(app).or_insert((0., 0., group, false));
                sum.0 += latest(&usage.cpu);
                sum.1 += latest(&usage.mem);
                sum.3 |= sum.2 != group;
            }
        }
        for (app, (cpu, mem, group, several)) in totals {
            if !self.groups.contains_key(app) {
                self.groups.insert(app.to_owned(), Usage::default());
            }
            if let Some(usage) = self.groups.get_mut(app) {
                if several {
                    // Another user started the app: its history so far is
                    // that of the user who ran it alone.
                    if !self.shared.contains_key(app) {
                        let alone = (!usage.owner.is_empty()).then(|| {
                            (
                                usage.owner.clone(),
                                Usage {
                                    cpu: usage.cpu.clone(),
                                    mem: usage.mem.clone(),
                                    ..Default::default()
                                },
                            )
                        });
                        self.shared
                            .insert(app.to_owned(), alone.into_iter().collect());
                    }
                } else if usage.owner != users.groups[group].id {
                    usage.owner.clone_from(&users.groups[group].id);
                }
                usage.tick = tick;
                usage.push(cpu, mem, keep);
            }
        }
        self.groups.retain(|_, usage| usage.tick == tick);
        if self.shared.is_empty() {
            return;
        }
        let mut sums: HashMap<(&str, usize), (f64, f64)> = HashMap::new();
        for usage in self.processes.values() {
            if let Some(app) = usage.app.as_deref()
                && self.shared.contains_key(app)
            {
                let sum = sums
                    .entry((app, users.group_of_session(usage.session)))
                    .or_default();
                sum.0 += latest(&usage.cpu);
                sum.1 += latest(&usage.mem);
            }
        }
        for ((app, group), (cpu, mem)) in sums {
            let Some(list) = self.shared.get_mut(app) else {
                continue;
            };
            let id = &users.groups[group].id;
            let index = list
                .iter()
                .position(|(user, _)| user == id)
                .unwrap_or_else(|| {
                    list.push((id.clone(), Usage::default()));
                    list.len() - 1
                });
            let usage = &mut list[index].1;
            usage.tick = tick;
            usage.push(cpu, mem, keep);
        }
        self.shared.retain(|_, list| {
            list.retain(|(_, usage)| usage.tick == tick);
            !list.is_empty()
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn power_sums_over_an_app_and_sorts_by_the_level_it_shows() {
        let process = |pid: u64, name: &str, power: f64, trend: Value| {
            proc_from(
                json!({"pid":pid,"createTime":pid,"name":name,"path":format!("C:/{name}"),
                "power":power,"powerTrend":trend}),
            )
        };
        let processes = vec![
            // Two "low" processes: together "moderate".
            process(1, "app.exe", 0.2, json!(0.2)),
            process(2, "app.exe", 0.2, Value::Null),
            // The same level as the app sorts by name; a higher estimate
            // within that level does not come first.
            process(3, "b.exe", 0.7, json!(0.05)),
            process(4, "c.exe", 2.5, json!(3.0)),
            process(5, "d.exe", 0.0, Value::Null),
        ];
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

    #[test]
    fn optional_process_columns_keep_instance_identity_and_group_resource_totals() {
        let processes = procs_from(&[
            json!({"pid":1,"ppid":9,"sessionId":1,"basePriority":8,"createTime":100,"name":"sample.exe","path":"C:/sample.exe","company":"Example","version":"1.0","architecture":"x64","elevated":false,"commandLine":"sample.exe --one","workingSet":1000,"cpuUserTime":200,"ioReadTotal":400,"virtualSize":2_199_023_255_552u64,"peakWorkingSet":3000,"gpuDedicated":0,"gpuShared":null}),
            json!({"pid":2,"ppid":9,"sessionId":1,"basePriority":8,"createTime":200,"name":"sample.exe","path":"C:/sample.exe","company":"Example","version":"1.0","architecture":"x64","elevated":true,"commandLine":"sample.exe --two","workingSet":2000,"cpuUserTime":300,"ioReadTotal":600,"virtualSize":2_199_023_255_552u64,"peakWorkingSet":4000,"gpuDedicated":4096,"gpuShared":2048}),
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
                mode,
                query,
                sort: col(sort),
                descending,
                expanded: &empty,
                tree_expanded: &empty,
                sections: &empty,
                hosted,
                visibility: None,
                users: None,
                user_folds: &empty,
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
        for mode in ["apps", "tree", "list"] {
            for query in ["", "svchost"] {
                let rows = process_rows(
                    &snap,
                    ProcessOptions {
                        mode,
                        query,
                        sort: ProcessColumn::Pid,
                        descending: false,
                        expanded: &empty,
                        tree_expanded: &empty,
                        sections: &empty,
                        hosted: &hosted,
                        visibility: Some(&rules),
                        users: None,
                        user_folds: &empty,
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
                    mode: "tree",
                    query: "",
                    sort: ProcessColumn::Name,
                    descending: false,
                    expanded: &empty,
                    tree_expanded: opened,
                    sections: &empty,
                    hosted: &none,
                    visibility: None,
                    users: None,
                    user_folds: &empty,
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
                mode: "tree",
                query: "",
                sort: ProcessColumn::Pid,
                descending: false,
                expanded: &empty,
                tree_expanded: &old,
                sections: &empty,
                hosted: &HashMap::new(),
                visibility: None,
                users: None,
                user_folds: &empty,
                open: false,
            },
        );
        assert_eq!(pids(&rows), [1]);
        assert!(!rows[0].expanded);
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
            json!({"pid":1,"createTime":1,"name":"zeta.exe","description":"Product","path":"C:/App.exe"}),
            json!({"pid":2,"createTime":2,"name":"alpha.exe","description":"Product","path":"C:/App.exe"}),
        ]);
        let empty = HashSet::new();
        let expanded = HashSet::from([application_key(&processes[0])]);
        let rows = process_rows(
            &snap_of(processes),
            ProcessOptions {
                mode: "apps",
                query: "",
                sort: ProcessColumn::Name,
                descending: false,
                expanded: &expanded,
                tree_expanded: &empty,
                sections: &empty,
                hosted: &HashMap::new(),
                visibility: None,
                users: None,
                user_folds: &empty,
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
            json!({"pid":2,"createTime":2,"name":"app.exe","description":"Product","path":"C:/app.exe","gpu":50,"gpuEngine":"GPU 0 - 3D","gpuEngines":[{"id":"1:0:0","name":"GPU 0 - 3D","util":50}]}),
        ]);
        let empty = HashSet::new();
        let expanded = HashSet::from([application_key(&processes[0])]);
        let rows = process_rows(
            &snap_of(processes),
            ProcessOptions {
                mode: "apps",
                query: "",
                sort: ProcessColumn::Cpu,
                descending: true,
                expanded: &expanded,
                tree_expanded: &empty,
                sections: &empty,
                hosted: &HashMap::new(),
                visibility: None,
                users: None,
                user_folds: &empty,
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
        let processes = vec![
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
    fn shared_hosts_never_merge_unrelated_instances() {
        let a = proc_from(json!({"pid":1,"createTime":1,"name":"node.exe","path":"C:/node.exe"}));
        let b = proc_from(json!({"pid":2,"createTime":1,"name":"node.exe","path":"C:/node.exe"}));
        assert_ne!(application_key(&a), application_key(&b));
    }
    #[test]
    fn browser_processes_share_the_recorded_browser_identity() {
        let a = proc_from(
            json!({"pid":1,"createTime":2,"webView":{"browserPid":10,"browserCreateTime":100}}),
        );
        let b = proc_from(
            json!({"pid":2,"createTime":3,"webView":{"browserPid":10,"browserCreateTime":100}}),
        );
        assert_eq!(application_key(&a), application_key(&b));
    }
    #[test]
    fn extended_unc_paths_share_one_application_identity() {
        let a = proc_from(
            json!({"pid":1,"createTime":1,"name":"app.exe","path":r"\\?\UNC\server\share\app.exe"}),
        );
        let b = proc_from(
            json!({"pid":2,"createTime":1,"name":"app.exe","path":r"\\server\share\app.exe"}),
        );
        assert_eq!(application_key(&a), application_key(&b));
    }
    #[test]
    fn searching_a_group_member_reveals_the_matching_instance() {
        let processes = procs_from(&[
            json!({"pid":10,"createTime":1,"name":"app.exe","path":"C:/app.exe"}),
            json!({"pid":42,"createTime":2,"name":"app.exe","path":"C:/app.exe"}),
        ]);
        let empty = HashSet::new();
        let rows = process_rows(
            &snap_of(processes),
            ProcessOptions {
                mode: "apps",
                query: "42",
                sort: ProcessColumn::Cpu,
                descending: true,
                expanded: &empty,
                tree_expanded: &empty,
                sections: &empty,
                hosted: &HashMap::new(),
                visibility: None,
                users: None,
                user_folds: &empty,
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
            SeriesKey::GroupCpu("g:image:c:\\app.exe".into()),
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
            json!({"pid":1,"ppid":9,"createTime":1,"name":"app.exe","path":"C:/app.exe","cpu":30,"privateWs":1000,"ioRead":100,"gpu":20,"netReceived":1000,"stale":true}),
            json!({"pid":2,"ppid":9,"createTime":2,"name":"app.exe","path":"C:/app.exe","cpu":10,"privateWs":500,"ioRead":200,"gpu":5,"netReceived":500}),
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
        let rows = rows_of(&processes, "apps", "", "cpu", true, &HashMap::new());
        assert_eq!(rows[0].metric(col("cpu")), Some(40.));
        assert_eq!(rows[0].metric(col("mem")), Some(1500.));
        assert_eq!(rows[0].metric(col("net")), Some(1500.));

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
            SeriesKey::GroupCpu("g:image:c:\\app.exe".into()),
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
        let process = |pid: u32, cpu: f32| ProcessRow {
            pid,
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
            .points(&SeriesKey::GroupCpu("g:image:c:\\app.exe".into()))
            .unwrap();
        assert_eq!(app[1], (1000., Some(2.)));
        assert_eq!(app[2], (2000., Some(2.)));
        assert_eq!(
            timeline
                .points(&SeriesKey::GroupMem("g:image:c:\\app.exe".into()))
                .unwrap()[0],
            (0., Some(2000.))
        );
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
            json!({"pid":4,"ppid":0,"sessionId":0,"createTime":1,"name":"System","windowsProcess":true,"cpu":1,"privateWs":100 * MB}),
            json!({"pid":10,"ppid":4,"sessionId":0,"createTime":2,"name":"service.exe","path":"C:/svc/service.exe","cpu":2,"privateWs":200 * MB}),
            json!({"pid":20,"ppid":10,"sessionId":1,"createTime":3,"name":"editor.exe","path":"C:/app/editor.exe","appWindow":true,"cpu":30,"privateWs":3000 * MB}),
            json!({"pid":21,"ppid":20,"sessionId":1,"createTime":4,"name":"editor.exe","path":"C:/app/editor.exe","cpu":5,"privateWs":500 * MB}),
            json!({"pid":22,"ppid":10,"sessionId":1,"createTime":5,"name":"zeta.exe","path":"C:/app/zeta.exe","cpu":0,"privateWs":50 * MB}),
            json!({"pid":30,"ppid":10,"sessionId":2,"createTime":6,"name":"editor.exe","path":"C:/app/editor.exe","appWindow":true,"cpu":7,"privateWs":700 * MB}),
            json!({"pid":31,"ppid":30,"sessionId":2,"createTime":7,"name":"editor.exe","path":"C:/app/editor.exe","cpu":8,"privateWs":800 * MB}),
            // No session is known for it, and nobody is signed in to session 3.
            json!({"pid":40,"ppid":0,"createTime":8,"name":"unknown.exe","cpu":0.5,"privateWs":30 * MB}),
            json!({"pid":41,"ppid":0,"sessionId":3,"createTime":9,"name":"logon.exe","cpu":0.25,"privateWs":10 * MB}),
        ])
    }
    struct Grouped<'a> {
        mode: &'a str,
        query: &'a str,
        sort: &'a str,
        descending: bool,
        folds: &'a [&'a str],
        sections: &'a [&'a str],
        visibility: bool,
        open: bool,
    }
    impl Default for Grouped<'_> {
        fn default() -> Self {
            Self {
                mode: "list",
                query: "",
                sort: "cpu",
                descending: true,
                folds: &[],
                sections: &[],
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
                tree_expanded: &empty,
                sections: &sections,
                hosted: &HashMap::new(),
                visibility: view.visibility.then_some(&rules),
                users: Some(&users),
                user_folds: &folds,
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
        for mode in ["apps", "tree", "list"] {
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
                "list" => [&[20, 21, 22], &[30, 31], &[4, 10, 40, 41]],
                "apps" => [&[20, 22], &[30], &[4, 10, 40, 41]],
                _ => [&[20, 22], &[30], &[4, 40, 41]],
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
                mode: "apps",
                ..Default::default()
            },
        );
        let apps: Vec<&Row> = rows
            .iter()
            .filter(|row| row.section.is_none() && row.member_count() == 2)
            .collect();
        let app = application_key(&processes[2]);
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
                mode: "apps",
                query: "",
                sort: ProcessColumn::Cpu,
                descending: true,
                expanded: &expanded,
                tree_expanded: &empty,
                sections: &empty,
                hosted: &HashMap::new(),
                visibility: None,
                users: Some(&users),
                user_folds: &empty,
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
                    mode: "apps",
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
            ("apps", "name"),
            ("apps", "pid"),
            ("tree", "pid"),
            ("list", "name"),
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
                mode: "apps",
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
        for mode in ["apps", "tree", "list"] {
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
            assert!(rows[0].expandable && !rows[0].expanded);
            assert_eq!(rows[0].member_count(), 3);
            assert_eq!(rows[0].metric(col("cpu")), Some(35.));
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
            mode: "list",
            query: "",
            sort: ProcessColumn::Pid,
            descending: false,
            expanded: &empty,
            tree_expanded: &empty,
            sections: &empty,
            hosted: &hosted,
            visibility: None,
            users,
            user_folds: &empty,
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
    fn an_app_two_users_run_keeps_a_history_for_each_of_them() {
        let process = |pid: u32, session: u32, cpu: f32| ProcessRow {
            pid,
            session_id: session,
            create_time: ProcessBirthMs(1),
            name: "app.exe".into(),
            path: Some("C:/app.exe".into()),
            cpu,
            private_ws: (cpu * 100.) as u64,
            ..Default::default()
        };
        let app = "g:image:c:\\app.exe";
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
    }
}
