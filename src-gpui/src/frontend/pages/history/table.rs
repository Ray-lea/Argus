//! The processes of the moment or the range the page describes, grouped by
//! name (a group opens to its four busiest instances and the rest), with the
//! columns chosen for each mode, a search, and a trend over the window that
//! follows the topmost lane's reading. A row's menu lays its curve over the
//! lanes, goes to the live process or copies its name and PIDs.
use super::state::{Section, TableMode};
use super::table_scroll::{
    ROW, ROW_PAD_X, ScrolledColumns, TableHorizontalLayout, name_column_div,
};
use super::*;
use argus_core::history::{FrameProcess, GpuAdapterUse, HistoryFrame, HistoryTable, TableProcess};
use widgets::Tone;

/// Points in each process's trend.
pub(super) const TREND_POINTS: usize = 32;
/// The trend column, beside the name.
const TREND_WIDTH: f32 = 96.;
/// The groups listed while the table follows the running processes.
const LIVE_GROUPS: usize = 40;

enum HeaderSlot {
    Name(Option<f32>),
    Value(f32),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Percent,
    Bytes,
    /// Bytes per second.
    Rate,
    /// Bytes over the range.
    Total,
    Power,
    Count,
    Duration,
}

#[derive(Clone, Copy)]
struct Column {
    key: &'static str,
    /// The heat a cell takes, by `theme::heat_alpha`'s field names.
    heat: &'static str,
    kind: Kind,
    width: f32,
    shown: bool,
    /// Summed in a group's row (else its highest).
    additive: bool,
}

const fn column(
    key: &'static str,
    heat: &'static str,
    kind: Kind,
    width: f32,
    shown: bool,
    additive: bool,
) -> Column {
    Column {
        key,
        heat,
        kind,
        width,
        shown,
        additive,
    }
}

const MOMENT: [Column; 12] = [
    column("cpu", "cpu", Kind::Percent, 64., true, true),
    column("mem", "mem", Kind::Bytes, 84., true, true),
    column("disk", "diskRead", Kind::Rate, 84., true, true),
    column("diskRead", "diskRead", Kind::Rate, 84., false, true),
    column("diskWrite", "diskWrite", Kind::Rate, 84., false, true),
    column("io", "io", Kind::Rate, 80., false, true),
    column("net", "net", Kind::Rate, 84., true, true),
    column("gpu", "gpu", Kind::Percent, 60., true, true),
    column("gpuMem", "gpuDedicated", Kind::Bytes, 84., false, true),
    column("power", "power", Kind::Power, 100., true, false),
    column("threads", "", Kind::Count, 64., false, true),
    column("handles", "", Kind::Count, 72., false, true),
];

const RANGE: [Column; 14] = [
    column("cpu", "cpu", Kind::Percent, 82., true, true),
    column("cpuMax", "cpu", Kind::Percent, 82., true, false),
    column("mem", "mem", Kind::Bytes, 86., true, false),
    column("disk", "diskRead", Kind::Total, 94., true, true),
    column("diskRead", "diskRead", Kind::Total, 94., false, true),
    column("diskWrite", "diskWrite", Kind::Total, 94., false, true),
    column("io", "io", Kind::Total, 84., false, true),
    column("net", "net", Kind::Total, 94., true, true),
    column("gpu", "gpu", Kind::Percent, 80., true, true),
    column("gpuMem", "gpuDedicated", Kind::Bytes, 84., false, false),
    column("power", "power", Kind::Power, 100., true, false),
    column("seen", "", Kind::Duration, 96., true, false),
    column("threads", "", Kind::Count, 64., false, false),
    column("handles", "", Kind::Count, 72., false, false),
];

fn columns(mode: TableMode) -> &'static [Column] {
    match mode {
        TableMode::Moment => &MOMENT,
        TableMode::Range => &RANGE,
    }
}

/// The columns shown in `mode`: as saved, else the defaults.
pub(super) fn shown_columns(saved: &Value, mode: TableMode) -> Vec<&'static str> {
    let all = columns(mode);
    match saved.as_array() {
        Some(list) => {
            let shown = all
                .iter()
                .filter(|c| list.iter().any(|k| k.as_str() == Some(c.key)))
                .map(|c| c.key)
                .collect::<Vec<_>>();
            if shown.is_empty() {
                all.iter().filter(|c| c.shown).map(|c| c.key).collect()
            } else {
                shown
            }
        }
        None => all.iter().filter(|c| c.shown).map(|c| c.key).collect(),
    }
}

/// A recorded process: one of a moment's frame, or of a range's table.
pub(super) trait Recorded {
    fn name(&self) -> &str;
    fn pid(&self) -> u32;
    fn create_time(&self) -> Option<i64>;
    /// Its reading by a column's key, as recorded; none where the column is
    /// not recorded for it.
    fn reading(&self, key: &str) -> Option<f64>;
    /// Its GPU use on one adapter (`gpu.<id>.util`), in percent; none where
    /// part of its GPU use was recorded without its adapter.
    fn gpu_on(&self, adapter: &str) -> Option<f64>;
}

/// The use on `adapter` of the uses recorded by adapter, unless `untold`
/// use was not.
fn use_on(uses: &[GpuAdapterUse], untold: f64, adapter: &str) -> Option<f64> {
    (untold <= 0.).then(|| {
        uses.iter()
            .find(|u| u.adapter == adapter)
            .map_or(0., |u| u.gpu)
    })
}

/// A reading that is a number.
fn finite(value: f64) -> Option<f64> {
    value.is_finite().then_some(value)
}

impl Recorded for FrameProcess {
    fn name(&self) -> &str {
        &self.name
    }

    fn pid(&self) -> u32 {
        self.pid
    }

    fn create_time(&self) -> Option<i64> {
        self.create_time
    }

    fn reading(&self, key: &str) -> Option<f64> {
        match key {
            "cpu" => finite(f64::from(self.cpu)),
            "mem" => Some(self.mem as f64),
            "diskRead" => self.disk_read.and_then(finite),
            "diskWrite" => self.disk_write.and_then(finite),
            "io" => finite(self.io),
            "net" => finite(self.net),
            "gpu" => finite(f64::from(self.gpu)),
            "gpuMem" => self.gpu_mem.map(|bytes| bytes as f64),
            "power" => self.power.and_then(finite),
            "threads" => self.threads.map(f64::from),
            "handles" => self.handles.map(f64::from),
            _ => None,
        }
    }

    fn gpu_on(&self, adapter: &str) -> Option<f64> {
        use_on(&self.gpu_adapters, f64::from(self.gpu_untold), adapter)
    }
}

impl Recorded for TableProcess {
    fn name(&self) -> &str {
        &self.name
    }

    fn pid(&self) -> u32 {
        self.pid
    }

    fn create_time(&self) -> Option<i64> {
        self.create_time
    }

    fn reading(&self, key: &str) -> Option<f64> {
        let bytes = |bytes: u64| bytes as f64;
        match key {
            "cpu" => finite(self.cpu),
            "cpuMax" => finite(self.cpu_max),
            "mem" => Some(bytes(self.mem)),
            "disk" => self.disk.map(bytes),
            "diskRead" => self.disk_read.map(bytes),
            "diskWrite" => self.disk_write.map(bytes),
            "io" => Some(bytes(self.io)),
            "net" => self.net.map(bytes),
            "gpu" => finite(self.gpu),
            "gpuMem" => self.gpu_mem.map(bytes),
            "power" => self.power.and_then(finite),
            "seen" => Some(self.seen as f64),
            "threads" => self.threads.map(f64::from),
            "handles" => self.handles.map(f64::from),
            _ => None,
        }
    }

    fn gpu_on(&self, adapter: &str) -> Option<f64> {
        use_on(&self.gpu_adapters, self.gpu_untold, adapter)
    }
}

/// A process's value in a column; a disk total is its read and write together.
fn value_of(process: &dyn Recorded, key: &str) -> Option<f64> {
    if key == "disk" {
        return match (process.reading("diskRead"), process.reading("diskWrite")) {
            (None, None) => process.reading("disk"),
            (a, b) => Some(a.unwrap_or(0.) + b.unwrap_or(0.)),
        };
    }
    process.reading(key)
}

/// A process's reading for the trend or tooltip key: CPU and GPU in percent,
/// memory in bytes, disk and network in bytes per second (a range's totals
/// divided by `seconds`).
pub(super) fn process_value(
    process: &dyn Recorded,
    key: &str,
    seconds: Option<f64>,
) -> Option<f64> {
    let value = match key {
        "disk" => value_of(process, "disk"),
        "net" | "mem" | "gpu" => process.reading(key),
        _ => process.reading("cpu"),
    }?;
    Some(match (key, seconds) {
        ("disk" | "net", Some(seconds)) => value / seconds.max(1.),
        _ => value,
    })
}

