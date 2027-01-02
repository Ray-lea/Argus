//! The processes of the moment or the range the page describes, grouped by
//! name (a group opens to its four busiest instances and the rest), with the
//! columns chosen for each mode, a search, and a trend over the window that
//! follows the topmost lane's reading. A row's menu lays its curve over the
//! lanes, goes to the live process or copies its name and PIDs.
use super::marks::{MarkHints, mark_elements};
use super::state::{Section, TableMode};
use super::*;
use argus_core::history::{FrameProcess, GpuAdapterUse, HistoryFrame, HistoryTable, TableProcess};
use argus_view_logic::held_order::{keep_listed, keep_places};
use argus_view_logic::name_marks;
use widgets::Tone;
mod trends;
use trends::TrendLines;

/// Points in each process's trend.
pub(super) const TREND_POINTS: usize = 32;
const ROW: f32 = 28.;
const HEADER: f32 = 30.;
const NAME_MIN: f32 = 200.;
const ROW_INSET: f32 = 6.;
/// The trend column, beside the name.
const TREND_WIDTH: f32 = 96.;
/// The groups listed while the table follows the running processes.
const LIVE_GROUPS: usize = 40;

/// The instances an open group lists; the rest share one row.
const OPEN_INSTANCES: usize = 4;

/// The header and every virtual row share this minimum. The vertical
/// scrollbar has its own gutter outside the horizontal viewport.
fn columns_min_width(widths: &[f32], has_trend: bool) -> Pixels {
    let trend = if has_trend { TREND_WIDTH } else { 0. };
    px(ROW_INSET * 2. + NAME_MIN + trend + widths.iter().sum::<f32>())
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

const MOMENT: [Column; 13] = [
    column("cpu", "cpu", Kind::Percent, 64., true, true),
    column("mem", "mem", Kind::Bytes, 84., true, true),
    column("disk", "diskRead", Kind::Rate, 84., true, true),
    column("diskRead", "diskRead", Kind::Rate, 84., false, true),
    column("diskWrite", "diskWrite", Kind::Rate, 84., false, true),
    column("io", "io", Kind::Rate, 80., false, true),
    column("net", "net", Kind::Rate, 84., true, true),
    column("gpu", "gpu", Kind::Percent, 60., true, true),
    column("npu", "npu", Kind::Percent, 64., false, true),
    column("gpuMem", "gpuDedicated", Kind::Bytes, 84., false, true),
    column("power", "power", Kind::Power, 100., true, false),
    column("threads", "", Kind::Count, 64., false, true),
    column("handles", "", Kind::Count, 72., false, true),
];

const RANGE: [Column; 15] = [
    column("cpu", "cpu", Kind::Percent, 82., true, true),
    column("cpuMax", "cpu", Kind::Percent, 82., true, false),
    column("mem", "mem", Kind::Bytes, 86., true, false),
    column("disk", "diskRead", Kind::Total, 94., true, true),
    column("diskRead", "diskRead", Kind::Total, 94., false, true),
    column("diskWrite", "diskWrite", Kind::Total, 94., false, true),
    column("io", "io", Kind::Total, 84., false, true),
    column("net", "net", Kind::Total, 94., true, true),
    column("gpu", "gpu", Kind::Percent, 80., true, true),
    column("npu", "npu", Kind::Percent, 80., false, true),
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
            "npu" => self.npu.and_then(finite),
            "gpuMem" => self.gpu_mem.map(|bytes| bytes as f64),
            "power" => self.power.and_then(finite),
            "threads" => self.threads.map(f64::from),
            "handles" => self.handles.map(f64::from),
            _ => None,
        }
    }

    fn gpu_on(&self, adapter: &str) -> Option<f64> {
        if let Some(id) = adapter.strip_prefix("npu.") {
            return self
                .npu_adapters
                .iter()
                .find(|a| a.adapter == id)
                .map(|v| v.gpu);
        }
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
            "npu" => self.npu.and_then(finite),
            "gpuMem" => self.gpu_mem.map(bytes),
            "power" => self.power.and_then(finite),
            "seen" => Some(self.seen as f64),
            "threads" => self.threads.map(f64::from),
            "handles" => self.handles.map(f64::from),
            _ => None,
        }
    }

    fn gpu_on(&self, adapter: &str) -> Option<f64> {
        if let Some(id) = adapter.strip_prefix("npu.") {
            return self
                .npu_adapters
                .iter()
                .find(|a| a.adapter == id)
                .map(|v| v.gpu);
        }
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
    let value = value_of(process, key)?;
    Some(match (key, seconds) {
        ("disk" | "net", Some(seconds)) => value / seconds.max(1.),
        _ => value,
    })
}