/// A value of the trend or tooltip key as the table shows it.
pub(super) fn format_process(key: &str, value: f64, bits: bool) -> String {
    match key {
        "mem" => theme::memory(value),
        "disk" => charts::byte_rate(value),
        "net" => charts::net_rate(value, bits),
        _ => format!("{}%", theme::cpu(value)),
    }
}

#[derive(Clone, Copy)]
enum ProcRef<'a> {
    Live(&'a argus_core::ProcessRow),
    Recorded(&'a dyn Recorded),
}

impl<'a> ProcRef<'a> {
    fn name(self) -> &'a str {
        match self {
            Self::Live(p) => p.name.as_ref(),
            Self::Recorded(p) => p.name(),
        }
    }

    fn pid(self) -> u32 {
        match self {
            Self::Live(p) => p.pid,
            Self::Recorded(p) => p.pid(),
        }
    }

    fn pid_display(self) -> String {
        self.pid().to_string()
    }

    fn create_time(self) -> Option<i64> {
        match self {
            Self::Live(p) => Some(p.create_time.0),
            Self::Recorded(p) => p.create_time(),
        }
    }

    fn value(self, key: &str) -> Option<f64> {
        match self {
            // The process table's reading of the same quantity.
            Self::Live(p) => series::live_process_value(p, key),
            Self::Recorded(p) => value_of(p, key),
        }
    }

    /// What kind of program it is, which only a running process tells; a
    /// recorded one's name is looked up instead (`Kinds::section`).
    fn in_apps(self) -> bool {
        match self {
            Self::Live(p) => p.in_apps(),
            Self::Recorded(_) => false,
        }
    }

    fn windows_core(self) -> bool {
        match self {
            Self::Live(p) => p.windows_core,
            Self::Recorded(_) => false,
        }
    }

    fn target(self, frame: Option<i64>, live_by_key: &HashMap<(u32, i64), &str>) -> Option<Value> {
        let created = self.create_time().filter(|time| *time > 0)?;
        let end = frame?.checked_add(argus_core::history::FRAME_MS)?;
        if created >= end {
            return None;
        }
        let pid = self.pid();
        let name = self.name();
        match self {
            Self::Live(_) => Some(json!({
                "pid": pid,
                "createTime": created,
                "name": name,
                "historyFrame": frame,
            })),
            Self::Recorded(_) => live_by_key
                .get(&(pid, created))
                .filter(|live_name| **live_name == name)
                .map(|live_name| {
                    json!({
                        "pid": pid,
                        "createTime": created,
                        "name": *live_name,
                        "historyFrame": frame,
                    })
                }),
        }
    }
}

/// A line of the table: a category's heading (its groups, whether it is
/// open), or a group.
enum Entry {
    Heading(Section, Vec<usize>, bool),
    Row(usize),
}

/// A group of instances with one name, and its values in the shown columns.
struct Group<'a> {
    name: String,
    name_lower: String,
    instances: Vec<ProcRef<'a>>,
    values: Vec<Option<f64>>,
    trend: Option<Rc<Vec<Option<f64>>>>,
}

#[derive(Clone)]
struct PreparedCell {
    width: f32,
    alpha: f32,
    quiet: bool,
    text: SharedString,
}

enum PreparedRow {
    Heading {
        section: Section,
        count: SharedString,
        open: bool,
        cells: Vec<PreparedCell>,
    },
    Group {
        name: String,
        expandable: bool,
        expanded: bool,
        icon_id: Option<u32>,
        publisher: Option<SharedString>,
        count_badge: Option<SharedString>,
        single_pid_badge: Option<SharedString>,
        single_pid: String,
        pids: Rc<[String]>,
        target: Option<Value>,
        trend: Option<Rc<Vec<Option<f64>>>>,
        cells: Vec<PreparedCell>,
    },
    Instance {
        group_name: String,
        pid: String,
        pid_label: SharedString,
        target: Option<Value>,
        trend: Option<Rc<Vec<Option<f64>>>>,
        cells: Vec<PreparedCell>,
    },
    Rest {
        label: SharedString,
        cells: Vec<PreparedCell>,
    },
}

struct PreparedTable {
    net_missing: bool,
    rows: Vec<PreparedRow>,
}

/// What the table lists when it is not the running processes.
#[derive(Clone)]
enum Listed {
    /// The frame of a moment; none when no frame is recorded there.
    Moment(Option<Rc<HistoryFrame>>),
    /// The table of a range.
    Range(Rc<HistoryTable>),
}

impl Listed {
    /// Whether both are one answer, not only alike: a newer answer is listed
    /// anew.
    fn same(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Moment(Some(a)), Self::Moment(Some(b))) => Rc::ptr_eq(a, b),
            (Self::Moment(None), Self::Moment(None)) => true,
            (Self::Range(a), Self::Range(b)) => Rc::ptr_eq(a, b),
            _ => false,
        }
    }

    /// The moment's frame, when one is recorded there.
    fn frame(&self) -> Option<&HistoryFrame> {
        match self {
            Self::Moment(frame) => frame.as_deref(),
            Self::Range(_) => None,
        }
    }

    /// The range's table.
    fn table(&self) -> Option<&HistoryTable> {
        match self {
            Self::Moment(_) => None,
            Self::Range(table) => Some(table),
        }
    }
}

struct TableCacheKey {
    mode: TableMode,
    live: bool,
    snapshot: Option<Arc<argus_core::Snapshot>>,
    answer: Option<Listed>,
    trends: Option<Rc<HistoryTable>>,
    frame: Option<i64>,
    seconds_bits: u64,
    bits: bool,
    byte_unit: crate::frontend::units::ByteUnit,
    locale: argus_core::i18n::Locale,
    shown_keys: Vec<&'static str>,
    sort_key: &'static str,
    descending: bool,
    search: String,
    folded: Vec<String>,
    expanded: Vec<String>,
    kinds_version: u64,
}

impl PartialEq for TableCacheKey {
    fn eq(&self, other: &Self) -> bool {
        let same_arc = match (&self.snapshot, &other.snapshot) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        let same_answer = match (&self.answer, &other.answer) {
            (Some(a), Some(b)) => a.same(b),
            (None, None) => true,
            _ => false,
        };
        let same_trends = match (&self.trends, &other.trends) {
            (Some(a), Some(b)) => Rc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        self.mode == other.mode
            && self.live == other.live
            && same_arc
            && same_answer
            && same_trends
            && self.frame == other.frame
            && self.seconds_bits == other.seconds_bits
            && self.bits == other.bits
            && self.byte_unit == other.byte_unit
            && self.locale == other.locale
            && self.shown_keys == other.shown_keys
            && self.sort_key == other.sort_key
            && self.descending == other.descending
            && self.search == other.search
            && self.folded == other.folded
            && self.expanded == other.expanded
            && self.kinds_version == other.kinds_version
    }
}

pub(super) struct CachedHistoryTable {
    key: TableCacheKey,
    data: Rc<PreparedTable>,
}

fn build_row_menu(
    curve: Option<&str>,
    name: &str,
    pids: &[String],
    target: Option<Value>,
) -> Vec<MenuItem> {
    let drawn = curve.is_some_and(|c| c.eq_ignore_ascii_case(name));
    let no_target = target.is_none();
    let copied = if pids.is_empty() {
        name.to_owned()
    } else {
        tr!(
            "history.copy.text",
            name = name.to_owned(),
            pids = pids.join(&label("common.listSeparator"))
        )
    };
    vec![
        MenuItem::new(
            label(if drawn {
                "history.menu.curveOff"
            } else {
                "history.menu.curve"
            }),
            FrontendAction::History(Command::Curve((!drawn).then(|| name.to_owned()))),
        )
        .checked(drawn),
        MenuItem::new(
            label("common.goToProcess"),
            FrontendAction::RevealProcess(target.unwrap_or(Value::Null)),
        )
        .disabled(no_target),
        MenuItem::new(
            label("history.menu.copy"),
            FrontendAction::Copy(copied, "history.copied.namePid"),
        ),
    ]
}

impl Desktop {
    pub(super) fn history_table_min_height(&self) -> f32 {
        let geometry = self.perf.history.geometry.borrow();
        f32::from(geometry.table_head).max(36.)
            + 30.
            + ROW * 3.
            + scrollbar::SIZE
            + f32::from(geometry.table_foot).max(34.)
            + 2.
    }

    fn history_table_redraw(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.nav.page != Page::History {
            return;
        }
        if self.nav.page_enter_pending || self.page_entering(cx) {
            self.after_entrance(cx);
            return;
        }
        if self.has_region(regions::RegionKind::HistoryTable)
            && self.has_region(regions::RegionKind::Page)
        {
            self.redraw_region(regions::RegionKind::Page, window);
            self.refresh_region(regions::RegionKind::HistoryTable, cx);
            window.request_view_redraw(cx.entity_id());
        } else {
            self.history_redraw(window, cx);
        }
    }

    /// The title over the table: whose processes these are.
    fn history_table_title(&self) -> String {
        match self.perf.history.mode {
            // Following the latest readings, the table lists the processes as
            // they are now, every second: no moment to name.
            TableMode::Moment if self.history_table_live() => label("history.table.live"),
            TableMode::Moment => {
                let at = self
                    .perf
                    .history
                    .frame
                    .get()
                    .map(|frame| frame.ts)
                    .unwrap_or_else(|| self.history_moment());
                let time = with_offset(moment_label(at, true), at, self.history_offsets_differ());
                if self.perf.history.pin.is_none() && self.perf.history.follow {
                    tr!("history.table.latest", time = time)
                } else {
                    tr!("history.table.moment", time = time)
                }
            }
            TableMode::Range => {
                let (from, to) = self.history_table_range();
                // As the tip writes a span: across the change of the offset
                // each end carries its own, else the start's while the chart
                // spans such a change.
                let (range, split) = span_label(from, to, to - from < series::HOUR);
                let range = with_offset(range, from, self.history_offsets_differ() && !split);
                tr!("history.table.range", range = range)
            }
        }
    }