/// A value of the trend or tooltip key as the table shows it.
pub(super) fn format_process(key: &str, value: f64, bits: bool) -> String {
    match key {
        "mem" | "gpuMem" => theme::memory(value),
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

    /// The process itself, whatever its PID is used for later.
    fn instance(self) -> Instance {
        (self.pid(), self.create_time())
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

/// A process by its PID and when it started.
type Instance = (u32, Option<i64>);

/// The order the running processes are listed in, held under the pointer
/// (`Desktop::holds_order`).
#[derive(Clone, Default)]
struct Places {
    /// The groups, by lowercase name.
    groups: Vec<String>,
    /// The instances listed under each open group.
    instances: HashMap<String, Vec<Instance>>,
    /// Holding them lists other rows, or in another order, than sorting anew.
    out_of_order: bool,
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
}

#[derive(Clone)]
struct PreparedCell {
    alpha: f32,
    missing: bool,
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
        icon_source: argus_view_logic::process_icon::Source,
        publisher: Option<SharedString>,
        count_badge: Option<SharedString>,
        single_pid_badge: Option<SharedString>,
        marks: MarkHints,
        single_pid: String,
        pids: Rc<[String]>,
        target: Option<Value>,
        cells: Vec<PreparedCell>,
    },
    Instance {
        group_name: String,
        pid: String,
        pid_label: SharedString,
        target: Option<Value>,
        identity: (u32, Option<i64>),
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

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum NetworkNotice {
    Install,
    Quota,
    Unavailable,
}

fn network_notice(missing: bool, privileged: bool, quota: bool) -> Option<NetworkNotice> {
    missing.then_some(if !privileged {
        NetworkNotice::Install
    } else if quota {
        NetworkNotice::Quota
    } else {
        NetworkNotice::Unavailable
    })
}

impl CachedHistoryTable {
    pub(super) fn retained(&self) -> argus_core::diagnostics::memory::Estimate {
        let mut size = argus_core::diagnostics::memory::Estimate::vector(&self.data.rows);
        if let Some(lines) = &self.lines {
            size.bytes += lines.index_bytes();
        }
        size
    }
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
    /// The order is held (`Places`).
    held: bool,
    snapshot: Option<Arc<argus_core::Snapshot>>,
    answer: Option<Listed>,
    frame: Option<i64>,
    seconds_bits: u64,
    bits: bool,
    byte_unit: crate::frontend::units::ByteUnit,
    language: argus_core::i18n::Revision,
    shown_keys: Vec<&'static str>,
    sort_key: &'static str,
    descending: bool,
    search: String,
    folded: Vec<String>,
    expanded: Vec<String>,
    kinds_version: u64,
    /// The marks shown after the names.
    marks: name_marks::Shown,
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
        self.mode == other.mode
            && self.live == other.live
            && self.held == other.held
            && same_arc
            && same_answer
            && self.frame == other.frame
            && self.seconds_bits == other.seconds_bits
            && self.bits == other.bits
            && self.byte_unit == other.byte_unit
            && self.language == other.language
            && self.shown_keys == other.shown_keys
            && self.sort_key == other.sort_key
            && self.descending == other.descending
            && self.search == other.search
            && self.folded == other.folded
            && self.expanded == other.expanded
            && self.kinds_version == other.kinds_version
            && self.marks == other.marks
    }
}

pub(super) struct CachedHistoryTable {
    key: TableCacheKey,
    data: Rc<PreparedTable>,
    /// Shared, as every redraw keeps them.
    places: Rc<Places>,
    lines: Option<Rc<TrendLines>>,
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
            + HEADER
            + ROW * 3.
            + scrollbar::SIZE
            + f32::from(geometry.table_foot).max(34.)
            + 2.
    }

    /// The groups the table lists, in order, and the PIDs under those open,
    /// for the test controls.
    pub(super) fn history_table_rows(&self) -> (Vec<&str>, Vec<&str>) {
        let cached = self.perf.history.table_cache.iter();
        let (mut groups, mut instances) = (Vec::new(), Vec::new());
        for row in cached.flat_map(|cached| &cached.data.rows) {
            match row {
                PreparedRow::Group { name, .. } => groups.push(name.as_str()),
                PreparedRow::Instance { pid, .. } => instances.push(pid.as_str()),
                PreparedRow::Heading { .. } | PreparedRow::Rest { .. } => {}
            }
        }
        (groups, instances)
    }

    /// Whether the table lists the running processes out of the order it
    /// sorts by, held there (`holds_order`).
    pub(in crate::frontend) fn history_order_held(&self) -> bool {
        let cached = self.perf.history.table_cache.as_ref();
        cached.is_some_and(|cached| cached.places.out_of_order)
    }

    pub(in crate::frontend) fn history_table_redraw(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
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

    /// A live moment table reads the process snapshot and its own trend
    /// answer. A new chart range alone changes neither. A sample or a new
    /// trend must still repaint the rows, even during a range switch.
    pub(super) fn history_live_rows_current(&self) -> bool {
        let Some(cached) = &self.perf.history.table_cache else {
            return false;
        };
        let key = &cached.key;
        key.live
            && matches!((&key.snapshot, &self.snapshot), (Some(old), Some(now)) if Arc::ptr_eq(old, now))
            && (!self.history_trend_shown()
                || match (&cached.lines, &self.perf.history.trends) {
                    (Some(old), Some((_, now))) => old.matches(now),
                    (None, None) => true,
                    _ => false,
                })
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
        let offer_npu = self.history_has_npu() || shown_keys.contains(&"npu");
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
            "npu" => p.npu,
            _ => p.cpu,
        };
        let has_trend = self.history_trend_shown();
        let moment_trends = (mode == TableMode::Moment)
            .then(|| {
                self.perf
                    .history
                    .trends
                    .as_ref()
                    .map(|(_, table)| table)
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
        let query = argus_view_logic::search_filter::StructuredQuery::parse(
            argus_view_logic::search_filter::SearchScope::History,
            &search,
        );
        let searching = !query.is_empty();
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
            held: live && self.holds_order(),
            snapshot: self.snapshot.clone(),
            answer: answer.clone(),
            frame,
            seconds_bits: seconds.to_bits(),
            bits,
            byte_unit: crate::frontend::units::ByteUnit::current(),
            language: argus_core::i18n::revision(),
            shown_keys: shown_keys.clone(),
            sort_key,
            descending,
            search: search.clone(),
            folded: folded_vec,
            expanded: expanded_vec,
            kinds_version: self.perf.history.kinds.version,
            marks: name_marks::Shown::load(&self.prefs),
        };
        let (prepared, places) = if let Some(cached) = self
            .perf
            .history
            .table_cache
            .as_ref()
            .filter(|c| c.key == cache_key)
        {
            (cached.data.clone(), cached.places.clone())
        } else {
            // The places to hold: those of the last draw, unless it listed
            // something else or in another order.
            let held = self
                .perf
                .history
                .table_cache
                .as_ref()
                .filter(|cached| {
                    cache_key.held
                        && cached.key.live
                        && cached.key.sort_key == sort_key
                        && cached.key.descending == descending
                        && cached.key.search == search
                })
                .map(|cached| cached.places.clone());
            let held_groups = held.as_ref().map_or(&[][..], |held| &held.groups);
            let mut places = Places::default();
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
            let net_missing = self.snapshot.as_ref().is_some_and(|s| !s.process_network)
                && !processes.iter().any(|p| p.value("net").unwrap_or(0.) > 0.);
            let aggregate = |instances: &[ProcRef<'_>]| -> Vec<Option<f64>> {
                shown
                    .iter()
                    .map(|column| {
                        if live && column.key == "npu" {
                            use argus_view_logic::gpu_usage::{GpuUsage, aggregate};
                            let mut loads = instances
                                .iter()
                                .filter_map(|p| match p {
                                    ProcRef::Live(process) => GpuUsage::of_npu(process, None),
                                    ProcRef::Recorded(_) => None,
                                })
                                .peekable();
                            return loads.peek().is_some().then(|| aggregate(loads).gpu);
                        }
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
                if searching
                    && !query.matches(|clause, _| match clause {
                        argus_view_logic::search_filter::Clause::Field {
                            field: "name",
                            value,
                        }
                        | argus_view_logic::search_filter::Clause::Text(value) => {
                            argus_view_logic::search_fold::contains(raw_name, value)
                        }
                        _ => false,
                    })
                {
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
                    });
                }
            }
            for group in &mut groups {
                group.values = aggregate(&group.instances);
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
                // Those listed stay listed: others only take the places of
                // processes that exited.
                places.out_of_order |=
                    keep_listed(&mut groups, LIVE_GROUPS, held_groups, |group| {
                        group.name_lower.clone()
                    });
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
            // Each group in its place among those listed beside it.
            let mut place = |members: &mut [usize]| {
                let name = |index: &usize| groups[*index].name_lower.clone();
                places.out_of_order |= keep_places(members, held_groups, name);
                if live {
                    places.groups.extend(members.iter().map(name));
                }
            };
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
                    let mut members = (0..groups.len())
                        .filter(|i| section_of(&groups[*i]) == section)
                        .collect::<Vec<_>>();
                    if members.is_empty() {
                        continue;
                    }
                    place(&mut members);
                    let open = searching || !self.perf.history.folded.contains(section.key());
                    entries.push(Entry::Heading(section, members.clone(), open));
                    if open {
                        entries.extend(members.into_iter().map(Entry::Row));
                    }
                }
            } else {
                let mut members = (0..groups.len()).collect::<Vec<_>>();
                place(&mut members);
                entries.extend(members.into_iter().map(Entry::Row));
            }
            let missing_label: SharedString = label("format.missing").into();
            let format = |column: &Column, value: Option<f64>| -> SharedString {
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
                    Kind::Duration => units::duration_label(v as i64).into(),
                }
            };
            let heat = |column: &Column, value: Option<f64>| -> f32 {
                let Some(v) = value else { return 0. };
                if column.heat.is_empty() {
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
                    .map(|(column, &value)| {
                        let value = value.filter(|_| column.key != "net" || !net_missing);
                        PreparedCell {
                            alpha: if with_heat { heat(column, value) } else { 0. },
                            missing: value.is_none(),
                            text: format(column, value),
                        }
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
                        let icon_source = if live {
                            argus_view_logic::process_icon::Source::shared(
                                group.instances.iter().filter_map(|p| match p {
                                    ProcRef::Live(p) => Some(*p),
                                    ProcRef::Recorded(_) => None,
                                }),
                            )
                        } else {
                            icon_process
                                .map(argus_view_logic::process_icon::Source::file)
                                .unwrap_or_default()
                        };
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
                        // The instances running now, or the name as last seen.
                        let marks = if live {
                            let running = group.instances.iter().filter_map(|p| match p {
                                ProcRef::Live(p) => Some(&**p),
                                ProcRef::Recorded(_) => None,
                            });
                            MarkHints::live(running, cache_key.marks)
                        } else {
                            MarkHints::last_seen(
                                self.perf.history.kinds.marked(&group.name),
                                cache_key.marks,
                            )
                        };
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
                            icon_source,
                            publisher,
                            count_badge,
                            single_pid_badge,
                            marks,
                            single_pid,
                            pids,
                            target,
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
                            if let Some(held) = held
                                .as_ref()
                                .and_then(|held| held.instances.get(&group.name_lower))
                            {
                                places.out_of_order |=
                                    keep_places(&mut instances, held, |process| process.instance());
                            }
                            let rest = instances.split_off(instances.len().min(OPEN_INSTANCES));
                            if live {
                                places.instances.insert(
                                    group.name_lower.clone(),
                                    instances.iter().map(|p| p.instance()).collect(),
                                );
                            }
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
                                    identity: (process.pid(), process.create_time()),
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
            (
                Rc::new(PreparedTable { net_missing, rows }),
                Rc::new(places),
            )
        };
        // Only the trend column changes when a live snapshot is shown over
        // another time range. Keep sorting and formatted rows independent.
        let lines = if has_trend {
            let source = match &answer {
                Some(Listed::Range(table)) => Some(table.clone()),
                _ => moment_trends,
            };
            source.map(|table| {
                self.perf
                    .history
                    .table_cache
                    .as_ref()
                    .and_then(|cache| cache.lines.as_ref())
                    .filter(|lines| lines.matches(&table))
                    .cloned()
                    .unwrap_or_else(|| Rc::new(TrendLines::new(table)))
            })
        } else {
            None
        };
        let was_held = self.history_order_held();
        self.perf.history.table_cache = Some(CachedHistoryTable {
            key: cache_key,
            data: prepared.clone(),
            places,
            lines: lines.clone(),
        });
        if self.history_order_held() != was_held {
            // The status bar says so too, and was drawn before the table.
            let desktop = cx.entity_id();
            window.defer(cx, move |window, _| window.request_view_redraw(desktop));
        }
        // Privilege can change while the prepared rows are still cached.
        // Only an elevated host retries its own ETW quota failures.
        let notice_kind = network_notice(
            prepared.net_missing,
            self.privileged(),
            self.held.info.elevated
                && self
                    .snapshot
                    .as_ref()
                    .is_some_and(|s| columns::Sources::of(s).network_slots_full),
        );
        let needs_service = notice_kind == Some(NetworkNotice::Install);
        let net_shown = shown.iter().any(|c| c.key == "net");
        let column_name = |key: &str| label(&format!("history.column.{mode_key}.{key}"));
        // Each column as wide as set, or as its heading with the sort arrow
        // (or the pause mark in its place) and padding where that is wider: a
        // heading in a longer language is not cut short, and the column keeps
        // its width as the order changes.
        let widths: Rc<[f32]> = shown
            .iter()
            .map(|column| {
                let name = column_name(column.key);
                let text =
                    |text: &str| f32::from(theme::text_width(text, theme::font(12.), window, cx));
                let heading = text(&format!("{name} ↓")).max(text(&name) + 4. + 12.);
                let mark = if column.key == "net" && needs_service {
                    12. + 4.
                } else {
                    0.
                };
                column.width.max((heading + 16. + mark).ceil())
            })
            .collect();
        let min_width = columns_min_width(&widths, has_trend);
        // The head: name, the trend, the shown columns.
        let mut head = div()
            .flex()
            .flex_shrink_0()
            .min_w(min_width)
            .h(px(HEADER))
            .items_center()
            .px(px(ROW_INSET))
            .border_b_1()
            .border_color(p.stroke)
            .text_size(theme::font(12.))
            .text_color(p.muted)
            .child(self.history_head_cell(
                "name",
                label("common.name"),
                None,
                sort_key,
                descending,
                false,
                cx,
            ));
        if has_trend {
            head = head.child(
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
        for (column, width) in shown.iter().zip(widths.iter()) {
            head = head.child(self.history_head_cell(
                column.key,
                column_name(column.key),
                Some(*width),
                sort_key,
                descending,
                column.key == "net" && needs_service,
                cx,
            ));
        }
        let list_scroll = self.perf.history.table_scroll.clone();
        let base_scroll = list_scroll.0.borrow().base_handle.clone();
        let has_rows = !prepared.rows.is_empty();
        let focus = self
            .perf
            .history
            .table_focus
            .get_or_insert_with(|| cx.focus_handle())
            .clone();
        let list_name = self.history_table_title();
        let list = has_rows.then(|| {
            let desktop = cx.entity().downgrade();
            let curve = self.perf.history.curve.clone();
            let selected_row = self.perf.history.selected.clone();
            let table_data = prepared.clone();
            let count = table_data.rows.len();
            uniform_list(
                "history-processes-list",
                count,
                move |visible: std::ops::Range<usize>, window: &mut Window, cx: &mut App| {
                    let render_cell = |c: &PreparedCell, width: f32| {
                        div()
                            .h_full()
                            .w(px(width))
                            .flex_shrink_0()
                            .px(px(8.))
                            .flex()
                            .items_center()
                            .justify_end()
                            .when(c.alpha > 0., |d| d.bg(p.heat.opacity(c.alpha)))
                            .when(c.missing, |d| d.text_color(p.faint))
                            .child(div().min_w_0().truncate().child(c.text.clone()))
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
                            .h(px(ROW))
                            .flex()
                            .items_center()
                            .px(px(ROW_INSET));
                        // Each row is an item of the list, where assistive
                        // technology reads its place.
                        let item = |row: Stateful<Div>, name: SharedString| {
                            row.role(Role::ListItem)
                                .aria_label(name)
                                .aria_position_in_set(index + 1)
                                .aria_size_of_set(count)
                        };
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
                                let mut line = row
                                    .id(SharedString::from(format!("history-section-{key}")))
                                    .map(|row| {
                                        item(row, label(&format!("processes.section.{key}")).into())
                                    })
                                    .aria_expanded(*open)
                                    .bg(tone.opacity(tables::HEADING_TINT))
                                    .when(*open, |d| d.text_color(p.muted))
                                    .when(!searching, |d| d.cursor_pointer())
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w(px(NAME_MIN))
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
                                    );
                                if has_trend {
                                    line = line.child(div().w(px(TREND_WIDTH)).flex_shrink_0());
                                }
                                for (c, width) in cells.iter().zip(widths.iter()) {
                                    line = line.child(render_cell(c, *width));
                                }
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
                                icon_source,
                                publisher,
                                count_badge,
                                single_pid_badge,
                                marks,
                                pids,
                                target,
                                cells,
                                ..
                            } => {
                                let selected = selected_row.as_deref() == Some(name.as_str());
                                let (image, glyph) = desktop
                                    .upgrade()
                                    .map(|d| {
                                        let app = d.read(cx);
                                        let picture = app.source_picture(
                                            icon_source,
                                            16. * window.scale_factor(),
                                            *expandable,
                                        );
                                        (
                                            picture.id.and_then(|id| app.process_image(id)),
                                            picture.glyph,
                                        )
                                    })
                                    .unwrap_or_default();
                                let icon_el = image.map_or_else(
                                    || {
                                        icon(glyph.unwrap_or("AppIcon"), p.muted)
                                            .size(px(16.))
                                            .flex_shrink_0()
                                            .into_any_element()
                                    },
                                    |image| {
                                        img(image).size(px(16.)).flex_shrink_0().into_any_element()
                                    },
                                );
                                let expand_owner = desktop.clone();
                                let toggle_key = name.clone();
                                // Selected: the accent's tint and the selection
                                // mark, the row that assistive technology
                                // follows while the table holds the focus.
                                let mut line = row
                                    .id(SharedString::from(format!("history-row-{name}")))
                                    .map(|row| item(row, name.clone().into()))
                                    .relative()
                                    .aria_selected(selected)
                                    .when(*expandable, |d| d.aria_expanded(*expanded))
                                    .when(selected, |d| {
                                        d.bg(p.accent.opacity(theme::SELECTED_TINT))
                                            .aria_active_descendant()
                                            .child(widgets::selection_mark(p.accent))
                                    })
                                    .when(!selected, |d| d.hover(move |s| s.bg(p.hover)))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w(px(NAME_MIN))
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
                                                        .text_color(p.muted)
                                                        .child(badge),
                                                )
                                            })
                                            .when_some(single_pid_badge.clone(), |d, badge| {
                                                d.child(
                                                    div()
                                                        .flex_shrink_0()
                                                        .text_size(theme::font(11.))
                                                        .text_color(p.muted)
                                                        .child(badge),
                                                )
                                            })
                                            .when_some(publisher.clone(), |d, publisher| {
                                                d.child(
                                                    div()
                                                        .min_w_0()
                                                        .truncate()
                                                        .text_size(theme::font(11.))
                                                        .text_color(p.muted)
                                                        .child(publisher),
                                                )
                                            })
                                            .children(mark_elements(marks, name, p)),
                                    );
                                if has_trend {
                                    let trend = lines.as_ref().and_then(|lines| lines.group(name));
                                    line = line.child(sparkline(trend, trend_color));
                                }
                                for (c, width) in cells.iter().zip(widths.iter()) {
                                    line = line.child(render_cell(c, *width));
                                }
                                let menu =
                                    build_row_menu(curve.as_deref(), name, pids, target.clone());
                                let select_key = name.clone();
                                let click_owner = desktop.clone();
                                let menu_owner = desktop.clone();
                                out.push(
                                    line.on_click(move |event: &ClickEvent, window, cx| {
                                        let _ = click_owner.update(cx, |this, cx| {
                                            let open = event.click_count() >= 2;
                                            let selection = &mut this.perf.history.selected;
                                            let same = selection.as_ref() == Some(&select_key);
                                            *selection =
                                                (open || !same).then(|| select_key.clone());
                                            if open {
                                                this.history_open_group(&select_key, window, cx);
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
                                identity,
                                cells,
                            } => {
                                let mut line = row
                                    .id(SharedString::from(format!(
                                        "history-instance-{group_name}-{pid}"
                                    )))
                                    .map(|row| {
                                        item(row, format!("{group_name}, {pid_label}").into())
                                    })
                                    .text_color(p.muted)
                                    .hover(move |s| s.bg(p.hover))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w(px(NAME_MIN))
                                            .pl(px(56.))
                                            .pr(px(8.))
                                            .truncate()
                                            .child(pid_label.clone()),
                                    );
                                if has_trend {
                                    let trend = lines
                                        .as_ref()
                                        .and_then(|lines| lines.instance(group_name, *identity));
                                    line = line.child(sparkline(trend, trend_color));
                                }
                                for (c, width) in cells.iter().zip(widths.iter()) {
                                    line = line.child(render_cell(c, *width));
                                }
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
                                let mut line = row
                                    .id(("history-rest", index))
                                    .map(|row| item(row, label.clone()))
                                    .text_color(p.faint)
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w(px(NAME_MIN))
                                            .pl(px(56.))
                                            .pr(px(8.))
                                            .truncate()
                                            .child(label.clone()),
                                    );
                                if has_trend {
                                    line = line.child(div().w(px(TREND_WIDTH)).flex_shrink_0());
                                }
                                for (c, width) in cells.iter().zip(widths.iter()) {
                                    line = line.child(render_cell(c, *width));
                                }
                                out.push(line.into_any_element());
                            }
                        }
                    }
                    out
                },
            )
            .flex_1()
            .min_h_0()
            .min_w(min_width)
            .with_sizing_behavior(ListSizingBehavior::Auto)
            .track_scroll(&list_scroll)
        });
        // A single scroller moves the header and list together, including
        // during isolated glides. Leave vertical scrolling to the virtual list.
        let column_scroll = window
            .use_keyed_state("history-processes-columns", cx, |_, _| {
                let handle = ScrollHandle::new();
                handle.isolate_glides();
                handle
            })
            .read(cx)
            .clone();
        let view = window.current_view();
        let table = div()
            .id("history-processes")
            .relative()
            // A key press (Esc closing a menu, the arrows) ends no hover here:
            // the pointer is still on the list, and its rows stay held.
            .hover_listener_mode(HoverListenerMode::InputModalityIndependent)
            .on_hover(cx.listener(|this, hovered, window, cx| {
                if *hovered {
                    this.table_chrome.pointer_in_table = true;
                } else if this.overlay.popup.is_none() && this.overlay.modal.is_none() {
                    // Under a menu or dialog the pointer has not left the
                    // list; `leave_watch` follows it from there.
                    this.pointer_left_table(window, cx);
                }
            }))
            .flex_1()
            .min_h_0()
            .pr(px(scrollbar::SIZE))
            .pb(px(scrollbar::SIZE))
            .child(scrollbar::wheel_glide(None, &column_scroll, view))
            // Capture horizontal trackpad gestures before the vertical list
            // can interpret them as vertical scrolling.
            .child(gpui_kit::base::ScrollableMask::new(
                gpui_kit::Axis::Horizontal,
                &column_scroll,
            ))
            .child(
                div()
                    .id("history-processes-viewport")
                    .size_full()
                    .overflow_x_scroll()
                    .restrict_scroll_to_axis()
                    .track_scroll(&column_scroll)
                    .flex()
                    .flex_col()
                    .child(head)
                    .children(list.map(|list| {
                        // The rows as a list that takes the keyboard focus
                        // when clicked or when Up and Down move the selection.
                        div()
                            .id("history-processes-rows")
                            .role(Role::List)
                            .aria_label(list_name)
                            .track_focus(&focus)
                            .flex_1()
                            .min_h_0()
                            .min_w(min_width)
                            .flex()
                            .flex_col()
                            .child(list)
                    })),
            )
            .when(has_rows, |d| {
                d.child(
                    scrollbar::scrollbar("history-processes-scrollbar", &base_scroll, p.dark)
                        .at_frame_edge()
                        .view(view),
                )
            })
            .when(!has_rows, |d| {
                // Keep the message in view even when the header is scrolled.
                d.child(
                    div()
                        .absolute()
                        .top(px(HEADER))
                        .left_0()
                        .right(px(scrollbar::SIZE))
                        .p_4()
                        .text_color(p.faint)
                        .child(label(if no_answer {
                            "history.table.loading"
                        } else if mode == TableMode::Range {
                            "history.table.emptyRange"
                        } else {
                            "history.noRecordAt"
                        })),
                )
            })
            .child(scrollbar::table_columns(&column_scroll, p.dark, view))
            .child(self.leave_watch(cx));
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
        chooser_items.extend(
            columns(mode)
                .iter()
                .filter(|col| col.key != "npu" || offer_npu)
                .map(|column| {
                    let mut item = MenuItem::new(
                        column_name(column.key),
                        FrontendAction::History(Command::Column(column.key)),
                    )
                    .checked(shown_keys.contains(&column.key))
                    .stay();
                    if column.key == "net" && needs_service {
                        item = item.detail(label("history.menu.needsService"));
                    }
                    item
                }),
        );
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
        let notice = notice_kind.filter(|_| net_shown).map(|kind| {
            let (symbol, message) = match kind {
                NetworkNotice::Install => ("ShieldAlertIcon", "history.table.netService"),
                NetworkNotice::Quota => ("InfoIcon", "processes.columns.networkSlotsFull"),
                NetworkNotice::Unavailable => {
                    ("InfoIcon", "components.taskbar.detail.networkUnavailable")
                }
            };
            div()
                .flex()
                .when(needs_service, |d| d.flex_wrap())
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
                .child(icon(symbol, p.io).size(px(14.)).flex_shrink_0())
                .child(div().min_w_0().whitespace_normal().child(label(message)))
                .children(needs_service.then(|| {
                    div()
                        .id("history-net-service")
                        .relative()
                        .text_color(p.accent)
                        .cursor_pointer()
                        .child(label("history.unrecorded.install"))
                        .child(layout::anchor_probe(
                            "history-net-service",
                            self.nav.anchors.clone(),
                        ))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.locate_setting("privilege", "privilegedService", window, cx);
                            cx.notify();
                        }))
                }))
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
                            .relative()
                            .text_color(p.accent)
                            .cursor_pointer()
                            .child(link.to_owned())
                            .child(layout::anchor_probe(
                                "history-open-settings",
                                self.nav.anchors.clone(),
                            ))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.history_command(Command::Settings, window, cx)
                            })),
                    )
                    .child(after.to_owned())
                    .into_any_element()
            } else {
                // How readings are kept, for whoever asks.
                div()
                    .id("history-note")
                    .relative()
                    .size(px(18.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(icon("InfoIcon", p.muted).size(px(14.)))
                    .child(layout::anchor_probe(
                        "history-note",
                        self.nav.anchors.clone(),
                    ))
                    .tooltip(|window, cx| widgets::tooltip(label("history.note"), window, cx))
                    .into_any_element()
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
            .child(table)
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

    /// Up and Down on the page: the selection moves to the process row above
    /// or below, passing over headings and a group's own processes (from the
    /// first when none is selected), stays in view, and the table takes the
    /// keyboard focus so that assistive technology follows the selection.
    /// False while no process rows are listed.
    pub(super) fn history_table_step(
        &mut self,
        direction: isize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !matches!(self.perf.history.source, super::state::Source::System) {
            return false;
        }
        let Some(table) = self
            .perf
            .history
            .table_cache
            .as_ref()
            .map(|c| c.data.clone())
        else {
            return false;
        };
        let groups: Vec<(usize, &str)> = table
            .rows
            .iter()
            .enumerate()
            .filter_map(|(index, row)| match row {
                PreparedRow::Group { name, .. } => Some((index, name.as_str())),
                _ => None,
            })
            .collect();
        let Some(last) = groups.len().checked_sub(1) else {
            return false;
        };
        let at = self
            .perf
            .history
            .selected
            .as_deref()
            .and_then(|selected| groups.iter().position(|(_, name)| *name == selected));
        let next = at.map_or(0, |at| at.saturating_add_signed(direction).min(last));
        let (index, name) = groups[next];
        self.perf.history.selected = Some(name.to_owned());
        self.perf
            .history
            .table_scroll
            .scroll_to_item(index, ScrollStrategy::Nearest);
        if let Some(focus) = &self.perf.history.table_focus {
            window.focus(focus, cx);
        }
        self.history_table_redraw(window, cx);
        true
    }

    /// Enter on the page: what a double-click on the selected process row
    /// does (`history_open_group`). False without a selected row in the table.
    pub(super) fn history_table_enter(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(name) = self.perf.history.selected.clone() else {
            return false;
        };
        if !matches!(self.perf.history.source, super::state::Source::System)
            || !self.history_open_group(&name, window, cx)
        {
            return false;
        }
        self.history_table_redraw(window, cx);
        true
    }

    /// A double-click or Enter on a process row: a group opens or closes, a
    /// single process still running is shown on the Processes page, and one
    /// that has exited says so. False when the table does not list `name`.
    pub(super) fn history_open_group(
        &mut self,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(table) = self
            .perf
            .history
            .table_cache
            .as_ref()
            .map(|c| c.data.clone())
        else {
            return false;
        };
        let Some((expandable, target, single_pid)) = table.rows.iter().find_map(|row| match row {
            PreparedRow::Group {
                name: listed,
                expandable,
                target,
                single_pid,
                ..
            } if listed == name => Some((*expandable, target.clone(), single_pid.clone())),
            _ => None,
        }) else {
            return false;
        };
        if expandable {
            if !self.perf.history.expanded.remove(name) {
                self.perf.history.expanded.insert(name.to_owned());
            }
        } else if let Some(target) = target {
            self.act(FrontendAction::RevealProcess(target), window, cx);
        } else {
            let exited = tr!(
                "history.instanceUnavailable",
                name = name.to_owned(),
                pid = single_pid
            );
            self.notify_toast(widgets::ToastKind::Info, exited);
        }
        true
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
        width: Option<f32>,
        sort_key: &str,
        descending: bool,
        service: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.nav.palette;
        let active = key == sort_key;
        // Rows held out of this order: `order_held_mark` takes the arrow's place.
        let held = active && self.history_order_held();
        let arrow = if !active || held {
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
        div()
            .id(SharedString::from(format!("history-head-{key}")))
            .px(px(8.))
            .flex()
            .items_center()
            .gap(px(4.))
            .cursor_pointer()
            .when_some(width, |d, w| d.w(px(w)).flex_shrink_0().justify_end())
            .when(width.is_none(), |d| {
                d.flex_1().min_w(px(NAME_MIN)).pl(px(32.))
            })
            .when(active, |d| d.text_color(p.ink))
            .when(service, |d| {
                d.child(icon("ShieldAlertIcon", p.io).size(px(12.)))
            })
            .child(div().truncate().child(format!("{name}{arrow}")))
            .when(held, |d| d.child(tables::order_held_mark(p.accent)))
            .on_click(cx.listener(move |this, _, window, cx| {
                if let Some(key) = column {
                    let order = tables::Sort {
                        key,
                        descending: next,
                    };
                    let (preference, value) = order.preference();
                    let id = value["id"].as_str().unwrap_or_default().to_owned();
                    this.prefs.set(&preference, value);
                    this.history_keep_order(&id, next);
                }
                this.history_table_redraw(window, cx);
            }))
            .into_any_element()
    }
}

/// A process's trend: a small area, scaled to its own highest value, drawn
/// as an image at the window's density (`charts::sparkline_image`).
fn sparkline(trend: Option<Vec<Option<f64>>>, color: Hsla) -> AnyElement {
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
    use super::{
        FrameProcess, MOMENT, Page, RANGE, TableProcess, columns_min_width, local_span,
        process_value, px, tables,
    };
    use time::{Date, Month, PrimitiveDateTime, Time, UtcOffset};

    #[test]
    fn missing_network_data_does_not_override_an_existing_privilege() {
        use super::{NetworkNotice::*, network_notice};
        for quota in [false, true] {
            assert_eq!(network_notice(false, true, quota), None);
            assert_eq!(network_notice(false, false, quota), None);
            assert_eq!(network_notice(true, false, quota), Some(Install));
        }
        assert_eq!(network_notice(true, true, false), Some(Unavailable));
        assert_eq!(network_notice(true, true, true), Some(Quota));
    }

    #[test]
    fn tooltip_values_never_substitute_cpu_for_a_missing_metric() {
        let frame = FrameProcess {
            cpu: 12.,
            mem: 4096,
            ..Default::default()
        };
        assert_eq!(process_value(&frame, "memCompressed", None), None);
        assert_eq!(process_value(&frame, "mem", None), Some(4096.));
        let row = TableProcess {
            cpu: 24.,
            disk: Some(6000),
            ..Default::default()
        };
        assert_eq!(process_value(&row, "cpuTemp", Some(60.)), None);
        assert_eq!(process_value(&row, "disk", Some(60.)), Some(100.));
    }

    #[test]
    fn scrolling_to_the_end_reveals_the_last_column_with_or_without_a_trend() {
        let viewport = px(560.);
        // The measured widths include a heading wider than its default.
        let widths = [64., 84., 84., 84., 60., 134.];
        for (trend, before_last) in [(false, 582.), (true, 678.)] {
            let scroll = columns_min_width(&widths, trend) - viewport;
            assert_eq!(px(before_last + 134.) - scroll, viewport - px(6.));
        }
        assert!(columns_min_width(&[64., 84.], true) < viewport);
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