    pub(in crate::frontend) fn history_table(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.nav.palette;
        let mode = self.perf.history.mode;
        let bits = self.history_bits();
        let mode_key = if mode == TableMode::Range {
            "range"
        } else {
            "moment"
        };
        let pref = format!("history.columns.{mode_key}");
        let shown_keys = shown_columns(&self.prefs.get::<Value>(&pref, Value::Null), mode);
        let shown = columns(mode)
            .iter()
            .filter(|c| shown_keys.contains(&c.key))
            .copied()
            .collect::<Vec<_>>();
        let live = mode == TableMode::Moment && self.history_table_live();
        let answer = match mode {
            TableMode::Moment if live => None,
            TableMode::Moment => match &self.perf.history.frame {
                Heard::NotYet => None,
                Heard::Nothing => Some(Listed::Moment(None)),
                Heard::Told(frame) => Some(Listed::Moment(Some(frame.clone()))),
            },
            TableMode::Range => self.perf.history.table.clone().map(Listed::Range),
        };
        let no_answer = answer.is_none();
        // Live processes are the running ones: any of them can be gone to.
        let frame = if live {
            self.snapshot.as_ref().map(|s| s.timestamp)
        } else {
            answer
                .as_ref()
                .and_then(Listed::frame)
                .map(|frame| frame.ts)
        };
        let seconds = match mode {
            TableMode::Moment => 1.,
            TableMode::Range => {
                let (from, to) = self.history_table_range();
                answer
                    .as_ref()
                    .and_then(Listed::table)
                    .map(|table| table.recorded as f64)
                    .unwrap_or((to - from) as f64)
                    .max(1000.)
                    / 1000.
            }
        };
        let trend_key = self.history_trend_key();
        let trend_color = match trend_key {
            "mem" => p.memory,
            "disk" => p.io,
            "net" => p.network,
            "gpu" => p.gpu,
            _ => p.cpu,
        };
        let has_trend = self.history_trend_shown();
        let moment_trends = (mode == TableMode::Moment)
            .then(|| {
                self.perf
                    .history
                    .trends
                    .as_ref()
                    .or(if self.options.fixture.is_some() {
                        self.perf.history.table.as_ref()
                    } else {
                        None
                    })
                    .cloned()
            })
            .flatten();
        let search = self
            .overlay
            .inputs
            .get("historySearch")
            .map(|input| argus_view_logic::search_fold::fold(input.read(cx).value().trim()))
            .unwrap_or_default();
        let searching = !search.is_empty();
        // The order survives restarts (`tableSort.history`).
        let (sort_key, descending) = {
            let saved = tables::Sort::saved(Page::History, &self.prefs)
                .map(|sort| (sort.key.field(), sort.descending));
            match saved {
                Some(saved) if saved.0 == "name" || shown.iter().any(|c| c.key == saved.0) => saved,
                // A column this source does not show orders nothing.
                _ => ("cpu", true),
            }
        };
        let mut folded_vec: Vec<String> = self.perf.history.folded.iter().cloned().collect();
        folded_vec.sort();
        let mut expanded_vec: Vec<String> = self.perf.history.expanded.iter().cloned().collect();
        expanded_vec.sort();
        let cache_key = TableCacheKey {
            mode,
            live,
            snapshot: self.snapshot.clone(),
            answer: answer.clone(),
            trends: moment_trends.clone(),
            frame,
            seconds_bits: seconds.to_bits(),
            bits,
            byte_unit: crate::frontend::units::ByteUnit::current(),
            locale: argus_core::i18n::locale(),
            shown_keys: shown_keys.clone(),
            sort_key,
            descending,
            search: search.clone(),
            folded: folded_vec,
            expanded: expanded_vec,
            kinds_version: self.perf.history.kinds.version,
        };
        let prepared = if let Some(cached) = self
            .perf
            .history
            .table_cache
            .as_ref()
            .filter(|c| c.key == cache_key)
        {
            cached.data.clone()
        } else {
            let live_slice = self.snapshot.as_ref().map_or(&[][..], |s| &s.processes);
            let recorded = |process| ProcRef::Recorded(process);
            let processes: Vec<ProcRef<'_>> = if live {
                live_slice.iter().map(ProcRef::Live).collect()
            } else {
                match &answer {
                    Some(Listed::Moment(Some(frame))) => frame
                        .processes
                        .iter()
                        .map(|process| recorded(process))
                        .collect(),
                    Some(Listed::Range(table)) => table
                        .processes
                        .iter()
                        .map(|process| recorded(process))
                        .collect(),
                    Some(Listed::Moment(None)) | None => Vec::new(),
                }
            };
            // Trends: a range's own; in moment mode, each process over the window.
            let trend_source: &[TableProcess] = match mode {
                TableMode::Range => answer
                    .as_ref()
                    .and_then(Listed::table)
                    .map_or(&[][..], |table| &table.processes),
                TableMode::Moment => moment_trends
                    .as_deref()
                    .map_or(&[][..], |trends| &trends.processes),
            };
            type InstanceKey = (String, u32, Option<i64>);
            type SharedTrend = Rc<Vec<Option<f64>>>;
            let mut trend_by_name: HashMap<String, Vec<Option<f64>>> = HashMap::new();
            let mut trend_by_instance: HashMap<InstanceKey, SharedTrend> = HashMap::new();
            for process in trend_source {
                let trend: SharedTrend = Rc::new(
                    process
                        .trend
                        .iter()
                        .map(|value| value.and_then(finite))
                        .collect(),
                );
                let name = process.name.to_lowercase();
                let sum = trend_by_name.entry(name.clone()).or_default();
                if sum.len() < trend.len() {
                    sum.resize(trend.len(), None);
                }
                for (i, v) in trend.iter().enumerate() {
                    if let Some(v) = v {
                        sum[i] = Some(sum[i].unwrap_or(0.) + v);
                    }
                }
                trend_by_instance.insert((name, process.pid, process.create_time), trend);
            }
            let trend_by_name: HashMap<String, Rc<Vec<Option<f64>>>> = trend_by_name
                .into_iter()
                .map(|(k, v)| (k, Rc::new(v)))
                .collect();
            let instance_trend = |process: ProcRef<'_>, name_lower: &str| {
                trend_by_instance
                    .get(&(name_lower.to_owned(), process.pid(), process.create_time()))
                    .cloned()
            };
            // Per-process network needs the privileged service under a standard user.
            let net_missing = self.snapshot.as_ref().is_some_and(|s| !s.process_network)
                && !processes.iter().any(|p| p.value("net").unwrap_or(0.) > 0.);
            let aggregate = |instances: &[ProcRef<'_>]| -> Vec<Option<f64>> {
                shown
                    .iter()
                    .map(|column| {
                        let mut count = 0usize;
                        let mut acc = 0.0f64;
                        for p in instances {
                            if let Some(v) = p.value(column.key) {
                                if count == 0 {
                                    acc = v;
                                } else if column.additive {
                                    acc += v;
                                } else {
                                    acc = acc.max(v);
                                }
                                count += 1;
                            }
                        }
                        (count > 0).then_some(acc)
                    })
                    .collect()
            };
            let mut groups: Vec<Group<'_>> = Vec::new();
            let mut group_index: HashMap<String, usize> = HashMap::new();
            for &process in &processes {
                let raw_name = process.name();
                if searching && !model::contains_folded(raw_name, &search) {
                    continue;
                }
                let lower = raw_name.to_lowercase();
                if let Some(&idx) = group_index.get(&lower) {
                    groups[idx].instances.push(process);
                } else {
                    let idx = groups.len();
                    group_index.insert(lower.clone(), idx);
                    groups.push(Group {
                        name: raw_name.to_owned(),
                        name_lower: lower,
                        instances: vec![process],
                        values: Vec::new(),
                        trend: None,
                    });
                }
            }
            for group in &mut groups {
                group.values = aggregate(&group.instances);
                group.trend = trend_by_name.get(&group.name_lower).cloned();
            }
            let sort_index = shown.iter().position(|c| c.key == sort_key);
            if live && groups.len() > LIVE_GROUPS {
                let busy = |group: &Group<'_>| match sort_index {
                    Some(i) => group.values[i].unwrap_or(f64::NEG_INFINITY),
                    None => group
                        .instances
                        .iter()
                        .filter_map(|process| process.value("cpu"))
                        .sum(),
                };
                groups.sort_by(|a, b| busy(b).total_cmp(&busy(a)));
                groups.truncate(LIVE_GROUPS);
            }
            groups.sort_by(|a, b| {
                let order = match sort_index {
                    Some(i) => a.values[i]
                        .unwrap_or(f64::NEG_INFINITY)
                        .total_cmp(&b.values[i].unwrap_or(f64::NEG_INFINITY)),
                    None => collation::compare(&a.name, &b.name),
                };
                if descending { order.reverse() } else { order }
            });
            let section_of = |group: &Group<'_>| {
                if live {
                    Section::of(
                        group.instances.iter().any(|p| p.in_apps()),
                        group.instances.iter().all(|p| p.windows_core()),
                    )
                } else {
                    self.perf.history.kinds.section(&group.name)
                }
            };
            let mut entries = Vec::new();
            if sort_index.is_none() {
                for section in Section::ALL {
                    let members = (0..groups.len())
                        .filter(|i| section_of(&groups[*i]) == section)
                        .collect::<Vec<_>>();
                    if members.is_empty() {
                        continue;
                    }
                    let open = searching || !self.perf.history.folded.contains(section.key());
                    entries.push(Entry::Heading(section, members.clone(), open));
                    if open {
                        entries.extend(members.into_iter().map(Entry::Row));
                    }
                }
            } else {
                entries.extend((0..groups.len()).map(Entry::Row));
            }
            let missing_label: SharedString = label("format.missing").into();
            let format = |column: &Column, value: Option<f64>| -> SharedString {
                if column.key == "net" && net_missing {
                    return missing_label.clone();
                }
                let Some(v) = value else {
                    return missing_label.clone();
                };
                match column.kind {
                    Kind::Percent => theme::cpu(v).into(),
                    Kind::Bytes => theme::memory(v).into(),
                    Kind::Rate => {
                        if column.key == "net" {
                            if v * if bits { 8. } else { 1. } < 1. {
                                SharedString::new_static("0")
                            } else {
                                charts::net_rate(v, bits).into()
                            }
                        } else if v < 1. {
                            SharedString::new_static("0")
                        } else {
                            charts::byte_rate(v).into()
                        }
                    }
                    Kind::Total => {
                        if v < 512. {
                            SharedString::new_static("0")
                        } else {
                            theme::memory(v).into()
                        }
                    }
                    Kind::Power => columns::power_label(v).into(),
                    Kind::Count => crate::regional::count(v).into(),
                    Kind::Duration => duration_label(v as i64).into(),
                }
            };
            let heat = |column: &Column, value: Option<f64>| -> f32 {
                let Some(v) = value else { return 0. };
                if column.heat.is_empty() || (column.key == "net" && net_missing) {
                    return 0.;
                }
                let v = if column.kind == Kind::Total {
                    v / seconds
                } else {
                    v
                };
                theme::heat_alpha(column.heat, v)
            };
            let mut by_name: HashMap<String, &argus_core::ProcessRow> =
                HashMap::with_capacity(live_slice.len());
            let mut live_by_key: HashMap<(u32, i64), &str> =
                HashMap::with_capacity(live_slice.len());
            for process in live_slice {
                by_name
                    .entry(process.name.to_lowercase())
                    .or_insert(process);
                live_by_key
                    .entry((process.pid, process.create_time.0))
                    .or_insert(process.name.as_ref());
            }
            let make_cells = |values: &[Option<f64>], with_heat: bool| -> Vec<PreparedCell> {
                shown
                    .iter()
                    .zip(values)
                    .map(|(column, value)| PreparedCell {
                        width: column.width,
                        alpha: if with_heat { heat(column, *value) } else { 0. },
                        quiet: column.key == "net" && net_missing,
                        text: format(column, *value),
                    })
                    .collect()
            };
            let mut rows = Vec::with_capacity(entries.len());
            for entry in entries {
                match entry {
                    Entry::Heading(section, members, open) => {
                        let instances = members
                            .iter()
                            .flat_map(|i| groups[*i].instances.iter().copied())
                            .collect::<Vec<_>>();
                        let values = aggregate(&instances);
                        rows.push(PreparedRow::Heading {
                            section,
                            count: members.len().to_string().into(),
                            open,
                            cells: make_cells(&values, false),
                        });
                    }
                    Entry::Row(index) => {
                        let group = &groups[index];
                        let expandable = group.instances.len() > 1;
                        let expanded =
                            expandable && self.perf.history.expanded.contains(&group.name);
                        let icon_process = by_name.get(&group.name_lower).copied();
                        let publisher = icon_process
                            .and_then(|process| process.company.as_deref())
                            .filter(|company| !company.is_empty())
                            .map(|s| SharedString::from(s.to_owned()));
                        let single = (group.instances.len() == 1).then(|| group.instances[0]);
                        let single_pid = single.map(ProcRef::pid_display).unwrap_or_default();
                        let single_pid_badge = single.map(|_| {
                            SharedString::from(tr!("history.table.pid", pid = &single_pid))
                        });
                        let count_badge = expandable
                            .then(|| SharedString::from(format!("×{}", group.instances.len())));
                        let pids: Rc<[String]> = group
                            .instances
                            .iter()
                            .map(|process| process.pid_display())
                            .collect::<Vec<_>>()
                            .into();
                        let target = single.and_then(|p| p.target(frame, &live_by_key));
                        rows.push(PreparedRow::Group {
                            name: group.name.clone(),
                            expandable,
                            expanded,
                            icon_id: icon_process.and_then(|p| p.icon),
                            publisher,
                            count_badge,
                            single_pid_badge,
                            single_pid,
                            pids,
                            target,
                            trend: group.trend.clone(),
                            cells: make_cells(&group.values, true),
                        });
                        if expanded {
                            let mut instances = group.instances.clone();
                            if let Some(i) = sort_index {
                                let key = shown[i].key;
                                instances.sort_by(|a, b| {
                                    b.value(key)
                                        .unwrap_or(f64::NEG_INFINITY)
                                        .total_cmp(&a.value(key).unwrap_or(f64::NEG_INFINITY))
                                });
                            }
                            let rest = instances.split_off(instances.len().min(4));
                            for process in instances {
                                let pid = process.pid_display();
                                let pid_label = tr!("history.table.pid", pid = &pid).into();
                                let single_values: Vec<Option<f64>> = shown
                                    .iter()
                                    .map(|column| process.value(column.key))
                                    .collect();
                                rows.push(PreparedRow::Instance {
                                    group_name: group.name.clone(),
                                    pid,
                                    pid_label,
                                    target: process.target(frame, &live_by_key),
                                    trend: instance_trend(process, &group.name_lower),
                                    cells: make_cells(&single_values, true),
                                });
                            }
                            if !rest.is_empty() {
                                let values = aggregate(&rest);
                                rows.push(PreparedRow::Rest {
                                    label: tr!("history.table.rest", count = rest.len()).into(),
                                    cells: make_cells(&values, true),
                                });
                            }
                        }
                    }
                }
            }
            let data = Rc::new(PreparedTable { net_missing, rows });
            self.perf.history.table_cache = Some(CachedHistoryTable {
                key: cache_key,
                data: data.clone(),
            });
            data
        };
        let net_missing = prepared.net_missing;
        let net_shown = shown.iter().any(|c| c.key == "net");
        let column_name = |key: &str| label(&format!("history.column.{mode_key}.{key}"));
        let columns_width =
            if has_trend { TREND_WIDTH } else { 0. } + shown.iter().map(|c| c.width).sum::<f32>();
        let measured_width = f32::from(self.perf.history.geometry.borrow().table_width);
        let hlayout = TableHorizontalLayout::solve(measured_width, columns_width);
        let hscroll = self.perf.history.table_hscroll.clone();
        if !hlayout.overflows && hscroll.offset().x != px(0.) {
            hscroll.set_offset(point(px(0.), px(0.)));
        }
        // The head: frozen name column on the left, trend and shown columns on
        // the right (scrolling horizontally when narrower than the columns).
        let mut head_cols = div()
            .h_full()
            .w(px(columns_width))
            .flex_shrink_0()
            .flex()
            .items_center();
        if has_trend {
            head_cols = head_cols.child(
                div()
                    .id("history-head-trend")
                    .w(px(TREND_WIDTH))
                    .flex_shrink_0()
                    .px(px(8.))
                    .truncate()
                    .child(tr!(
                        "history.column.trend",
                        name = label(&format!("history.trend.{trend_key}"))
                    ))
                    .tooltip(|window, cx| {
                        widgets::tooltip(label("history.column.trendTitle"), window, cx)
                    }),
            );
        }
        for column in &shown {
            head_cols = head_cols.child(self.history_head_cell(
                column.key,
                column_name(column.key),
                HeaderSlot::Value(column.width),
                sort_key,
                descending,
                column.key == "net" && net_missing,
                cx,
            ));
        }
        // Keep tracking `hscroll` even when all columns fit so GPUI resets
        // `max_offset`, updates `bounds`, and ends any active horizontal glide
        // as soon as the table widens past the overflow threshold.
        let head_lane = div()
            .id("history-head-columns")
            .h_full()
            .flex()
            .items_center()
            .overflow_x_scroll()
            .track_scroll(&hscroll)
            .when(hlayout.overflows, |d| d.flex_1().min_w_0())
            .when(!hlayout.overflows, |d| {
                d.w(px(columns_width)).flex_shrink_0()
            })
            .child(head_cols);
        let head = div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_shrink_0()
            .h(px(30.))
            .items_center()
            .pl(px(ROW_PAD_X))
            .pr(px(ROW_PAD_X + scrollbar::SIZE))
            .border_b_1()
            .border_color(p.stroke)
            .text_size(theme::font(12.))
            .text_color(p.muted)
            .child(self.history_head_cell(
                "name",
                label("common.name"),
                HeaderSlot::Name(hlayout.name_width),
                sort_key,
                descending,
                false,
                cx,
            ))
            .child(head_lane);
        let list_scroll = self.perf.history.table_scroll.clone();
        let base_scroll = list_scroll.0.borrow().base_handle.clone();
        let region_view = window.current_view();
        let body = if prepared.rows.is_empty() {
            div()
                .id("history-processes")
                .flex_1()
                .min_h(px(ROW * 3.))
                .min_w_0()
                .pr(px(scrollbar::SIZE))
                .overflow_y_scroll()
                .track_scroll(&base_scroll)
                .flex()
                .flex_col()
                .child(div().p_4().text_color(p.faint).child(label(if no_answer {
                    "history.table.loading"
                } else if mode == TableMode::Range {
                    "history.table.emptyRange"
                } else {
                    "history.noRecordAt"
                })))
                .into_any_element()
        } else {
            let desktop = cx.entity().downgrade();
            let curve = self.perf.history.curve.clone();
            let selected_row = self.perf.history.selected.clone();
            let table_data = prepared.clone();
            let row_hscroll = hscroll.clone();
            let overflows = hlayout.overflows;
            let name_width = hlayout.name_width;
            let list = uniform_list(
                "history-processes-list",
                table_data.rows.len(),
                move |visible: std::ops::Range<usize>, _window: &mut Window, cx: &mut App| {
                    let render_cell = |c: &PreparedCell| {
                        div()
                            .h_full()
                            .w(px(c.width))
                            .flex_shrink_0()
                            .px(px(8.))
                            .flex()
                            .items_center()
                            .justify_end()
                            .when(c.alpha > 0., |d| d.bg(p.heat.opacity(c.alpha)))
                            .when(c.quiet, |d| d.text_color(p.faint))
                            .child(div().min_w_0().truncate().child(c.text.clone()))
                    };
                    let name_box = || name_column_div(name_width);
                    let render_columns =
                        |trend_el: Option<AnyElement>, cells: &[PreparedCell]| -> AnyElement {
                            let mut strip = div()
                                .h_full()
                                .w(px(columns_width))
                                .flex_shrink_0()
                                .flex()
                                .items_center();
                            if let Some(trend_el) = trend_el {
                                strip = strip.child(trend_el);
                            }
                            for c in cells {
                                strip = strip.child(render_cell(c));
                            }
                            if overflows {
                                ScrolledColumns {
                                    content: strip.into_any_element(),
                                    hscroll: row_hscroll.clone(),
                                    columns_width: px(columns_width),
                                }
                                .into_any_element()
                            } else {
                                strip.into_any_element()
                            }
                        };
                    let mut out = Vec::with_capacity(visible.len());
                    for index in visible {
                        let Some(entry) = table_data.rows.get(index) else {
                            continue;
                        };
                        // Each virtual row is a layout root. Fill the list width so
                        // its flexible name column gets the same space as the header's.
                        let row = div()
                            .w_full()
                            .min_w_0()
                            .h(px(ROW))
                            .flex()
                            .items_center()
                            .px(px(ROW_PAD_X));
                        match entry {
                            PreparedRow::Heading {
                                section,
                                count,
                                open,
                                cells,
                            } => {
                                let key = section.key();
                                let tone = match section {
                                    Section::Apps => p.group_apps,
                                    Section::Background => p.group_background,
                                    Section::Windows => p.group_windows,
                                };
                                let line = row
                                    .id(SharedString::from(format!("history-section-{key}")))
                                    .bg(tone.opacity(tables::HEADING_TINT))
                                    .when(!searching, |d| d.cursor_pointer())
                                    .child(
                                        name_box()
                                            .px(px(8.))
                                            .flex()
                                            .items_center()
                                            .gap_2()
                                            .child(
                                                div()
                                                    .w(px(16.))
                                                    .h(px(16.))
                                                    .flex_shrink_0()
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .when(searching, |d| d.opacity(0.4))
                                                    .child(
                                                        icon(
                                                            if *open {
                                                                "ChevronDown"
                                                            } else {
                                                                "ChevronRight"
                                                            },
                                                            p.muted,
                                                        )
                                                        .size(px(13.)),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .size(px(8.))
                                                    .flex_shrink_0()
                                                    .rounded(px(2.))
                                                    .bg(tone),
                                            )
                                            .child(
                                                div()
                                                    .min_w_0()
                                                    .truncate()
                                                    .font_weight(theme::LABEL_WEIGHT)
                                                    .text_color(p.ink)
                                                    .child(label(&format!(
                                                        "processes.section.{key}"
                                                    ))),
                                            )
                                            .child(
                                                div()
                                                    .flex_shrink_0()
                                                    .min_w(px(22.))
                                                    .px(px(7.))
                                                    .rounded_full()
                                                    .bg(tone.opacity(tables::COUNT_TINT))
                                                    .text_color(tone.blend(p.ink.opacity(0.22)))
                                                    .text_size(theme::font(11.))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .line_height(px(18.))
                                                    .flex()
                                                    .justify_center()
                                                    .child(count.clone()),
                                            ),
                                    )
                                    .child(render_columns(
                                        has_trend.then(|| {
                                            div()
                                                .w(px(TREND_WIDTH))
                                                .flex_shrink_0()
                                                .into_any_element()
                                        }),
                                        cells,
                                    ));
                                let owner = desktop.clone();
                                out.push(
                                    line.on_click(move |_, window, cx| {
                                        if searching {
                                            return;
                                        }
                                        let _ = owner.update(cx, |this, cx| {
                                            if !this.perf.history.folded.remove(key) {
                                                this.perf.history.folded.insert(key.to_owned());
                                            }
                                            let mut folded = this
                                                .perf
                                                .history
                                                .folded
                                                .iter()
                                                .cloned()
                                                .collect::<Vec<_>>();
                                            folded.sort();
                                            this.prefs.set("history.foldedSections", folded);
                                            this.history_table_redraw(window, cx);
                                        });
                                    })
                                    .into_any_element(),
                                );
                            }
                            PreparedRow::Group {
                                name,
                                expandable,
                                expanded,
                                icon_id,
                                publisher,
                                count_badge,
                                single_pid_badge,
                                single_pid,
                                pids,
                                target,
                                trend,
                                cells,
                            } => {
                                let selected = selected_row.as_deref() == Some(name.as_str());
                                let icon_el = desktop
                                    .upgrade()
                                    .and_then(|d| {
                                        let app = d.read(cx);
                                        icon_id.and_then(|id| app.process_image(id))
                                    })
                                    .map_or_else(
                                        || {
                                            icon("AppIcon", p.muted)
                                                .size(px(16.))
                                                .flex_shrink_0()
                                                .into_any_element()
                                        },
                                        |image| {
                                            img(image)
                                                .size(px(16.))
                                                .flex_shrink_0()
                                                .into_any_element()
                                        },
                                    );
                                let expand_owner = desktop.clone();
                                let toggle_key = name.clone();
                                let line = row
                                    .id(SharedString::from(format!("history-row-{name}")))
                                    .when(selected, |d| d.bg(p.control))
                                    .when(!selected, |d| d.hover(move |s| s.bg(p.hover)))
                                    .child(
                                        name_box()
                                            .px(px(8.))
                                            .flex()
                                            .items_center()
                                            .gap_2()
                                            .child(
                                                div()
                                                    .id(SharedString::from(format!(
                                                        "history-expand-{name}"
                                                    )))
                                                    .w(px(16.))
                                                    .h(px(16.))
                                                    .flex_shrink_0()
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .rounded(px(3.))
                                                    .when(*expandable, |d| {
                                                        d.hover(move |s| s.bg(p.hover_strong))
                                                            .child(
                                                                icon(
                                                                    if *expanded {
                                                                        "ChevronDown"
                                                                    } else {
                                                                        "ChevronRight"
                                                                    },
                                                                    p.muted,
                                                                )
                                                                .size(px(13.)),
                                                            )
                                                            .on_mouse_down(
                                                                MouseButton::Left,
                                                                |_, _, cx| cx.stop_propagation(),
                                                            )
                                                            .on_click(move |_, window, cx| {
                                                                let _ = expand_owner.update(
                                                                    cx,
                                                                    |this, cx| {
                                                                        if !this
                                                                            .perf
                                                                            .history
                                                                            .expanded
                                                                            .remove(&toggle_key)
                                                                        {
                                                                            this.perf
                                                                                .history
                                                                                .expanded
                                                                                .insert(
                                                                                    toggle_key
                                                                                        .clone(),
                                                                                );
                                                                        }
                                                                        this.history_table_redraw(
                                                                            window, cx,
                                                                        );
                                                                    },
                                                                );
                                                            })
                                                    }),
                                            )
                                            .child(icon_el)
                                            .child(div().min_w_0().truncate().child(name.clone()))
                                            .when_some(count_badge.clone(), |d, badge| {
                                                d.child(
                                                    div()
                                                        .flex_shrink_0()
                                                        .text_size(theme::font(11.))
                                                        .text_color(p.faint)
                                                        .child(badge),
                                                )
                                            })
                                            .when_some(single_pid_badge.clone(), |d, badge| {
                                                d.child(
                                                    div()
                                                        .flex_shrink_0()
                                                        .text_size(theme::font(11.))
                                                        .text_color(p.faint)
                                                        .child(badge),
                                                )
                                            })
                                            .when_some(publisher.clone(), |d, publisher| {
                                                d.child(
                                                    div()
                                                        .min_w_0()
                                                        .truncate()
                                                        .text_size(theme::font(11.))
                                                        .text_color(p.faint)
                                                        .child(publisher),
                                                )
                                            }),
                                    )
                                    .child(render_columns(
                                        has_trend.then(|| sparkline(trend.clone(), trend_color)),
                                        cells,
                                    ));
                                let expandable = *expandable;
                                let running = target.is_some();
                                let reveal = FrontendAction::RevealProcess(
                                    target.clone().unwrap_or(Value::Null),
                                );
                                let menu =
                                    build_row_menu(curve.as_deref(), name, pids, target.clone());
                                let select_key = name.clone();
                                let dbl_key = name.clone();
                                let single_pid = single_pid.clone();
                                let click_owner = desktop.clone();
                                let menu_owner = desktop.clone();
                                out.push(
                                    line.on_click(move |event: &ClickEvent, window, cx| {
                                        let _ = click_owner.update(cx, |this, cx| {
                                            this.perf.history.selected = Some(select_key.clone());
                                            if event.click_count() >= 2 {
                                                if expandable {
                                                    if !this.perf.history.expanded.remove(&dbl_key)
                                                    {
                                                        this.perf
                                                            .history
                                                            .expanded
                                                            .insert(dbl_key.clone());
                                                    }
                                                } else if running {
                                                    this.act(reveal.clone(), window, cx);
                                                } else {
                                                    let exited = tr!(
                                                        "history.instanceUnavailable",
                                                        name = dbl_key.clone(),
                                                        pid = single_pid.clone()
                                                    );
                                                    this.notify_toast(
                                                        widgets::ToastKind::Info,
                                                        exited,
                                                    );
                                                }
                                            }
                                            this.history_table_redraw(window, cx);
                                        });
                                    })
                                    .on_mouse_down(MouseButton::Right, move |_, window, cx| {
                                        let _ = menu_owner.update(cx, |this, cx| {
                                            this.act(
                                                FrontendAction::Popup(menu.clone()),
                                                window,
                                                cx,
                                            );
                                        });
                                    })
                                    .into_any_element(),
                                );
                            }
                            PreparedRow::Instance {
                                group_name,
                                pid,
                                pid_label,
                                target,
                                trend,
                                cells,
                            } => {
                                let line = row
                                    .text_color(p.muted)
                                    .hover(move |s| s.bg(p.hover))
                                    .child(
                                        name_box()
                                            .pl(px(56.))
                                            .pr(px(8.))
                                            .truncate()
                                            .child(pid_label.clone()),
                                    )
                                    .child(render_columns(
                                        has_trend.then(|| sparkline(trend.clone(), trend_color)),
                                        cells,
                                    ));
                                let menu = build_row_menu(
                                    curve.as_deref(),
                                    group_name,
                                    std::slice::from_ref(pid),
                                    target.clone(),
                                );
                                let menu_owner = desktop.clone();
                                out.push(
                                    line.on_mouse_down(MouseButton::Right, move |_, window, cx| {
                                        let _ = menu_owner.update(cx, |this, cx| {
                                            this.act(
                                                FrontendAction::Popup(menu.clone()),
                                                window,
                                                cx,
                                            );
                                        });
                                    })
                                    .into_any_element(),
                                );
                            }
                            PreparedRow::Rest { label, cells } => {
                                let line = row
                                    .text_color(p.faint)
                                    .child(
                                        name_box()
                                            .pl(px(56.))
                                            .pr(px(8.))
                                            .truncate()
                                            .child(label.clone()),
                                    )
                                    .child(render_columns(
                                        has_trend.then(|| {
                                            div()
                                                .w(px(TREND_WIDTH))
                                                .flex_shrink_0()
                                                .into_any_element()
                                        }),
                                        cells,
                                    ));
                                out.push(line.into_any_element());
                            }
                        }
                    }
                    out
                },
            )
            .flex_grow_1()
            .min_w_0()
            .size_full()
            .pr(px(scrollbar::SIZE))
            .with_sizing_behavior(ListSizingBehavior::Auto)
            .track_scroll(&list_scroll);
            div()
                .id("history-processes")
                .relative()
                .flex()
                .flex_row()
                .items_center()
                .flex_1()
                .min_h(px(ROW * 3.))
                .min_w_0()
                .size_full()
                .child(list)
                .child(
                    scrollbar::scrollbar("history-processes-scrollbar", &base_scroll, p.dark)
                        .view(region_view),
                )
                .into_any_element()
        };
        // The card's head: whose processes, the mode, a search, the columns.
        let clearing = self.perf.history.pin.is_some() || self.perf.history.selection.is_some();
        let mode_choice = self.segments(
            "history-table-mode",
            vec![
                (
                    label("history.table.modeMoment"),
                    None,
                    FrontendAction::History(Command::Mode(false)),
                    mode == TableMode::Moment,
                ),
                (
                    label("history.table.modeRange"),
                    None,
                    FrontendAction::History(Command::Mode(true)),
                    mode == TableMode::Range,
                ),
            ],
            cx,
        );
        let mut chooser_items = vec![
            MenuItem::new(
                label(&format!("history.table.chooser.{mode_key}")),
                FrontendAction::CloseOverlay,
            )
            .disabled(true),
        ];
        chooser_items.extend(columns(mode).iter().map(|column| {
            let mut item = MenuItem::new(
                column_name(column.key),
                FrontendAction::History(Command::Column(column.key)),
            )
            .checked(shown_keys.contains(&column.key))
            .stay();
            if column.key == "net" && net_missing {
                item = item.detail(label("history.menu.needsService"));
            }
            item
        }));
        chooser_items.push(MenuItem::separator());
        chooser_items.push(
            MenuItem::new(
                label("history.table.trend"),
                FrontendAction::History(Command::Trend),
            )
            .checked(has_trend)
            .stay(),
        );
        chooser_items.push(MenuItem::new(
            label("history.table.resetColumns"),
            FrontendAction::History(Command::ResetColumns),
        ));
        let search_input = self.history_search_input(window, cx);
        let heading = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_x(px(10.))
            .gap_y_1()
            .pt(px(8.))
            .px(px(14.))
            .pb(px(6.))
            .child(
                div()
                    .text_size(theme::font(14.))
                    .font_weight(theme::LABEL_WEIGHT)
                    .child(self.history_table_title()),
            )
            .when(clearing, |d| {
                d.child(
                    div()
                        .id("history-clear")
                        .size(px(22.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(4.))
                        .cursor_pointer()
                        .hover(move |s| s.bg(p.hover))
                        .child(icon("CloseIcon", p.muted).size(px(13.)))
                        .tooltip(|window, cx| {
                            widgets::tooltip(label("history.clearCursor"), window, cx)
                        })
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.history_command(Command::ClearCursor, window, cx)
                        })),
                )
            })
            .child(mode_choice)
            .child(div().flex_1())
            .child(div().w(px(200.)).child(self.text_field(
                &search_input,
                widgets::input(&search_input),
                widgets::Field::Boxed,
                label("history.table.search").into(),
                true,
                window,
                cx,
            )))
            .child(
                div()
                    .relative()
                    .child(
                        self.btn_small(
                            "history-columns",
                            label("history.table.columns"),
                            Some("ColumnsIcon"),
                            Tone::Plain,
                        )
                        .on_click(cx.listener(
                            move |this, _, window, cx| {
                                this.open_anchored(
                                    chooser_items.clone(),
                                    "history-columns",
                                    layout::Side::Below,
                                    window,
                                    cx,
                                );
                            },
                        )),
                    )
                    .child(layout::anchor_probe(
                        "history-columns",
                        self.nav.anchors.clone(),
                    )),
            );
        // Without the privileged service the network column has no records.
        let notice = (net_shown && net_missing).then(|| {
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_2()
                .mx(px(14.))
                .mb(px(6.))
                .px(px(10.))
                .py(px(6.))
                .rounded(px(6.))
                .bg(p.io.opacity(0.08))
                .text_size(theme::font(12.))
                .text_color(p.muted)
                .child(icon("ShieldAlertIcon", p.io).size(px(14.)))
                .child(label("history.table.netService"))
                .child(
                    div()
                        .id("history-net-service")
                        .text_color(p.accent)
                        .cursor_pointer()
                        .child(label("history.unrecorded.install"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.act(
                                FrontendAction::SettingsSection("permissions".into()),
                                window,
                                cx,
                            );
                            this.act(FrontendAction::Page(Page::Settings), window, cx);
                        })),
                )
        });
        let recording_off = !self.held.settings.history;
        let foot = div()
            .flex()
            .flex_wrap()
            .justify_between()
            .gap_x_4()
            .gap_y_1()
            .px(px(14.))
            .py(px(8.))
            .border_t_1()
            .border_color(p.stroke)
            .text_size(theme::font(12.))
            .text_color(p.muted)
            .when_some(self.perf.history.first, |d, ts| {
                d.child(
                    div().flex().gap_1().child(label("history.earliest")).child(
                        div()
                            .font_weight(theme::LABEL_WEIGHT)
                            .text_color(p.ink)
                            .child(moment_label(ts, false)),
                    ),
                )
            })
            .child(if self.held.settings.unread {
                div().child(label("app.settingsUnread")).into_any_element()
            } else if recording_off {
                let text = label("history.off");
                let (before, rest) = text.split_once("<link>").unwrap_or((&text, ""));
                let (link, after) = rest.split_once("</link>").unwrap_or((rest, ""));
                div()
                    .flex()
                    .items_center()
                    .child(before.to_owned())
                    .child(
                        div()
                            .id("history-open-settings")
                            .text_color(p.accent)
                            .cursor_pointer()
                            .child(link.to_owned())
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.history_command(Command::Settings, window, cx)
                            })),
                    )
                    .child(after.to_owned())
                    .into_any_element()
            } else {
                div().child(label("history.note")).into_any_element()
            });
        // Room for three rows under the head and over the foot, as tall as
        // they wrapped last (a narrow window wraps both); the page scrolls
        // beyond. Measured, as the card clips and would let the foot cover
        // the rows.
        let min_height = self.history_table_min_height();
        let probe = |foot: bool| {
            let geometry = self.perf.history.geometry.clone();
            canvas(
                move |bounds, _, _| {
                    let mut geometry = geometry.borrow_mut();
                    if foot {
                        geometry.table_foot = bounds.size.height;
                    } else {
                        geometry.table_head = bounds.size.height;
                    }
                },
                |_, _, _, _| {},
            )
            .absolute()
            .inset_0()
        };
        let foot = foot.relative().child(probe(true));
        let width_probe = {
            let geometry = self.perf.history.geometry.clone();
            let prev_overflow = hlayout.overflows;
            canvas(
                move |bounds, window, cx| {
                    let measured = bounds.size.width;
                    let mut geometry = geometry.borrow_mut();
                    if crate::frontend::state::measurement_changed(
                        geometry.table_width,
                        measured,
                        window.scale_factor(),
                    ) {
                        geometry.table_width = measured;
                        let next_overflow =
                            TableHorizontalLayout::solve(f32::from(measured), columns_width)
                                .overflows;
                        if prev_overflow || next_overflow {
                            cx.notify(region_view);
                        }
                    }
                },
                |_, _, _, _| {},
            )
            .absolute()
            .inset_0()
        };
        let table_area = div()
            .relative()
            .w_full()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .overflow_hidden()
            .flex()
            .flex_col()
            // Keep a fixed rail for sideways scrolling below the rows even when
            // all columns fit, matching the process table so resizing never jumps.
            .pb(px(scrollbar::SIZE))
            .child(width_probe)
            .child(scrollbar::wheel_glide(&base_scroll, &hscroll, region_view))
            .child(head)
            .child(body)
            .when(hlayout.overflows, |d| {
                d.child(
                    scrollbar::scrollbar("history-columns-scrollbar", &hscroll, p.dark)
                        .rail_below(&base_scroll)
                        .view(region_view),
                )
            });
        div()
            .id("history-table-card")
            .size_full()
            .min_h(px(min_height))
            .flex()
            .flex_col()
            .border_1()
            .border_color(p.stroke)
            .rounded(px(8.))
            .bg(p.layer)
            .overflow_hidden()
            .child(
                div()
                    .relative()
                    .child(probe(false))
                    .child(heading)
                    .when_some(notice, |d, notice| d.child(notice)),
            )
            .child(table_area)
            .child(foot)
            .into_any_element()
    }

    /// The search box over the table: it keeps its text while the page is away.
    fn history_search_input(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<InputState> {
        if let Some(input) = self.overlay.inputs.get("historySearch").cloned() {
            return input;
        }
        let input = cx.new(|cx| InputState::new(window, cx));
        self.subscriptions.push(
            cx.subscribe_in(&input, window, |this, _, event, window, cx| {
                if matches!(event, InputEvent::Change) {
                    this.history_table_redraw(window, cx);
                }
            }),
        );
        self.overlay
            .inputs
            .insert("historySearch".into(), input.clone());
        input
    }

    /// Whether the table's search box has the keyboard (the page's keys leave it alone).
    pub(in crate::frontend) fn history_searching(&self, window: &Window, cx: &App) -> bool {
        self.overlay
            .inputs
            .get("historySearch")
            .is_some_and(|input| input.read(cx).focus_handle(cx).is_focused(window))
    }

    /// Current text of the history process table's search box.
    pub(in crate::frontend) fn history_search_query(&self, cx: &App) -> String {
        self.overlay
            .inputs
            .get("historySearch")
            .map(|input| input.read(cx).value().to_string())
            .unwrap_or_default()
    }

    /// Clears the history process table's search box and redraws the table.
    pub(in crate::frontend) fn clear_history_search(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(input) = self.overlay.inputs.get("historySearch").cloned()
            && !input.read(cx).value().is_empty()
        {
            input.update(cx, |state, cx| state.set_value("", window, cx));
        }
        self.history_table_redraw(window, cx);
    }

    /// Focuses the process table's search box (Ctrl+F and `/` on system
    /// history) and selects its existing text.
    pub(in crate::frontend) fn focus_history_search(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let input = self.history_search_input(window, cx);
        Self::focus_search_input(&input, window, cx);
        self.history_table_redraw(window, cx);
    }

    #[allow(clippy::too_many_arguments)]
    fn history_head_cell(
        &self,
        key: &'static str,
        name: String,
        slot: HeaderSlot,
        sort_key: &str,
        descending: bool,
        service: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.nav.palette;
        let active = key == sort_key;
        let arrow = if !active {
            ""
        } else if descending {
            " ↓"
        } else {
            " ↑"
        };
        let column = tables::SortColumn::of(Page::History, key);
        let next = match column {
            Some(_) if active => !descending,
            Some(column) => column.descending_first(),
            None => descending,
        };
        match slot {
            HeaderSlot::Name(width) => name_column_div(width).pl(px(32.)).pr(px(8.)),
            HeaderSlot::Value(width) => div().w(px(width)).flex_shrink_0().px(px(8.)).justify_end(),
        }
        .id(SharedString::from(format!("history-head-{key}")))
        .flex()
        .items_center()
        .gap(px(4.))
        .cursor_pointer()
        .when(active, |d| d.text_color(p.ink))
        .when(service, |d| {
            d.child(icon("ShieldAlertIcon", p.io).size(px(12.)))
        })
        .child(div().truncate().child(format!("{name}{arrow}")))
        .on_click(cx.listener(move |this, _, window, cx| {
            if let Some(key) = column {
                let order = tables::Sort {
                    key,
                    descending: next,
                };
                let (preference, value) = order.preference();
                this.prefs.set(&preference, value);
            }
            this.history_table_redraw(window, cx);
        }))
        .into_any_element()
    }
}

/// A process's trend: a small area, scaled to its own highest value, drawn
/// as an image at the window's density (`charts::sparkline_image`).
fn sparkline(trend: Option<Rc<Vec<Option<f64>>>>, color: Hsla) -> AnyElement {
    let cell = div()
        .w(px(TREND_WIDTH))
        .flex_shrink_0()
        .h(px(ROW))
        .px(px(8.))
        .py(px(6.));
    let Some(trend) = trend.filter(|t| t.iter().any(Option::is_some)) else {
        return cell.into_any_element();
    };
    let top = trend.iter().flatten().copied().fold(0., f64::max).max(1e-9);
    cell.child(
        canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                let scale = window.scale_factor();
                let size = (
                    (f32::from(bounds.size.width) * scale).round() as u32,
                    (f32::from(bounds.size.height) * scale).round() as u32,
                );
                if size.0 == 0 || size.1 == 0 {
                    return;
                }
                if let Some(image) =
                    charts::sparkline_image(&trend, top, size, scale, color, window)
                {
                    let _ = window.paint_image(bounds, bounds, Corners::default(), image, 0, false);
                }
            },
        )
        .size_full(),
    )
    .into_any_element()
}

#[cfg(test)]
mod tests {
    // Named imports keep the glob-imported GPUI `test` macro out of scope.
    use super::super::table_scroll::NAME_MIN_WIDTH;
    use super::{
        MOMENT, Page, RANGE, ROW_PAD_X, TREND_WIDTH, TableHorizontalLayout, local_span, scrollbar,
        tables,
    };
    use time::{Date, Month, PrimitiveDateTime, Time, UtcOffset};

    fn default_columns_width(columns: &[super::Column], has_trend: bool) -> f32 {
        (if has_trend { TREND_WIDTH } else { 0. })
            + columns
                .iter()
                .filter(|c| c.shown)
                .map(|c| c.width)
                .sum::<f32>()
    }

    #[test]
    fn horizontal_layout_stays_flexible_when_all_columns_fit() {
        let moment = default_columns_width(&MOMENT, true);
        let wide = TableHorizontalLayout::solve(1200., moment);
        assert!(!wide.overflows);
        assert_eq!(wide.name_width, None);

        // Exact boundary: inner width == NAME_MIN_WIDTH + columns_width does not overflow.
        let exact = NAME_MIN_WIDTH + moment + ROW_PAD_X * 2. + scrollbar::SIZE;
        let boundary = TableHorizontalLayout::solve(exact, moment);
        assert!(!boundary.overflows);
        assert_eq!(boundary.name_width, None);
    }

    #[test]
    fn horizontal_layout_freezes_name_and_scrolls_when_narrow_or_range_overflows() {
        let moment = default_columns_width(&MOMENT, true);
        let narrow = TableHorizontalLayout::solve(680., moment);
        assert!(narrow.overflows);
        assert_eq!(narrow.name_width, Some(NAME_MIN_WIDTH));

        // Range defaults (without the moment-only trend column) exceed 900 px
        // once the minimum name column width is included.
        let range = default_columns_width(&RANGE, false);
        let medium = TableHorizontalLayout::solve(900., range);
        assert!(medium.overflows);
        assert_eq!(medium.name_width, Some(NAME_MIN_WIDTH));
    }

    #[test]
    fn horizontal_layout_yields_name_width_on_extreme_narrow_viewports_and_handles_zero() {
        let moment = default_columns_width(&MOMENT, true);
        let unmeasured = TableHorizontalLayout::solve(0., moment);
        assert!(!unmeasured.overflows);
        assert_eq!(unmeasured.name_width, None);

        let tiny = TableHorizontalLayout::solve(320., moment);
        assert!(tiny.overflows);
        let name_w = tiny.name_width.expect("frozen name width");
        let inner = 320. - ROW_PAD_X * 2. - scrollbar::SIZE;
        assert!(name_w < NAME_MIN_WIDTH);
        assert!(inner - name_w > 100.);
    }

    #[test]
    fn a_range_across_the_fall_back_hour_tells_its_ends_apart() {
        crate::catalog::register();
        // The night daylight saving time ends at UTC-07:00: 01:30 comes
        // twice, an hour apart, the second time at UTC-08:00.
        let daylight = UtcOffset::from_hms(-7, 0, 0).unwrap();
        let standard = UtcOffset::from_hms(-8, 0, 0).unwrap();
        let day = Date::from_calendar_date(2026, Month::November, 1).unwrap();
        let utc = |hour, minute| {
            PrimitiveDateTime::new(day, Time::from_hms(hour, minute, 0).unwrap()).assume_utc()
        };
        let labels = [daylight, standard].map(crate::regional::offset_label);
        let (from, to) = (
            utc(8, 30).to_offset(daylight),
            utc(9, 30).to_offset(standard),
        );
        // By the clock alone, the two ends read the same.
        assert_eq!((from.hour(), from.minute()), (to.hour(), to.minute()));
        let (range, split) = local_span(from, to, false);
        assert!(split, "{range}");
        // Each end carries its own offset.
        for offset in &labels {
            assert_eq!(
                range.matches(offset.as_str()).count(),
                1,
                "{offset} in {range}"
            );
        }
        // Within one offset, on one day or across two, the clock tells the
        // ends apart and no offset is added.
        for (start, end) in [
            (utc(8, 10), utc(8, 40)),
            (utc(8, 10), utc(8, 40) + time::Duration::DAY),
        ] {
            let (range, split) =
                local_span(start.to_offset(daylight), end.to_offset(daylight), false);
            assert!(!split, "{range}");
            assert!(
                labels.iter().all(|offset| !range.contains(offset.as_str())),
                "{range}"
            );
        }
    }

    #[test]
    fn every_column_header_sorts() {
        for key in std::iter::once("name").chain(MOMENT.iter().chain(&RANGE).map(|c| c.key)) {
            let Some(column) = tables::SortColumn::of(Page::History, key) else {
                panic!("history column {key} does not sort");
            };
            assert_eq!(column.field(), key);
            // Figures open with the highest first, the name from A.
            assert_eq!(column.descending_first(), key != "name");
        }
    }
}
