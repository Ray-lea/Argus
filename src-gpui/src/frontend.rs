//! Native views share the existing sampling and application services.
mod appearance;
mod assets;
mod backend;
mod caption;
mod charts;
mod collation;
mod columns;
mod command_backend;
mod diagnostic_summary;
mod dialogs;
mod flip;
mod gpu_usage;
mod hundred;
mod icon_motion;
mod inline;
mod layout;
mod leaks;
mod list_copy;
mod lists;
mod menus;
mod model;
mod monitors;
mod motion;
mod pages;
mod picks;
mod plain;
mod portable;
mod prefs;
mod process_icons;
mod recorder;
mod regions;
mod release_notes;
mod reorder;
mod scrollbar;
mod shift;
mod star;
mod tables;
mod test_control;
mod theme;
mod tips;
mod tray;
mod type_search;
mod units;
mod users;
mod visibility;
mod welcome;
mod widgets;
use crate::{Options, native_runtime::Host};
use argus_core::tr;
use gpui_kit::base::Button;
use gpui_kit::component::{
    ThemeMode, TitleBar,
    input::{Input, InputEvent, InputState},
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use model::{Row, boolean, number, text, values};
use prefs::PrefsFileExt as _;
use serde_json::{Value, json};
use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};
use theme::{Palette, icon, label};
use units::ByteUnitExt as _;
/// The preference for SMART raw values in hexadecimal (default decimal).
const DISK_RAW_HEX: &str = "diskRawHex";
/// Minutes hidden before the window gives its memory back; 0 for never.
const RELEASE_HIDDEN_MINUTES: [u64; 4] = [0, 1, 10, 30];
const DEFAULT_RELEASE_HIDDEN_MINUTES: u64 = 10;
const PAGES: [(&str, &str); 9] = [
    ("processes", "ProcessesIcon"),
    ("performance", "PulseIcon"),
    ("services", "ServicesIcon"),
    ("startup", "PowerIcon"),
    ("network", "GlobeIcon"),
    ("history", "HistoryIcon"),
    ("components", "ComponentsIcon"),
    ("settings", "SettingsIcon"),
    ("about", "InfoIcon"),
];
/// The pages a start can open on (the `startPage` preference): all but
/// Components, Settings and About.
fn start_pages() -> impl Iterator<Item = &'static (&'static str, &'static str)> {
    PAGES
        .iter()
        .filter(|(page, _)| !matches!(*page, "components" | "settings" | "about"))
}
/// The page after `page` in the navigation's order (Ctrl+Tab), or before it
/// with `back` (Ctrl+Shift+Tab), going round at either end.
fn cycle_page(page: &str, back: bool) -> &'static str {
    let at = PAGES
        .iter()
        .position(|(name, _)| *name == page)
        .unwrap_or(0);
    let step = if back { PAGES.len() - 1 } else { 1 };
    PAGES[(at + step) % PAGES.len()].0
}
/// The page a start opens on: the saved `startPage` when it names one of
/// `start_pages`, the process page otherwise.
fn start_page(saved: &Value) -> &'static str {
    saved
        .as_str()
        .and_then(|saved| start_pages().find(|(page, _)| *page == saved))
        .map_or(PAGES[0].0, |(page, _)| page)
}
/// Only a subsequent return from the tray can override the current page.
/// The first show keeps startup's choice, including an update's saved page.
fn tray_page(
    mode: &str,
    saved: &Value,
    restored: &crate::native_runtime::RestoredInfo,
) -> Option<&'static str> {
    (mode == "default" && restored.from == "tray" && restored.first_show == Some(false))
        .then(|| start_page(saved))
}
#[derive(Clone)]
enum Action {
    Sort(String),
    Page(String),
    View(String),
    /// How the connection list shows ("list" or "apps").
    ConnectionView(String),
    Select(String),
    /// Process rows picked with Ctrl or Shift, or all of them (`picks`).
    Pick(picks::Pick),
    Fold(String),
    TreeExpand(String, bool),
    TreeExpandAll(bool),
    /// The details pane's next mode, or the one given.
    Details(Option<DetailsMode>),
    Pause,
    Interval(u64),
    Device(String),
    CpuMode(String),
    Invoke(crate::app_command::UiCommand),
    Dialog(String, Value),
    Popup(Vec<MenuItem>),
    Preference(String, Value),
    /// Text to copy and the locale key naming it in the confirmation.
    Copy(String, &'static str),
    /// Text to copy and its name in the confirmation.
    CopyAs(String, String),
    /// The details of the process row with this key, as text (`details_text`).
    CopyDetails(String),
    /// The process rows picked together, a line each: their names, or with
    /// true their details (`picks`), taken when it is chosen.
    CopyPicked(bool),
    /// A process dialog for what is selected: the rows picked together, else
    /// the selected row (`open_selected_action`).
    SelectedDialog(&'static str),
    ExportTableCsv,
    /// A command of the history page.
    History(pages::history::Command),
    CloseOverlay,
    Confirm,
}
/// When the process page shows its details pane.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DetailsMode {
    /// Always, with this computer's parts while no row is selected.
    Open,
    /// While a row is selected: it slides in on a click and out once the
    /// selection is cleared.
    Auto,
    Closed,
}
impl DetailsMode {
    /// The saved choice.
    fn parse(value: &Value) -> Self {
        match value {
            Value::String(mode) if mode == "auto" => Self::Auto,
            Value::String(mode) if mode == "closed" => Self::Closed,
            _ => Self::Open,
        }
    }
    fn key(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Auto => "auto",
            Self::Closed => "closed",
        }
    }
    /// The button's next choice: always, when selected, never.
    fn next(self) -> Self {
        match self {
            Self::Open => Self::Auto,
            Self::Auto => Self::Closed,
            Self::Closed => Self::Open,
        }
    }
}
#[derive(Clone)]
struct MenuItem {
    label: String,
    action: Action,
    disabled: bool,
    checked: bool,
    icon: Option<&'static str>,
    danger: bool,
    hint: Option<&'static str>,
    /// A quiet figure at the end of the row, such as "4/13".
    detail: Option<String>,
    /// A check that toggles in place: the menu stays open for the next one.
    stay: bool,
    separator: bool,
    children: Vec<MenuItem>,
}
impl MenuItem {
    fn new(label: impl Into<String>, action: Action) -> Self {
        Self {
            label: label.into(),
            action,
            disabled: false,
            checked: false,
            icon: None,
            danger: false,
            hint: None,
            detail: None,
            stay: false,
            separator: false,
            children: Vec::new(),
        }
    }
    fn checked(mut self, checked: bool) -> Self {
        self.checked = checked;
        self
    }
    fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}
struct Pending {
    command: crate::app_command::PendingCommand,
    cache: Option<String>,
    meta: crate::app_command::RequestMeta,
}
/// A disk's details page as it was opened: each opening reads once.
#[derive(Clone, Copy)]
struct DiskDetailsOpen {
    /// The disk's PhysicalDrive number.
    disk: u64,
    /// `page_epoch` at the time: leaving the performance page and coming
    /// back opens it anew.
    epoch: u64,
    /// When its read was last asked for: on opening, or by the user.
    asked: Instant,
    /// The read on opening was withheld (`disk_reads::held`): the page says
    /// why and offers the read instead.
    held: bool,
}
type TablePair = (
    Entity<gpui_kit::component::table::TableState<tables::NativeTable>>,
    Entity<tables::TableFrame>,
);
#[derive(Default)]
struct WorkCounters {
    serialize_us: u64,
    timeline_us: u64,
    rows_us: u64,
    rows_max_us: u64,
    row_builds: u64,
    background_group_us: u64,
    background_list_us: u64,
}
struct Desktop {
    table: Option<Entity<gpui_kit::component::table::TableState<tables::NativeTable>>>,
    table_frame: Option<Entity<tables::TableFrame>>,
    tables: HashMap<String, TablePair>,
    sorts: HashMap<String, (String, bool)>,
    queries: HashMap<String, String>,
    host: Host,
    options: Options,
    fixture_icons: Vec<Option<Arc<[u8]>>>,
    sequence: u64,
    palette: Palette,
    snapshot: Option<Arc<argus_core::Snapshot>>,
    fixture_raw: Option<Value>,
    leaks: Arc<leaks::LeakAnnotations>,
    timeline: model::Timeline,
    sensor_layout: model::SensorFieldMask,
    chart_clock: Rc<RefCell<motion::Clock>>,
    chart_entries: RefCell<HashMap<String, charts::ChartEntry>>,
    chart_layer: Option<Entity<charts::ChartLayer>>,
    /// The dim behind dialogs and its layer (over the chart layer).
    scrim: Rc<dialogs::ScrimState>,
    scrim_view: Option<Entity<dialogs::Scrim>>,
    /// Its part behind the caption buttons, in the title row.
    caption_scrim: Option<Entity<dialogs::Scrim>>,
    active_charts: Rc<RefCell<HashSet<String>>>,
    chart_placements: charts::Placements,
    /// How far the entering page is drawn from its place (the chart layer follows).
    page_shift: Rc<Cell<Point<Pixels>>>,
    /// The details pane's drawn motion, for its charts (`details_pane`).
    pane_motion: Rc<RefCell<charts::PaneMotion>>,
    /// Device content and its separately painted plots share this entrance.
    chart_slide: Option<charts::DeviceSlide>,
    /// Whether the charts being built draw their captions inside the frame
    /// (a short performance card).
    chart_captions_inside: Cell<bool>,
    /// The live transforms the charts being built are drawn inside, outermost
    /// first: a view or card in motion moves its charts with it (`shift::live`).
    chart_lives: RefCell<Vec<charts::Live>>,
    /// Animations of live transforms, stepped by the chart layer in every frame.
    live_motions: Rc<shift::LiveMotions>,
    /// The viewport height less the performance card's content height, as
    /// last laid out: the card's height in a viewport of any height.
    perf_card_chrome: Rc<Cell<Option<Pixels>>>,
    chart_tick_queued: bool,
    /// Both history subpages use the same window callback and pixel-mode timer.
    history_glide_queued: bool,
    history_pixel_timer: Option<Task<()>>,
    /// Where the about page left room for the hundred dots (`hundred`).
    hundred_place: Rc<RefCell<hundred::Place>>,
    /// A fixture fed made-up samples (the `sample` test control): its chart
    /// clock runs as in a live session instead of standing still.
    fixture_samples: bool,
    chart_frame: u64,
    grid_bounds: RefCell<HashMap<String, Bounds<Pixels>>>,
    /// The room the logical processors' grid last had before the view scrolls,
    /// and how much of the view showed below its top.
    core_grid_size: Rc<Cell<(Size<Pixels>, Pixels)>>,
    /// The columns the logical processors' grid was last arranged in, and
    /// what its cards' captions showed.
    core_columns: Cell<usize>,
    core_caption: Cell<model::CoreCaption>,
    /// The settings' and the components' sections and the lists of them.
    settings_rail: pages::section_rail::SectionRail,
    components_rail: pages::section_rail::SectionRail,
    about_scroll: ScrollHandle,
    device_scroll: ScrollHandle,
    page: String,
    page_epoch: u64,
    /// Where the last page change came from: -1, 0 (start-up) or 1.
    page_direction: f32,
    /// Start of the page's directional slide.
    page_switched: Instant,
    /// The entrance starts with the first frame drawn after a page change.
    page_enter_pending: bool,
    /// Set while a frame of the entering page only measures layout and is
    /// not presented (`hold_entrance`).
    page_unseen: Rc<Cell<bool>>,
    render_count: u64,
    regions: regions::Regions,
    work: WorkCounters,
    frame_trace: Option<gpui_kit::gpui::profiler::FrameTimingCollector>,
    view_trace: Option<gpui_kit::gpui::profiler::journal::ForegroundJournalCollector>,
    snapshot_pending: bool,
    rows_epoch: u64,
    /// The sample each running process first appeared in; 0 for those present at start.
    first_seen: HashMap<String, u64>,
    header_bounds: Rc<RefCell<HashMap<String, Bounds<Pixels>>>>,
    /// Hover hints on table cells, and the view that draws them (`tips`).
    tips: tips::Tips,
    tip_layer: Entity<tips::TipLayer>,
    /// The title row's brand, its search box and the row itself.
    toolbar_regions: Rc<RefCell<[Bounds<Pixels>; 3]>>,
    /// The page bar (the tab row on top, the page header beside the side
    /// navigation): its end controls, the bar, and its drag stretch.
    bar_regions: Rc<RefCell<[Bounds<Pixels>; 3]>>,
    /// Set while the page bar looks for a level that fits (another page,
    /// language or text size): frames drawn at a level that does not fit are
    /// measured only, never presented (`track_bar`).
    bar_settling: Rc<Cell<bool>>,
    navigation_regions: Rc<RefCell<[Bounds<Pixels>; PAGES.len() + 1]>>,
    query: String,
    search: Entity<InputState>,
    /// A composition typed on the process list into the search box (`type_search`).
    composing: Option<type_search::ComposedSearch>,
    focus: FocusHandle,
    subscriptions: Vec<Subscription>,
    prefs: prefs::Prefs,
    /// Interface scale (percent) and base font size (px), see `appearance`.
    ui_scale: u32,
    font_size: u32,
    view: String,
    sort: String,
    descending: bool,
    expanded: HashSet<String>,
    tree_expanded: HashSet<String>,
    sections: HashSet<String>,
    /// The folded user groups of the process list (`collapsedUsers`).
    user_folds: HashSet<String>,
    /// How the connection list shows: "list", or "apps" gathered under
    /// their programs, of which `connection_folds` are opened.
    connection_view: String,
    connection_folds: HashSet<String>,
    rows: Arc<Vec<Row>>,
    /// The process list as the automatic column widths measure it
    /// (`tables::WidthRows`).
    width_rows: Option<tables::WidthRows>,
    /// A build of `width_rows` is under way off the UI thread.
    width_pending: bool,
    /// Full process page height, independent of whether the overview band
    /// exists; `None` until the page area was first laid out.
    process_page_height: Rc<Cell<Option<Pixels>>>,
    list: ListState,
    selected: HashMap<String, String>,
    /// The process rows picked together with the selected one (`picks`).
    picks: argus_view_logic::selection::Picks,
    data: HashMap<String, Value>,
    services: Option<Arc<Vec<Arc<argus_core::services::ServiceInfo>>>>,
    startup: Option<Arc<Vec<Arc<argus_core::startup::StartupItem>>>>,
    /// The connection list as last read, shared with row builds off the UI thread.
    connections: Option<Arc<Vec<Arc<argus_core::connections::Connection>>>>,
    /// Reads of the connection list that changed it.
    connections_read: u64,
    /// The owners of the connections in the current snapshot, and how often
    /// they changed.
    owners: Arc<lists::Owners>,
    owners_read: u64,
    /// The sample and list read the owners were last taken from.
    owners_sequence: Option<(u64, u64)>,
    /// The network page's rows as last built, shown or not.
    connection_rows: Option<lists::ConnectionRows>,
    /// The latest connection build; a build that is no longer the latest is dropped.
    connection_build: u64,
    /// What the build in progress, if any, is built from.
    connection_building: Option<lists::ConnectionInputs>,
    /// A desktop render (and connection rows) waiting for the end of a
    /// list page's entrance (`after_entrance`).
    entrance_queued: bool,
    backend: Box<dyn command_backend::CommandBackend>,
    pending: HashMap<u64, Pending>,
    next_request: u64,
    nav_top: bool,
    nav_expanded: bool,
    /// The side navigation's expanded width (`navWidth`), set by dragging its edge.
    nav_width: f32,
    details_mode: DetailsMode,
    details_width: f32,
    perf_sidebar_width: f32,
    device: String,
    cpu_mode: String,
    cpu_page: String,
    disk_page: String,
    history_page: String,
    /// Whether SMART raw values read in hexadecimal rather than decimal.
    disk_raw_hex: bool,
    /// The disk details page that is open, if one is.
    disk_details_open: Option<DiskDetailsOpen>,
    interval: u64,
    paused: bool,
    control_paused: bool,
    /// The process rows last asked to carry the optional counters
    /// (`sync_extra_counters`).
    extra_counters: RefCell<argus_core::ExtraCounters>,
    pointer_in_table: bool,
    held_order: bool,
    horizontal: f32,
    drag: Option<(String, Point<Pixels>, f32)>,
    /// Whether the crosshair window picker is currently held down / targeting.
    picking_window: bool,
    /// A picked `(pid, create_time)` awaiting the next sample before revealing.
    pending_window_pick: Option<(u64, Option<i64>)>,
    popup: Option<menus::Popup>,
    /// The control whose menu a press on it closed, and when (`menu_just_shut`).
    menu_shut: Option<(String, Instant)>,
    modal: Option<dialogs::Modal>,
    ui: widgets::UiState,
    last_poll: Instant,
    last_privilege: Instant,
    /// Since when the window has been hidden or minimized, and whether its
    /// memory was given back since (`memory.releaseHidden`).
    hidden_since: Option<(Instant, bool)>,
    last_select: Option<(String, Instant)>,
    /// A click on the selected process row that will deselect it unless a
    /// second click makes it a double-click (`Desktop::deselect_later`).
    deselect_due: Option<Task<()>>,
    /// The lists' column filters in force, by preference (`tables::ColumnFilter`).
    filters: HashMap<&'static str, String>,
    forms: HashMap<String, Entity<InputState>>,
    first_frame: bool,
    /// When the first snapshot was drawn; the other lists are read soon after.
    first_frame_at: Option<Instant>,
    prefetched: bool,
    welcome_checked: bool,
    /// The history page (`pages::history`).
    history: pages::history::HistoryState,
    /// The history subpage not shown (the system's or the observation's),
    /// with its own window and lanes (`Desktop::set_history_page`).
    history_parked: pages::history::HistoryState,
    /// The tray's open flyouts (`tray`).
    tray: tray::Flyouts,
    /// The desktop monitor's window (`monitors`).
    monitors: monitors::Monitors,
}
impl Desktop {
    fn process_image(&self, id: u32) -> Option<Arc<Image>> {
        self.ui.icons.borrow_mut().get(id)
    }

    fn icon_png(&self, id: u32) -> Option<Arc<[u8]>> {
        if self.options.fixture.is_some() {
            return self.fixture_icons.get(id as usize)?.clone();
        }
        self.host.app().meta.icon_png(id)
    }

    fn new(
        host: Host,
        options: Options,
        prefs: prefs::Prefs,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx));
        let settings =
            serde_json::to_value(crate::commands::get_settings(&host)).unwrap_or(Value::Null);
        let info = serde_json::to_value(crate::commands::app_info(&host)).unwrap_or(Value::Null);
        let backend: Box<dyn command_backend::CommandBackend> = if options.fixture.is_some() {
            Box::new(command_backend::FixtureCommandBackend {
                live: command_backend::LiveCommandBackend { host: host.clone() },
            })
        } else {
            Box::new(command_backend::LiveCommandBackend { host: host.clone() })
        };
        let palette = Palette::current(cx);
        let saved_sort: Value = prefs.get("sort", json!({"key":"cpu","desc":true}));
        let tips = tips::Tips::default();
        let tip_layer = cx.new(|cx| tips::TipLayer::new(tips.clone(), cx));
        let mut this = Self {
            host: host.clone(),
            options: options.clone(),
            sequence: 0,
            fixture_icons: Vec::new(),
            palette,
            snapshot: None,
            fixture_raw: None,
            leaks: Arc::default(),
            timeline: model::Timeline::new(),
            sensor_layout: model::SensorFieldMask::default(),
            chart_clock: Rc::new(RefCell::new(motion::Clock::new(motion::Mode::Off))),
            chart_entries: RefCell::new(HashMap::new()),
            chart_layer: None,
            scrim: Rc::new(dialogs::ScrimState::default()),
            scrim_view: None,
            caption_scrim: None,
            active_charts: Rc::new(RefCell::new(HashSet::new())),
            chart_placements: Rc::new(RefCell::new(HashMap::new())),
            page_shift: Rc::new(Cell::new(Point::default())),
            pane_motion: Rc::default(),
            chart_slide: None,
            chart_captions_inside: Cell::new(false),
            chart_lives: RefCell::new(Vec::new()),
            live_motions: Rc::default(),
            perf_card_chrome: Rc::new(Cell::new(None)),
            chart_tick_queued: false,
            history_glide_queued: false,
            history_pixel_timer: None,
            hundred_place: Rc::default(),
            fixture_samples: false,
            chart_frame: 0,
            grid_bounds: RefCell::new(HashMap::new()),
            core_grid_size: Rc::new(Cell::new((size(px(0.), px(0.)), px(0.)))),
            core_columns: Cell::new(0),
            core_caption: Cell::new(model::CoreCaption::Full),
            settings_rail: Default::default(),
            components_rail: Default::default(),
            about_scroll: ScrollHandle::new(),
            device_scroll: ScrollHandle::new(),
            // A start opens the chosen page, wherever the last run ended; an
            // update's relaunch returns to the page it left (`page`, kept
            // as pages change). Later tray restores follow `trayPage`.
            page: if !options.page.is_empty() {
                options.page.clone()
            } else if boolean(&info, "updated") {
                prefs.get("page", PAGES[0].0.into())
            } else {
                start_page(&prefs.get("startPage", Value::Null)).into()
            },
            page_epoch: 0,
            page_direction: 0.,
            page_switched: Instant::now(),
            page_enter_pending: false,
            page_unseen: Rc::new(Cell::new(false)),
            render_count: 0,
            regions: regions::Regions::default(),
            work: WorkCounters::default(),
            frame_trace: None,
            view_trace: None,
            snapshot_pending: false,
            rows_epoch: 0,
            first_seen: HashMap::new(),
            header_bounds: Rc::new(RefCell::new(HashMap::new())),
            tips,
            tip_layer,
            toolbar_regions: Rc::new(RefCell::new([Bounds::default(); 3])),
            bar_regions: Rc::new(RefCell::new([Bounds::default(); 3])),
            bar_settling: Rc::new(Cell::new(true)),
            navigation_regions: Rc::new(RefCell::new([Bounds::default(); PAGES.len() + 1])),
            query: String::new(),
            search: search.clone(),
            composing: None,
            focus: cx.focus_handle(),
            subscriptions: Vec::new(),
            view: prefs.get("view", "apps".into()),
            sort: saved_sort["key"].as_str().unwrap_or("cpu").into(),
            descending: saved_sort["desc"].as_bool().unwrap_or(true),
            expanded: HashSet::new(),
            tree_expanded: HashSet::new(),
            sections: prefs
                .get::<Vec<String>>("collapsedSections", vec![])
                .into_iter()
                .collect(),
            user_folds: prefs
                .get::<Vec<String>>(model::USER_FOLDS, vec![])
                .into_iter()
                .collect(),
            connection_view: prefs.get("connectionView", "list".into()),
            connection_folds: prefs
                .get::<Vec<String>>("openedConnectionApps", vec![])
                .into_iter()
                .collect(),
            rows: Arc::new(vec![]),
            width_rows: None,
            width_pending: false,
            process_page_height: Rc::new(Cell::new(None)),
            table: None,
            table_frame: None,
            tables: HashMap::new(),
            sorts: HashMap::new(),
            queries: HashMap::new(),
            list: ListState::new(0, ListAlignment::Top, px(360.)),
            selected: HashMap::new(),
            picks: Default::default(),
            data: HashMap::from([("settings".into(), settings), ("info".into(), info)]),
            services: None,
            startup: None,
            connections: None,
            connections_read: 0,
            owners: Arc::default(),
            owners_read: 0,
            owners_sequence: None,
            connection_rows: None,
            connection_build: 0,
            connection_building: None,
            entrance_queued: false,
            backend,
            pending: HashMap::new(),
            next_request: 0,
            nav_top: prefs.get::<String>("navPosition", "top".into()) == "top",
            nav_expanded: prefs.get("navExpanded", false),
            nav_width: Desktop::clamp_nav_width(prefs.get("navWidth", layout::NAV_WIDTH)),
            details_mode: DetailsMode::parse(
                &prefs.get("detailsPanel", Value::String("open".into())),
            ),
            details_width: prefs
                .get("detailsWidth", f32::from(theme::dimension("detailsWidth")))
                .clamp(Self::DETAILS_MIN_WIDTH, Self::DETAILS_MAX_WIDTH),
            perf_sidebar_width: prefs.get(
                "perfSideWidth",
                f32::from(theme::dimension("deviceRailWidth")),
            ),
            device: prefs.get("perfDevice", "cpu".into()),
            cpu_mode: prefs.get("cpuMode", "overall".into()),
            cpu_page: prefs.get("cpuPage", "overview".into()),
            disk_page: prefs.get("diskPage", "overview".into()),
            history_page: "system".into(),
            disk_raw_hex: prefs.get(DISK_RAW_HEX, false),
            disk_details_open: None,
            interval: prefs.get("interval", 1000),
            paused: false,
            control_paused: false,
            extra_counters: RefCell::default(),
            pointer_in_table: false,
            held_order: false,
            horizontal: 0.,
            drag: None,
            picking_window: false,
            pending_window_pick: None,
            popup: None,
            menu_shut: None,
            modal: None,
            ui: widgets::UiState::default(),
            last_poll: Instant::now() - Duration::from_secs(10),
            last_privilege: Instant::now() - Duration::from_secs(60),
            hidden_since: None,
            last_select: None,
            deselect_due: None,
            filters: tables::saved_filters(&prefs),
            forms: HashMap::new(),
            first_frame: false,
            first_frame_at: None,
            prefetched: false,
            welcome_checked: false,
            history: Default::default(),
            history_parked: pages::history::HistoryState::watch(),
            tray: tray::Flyouts::default(),
            monitors: monitors::Monitors::default(),
            ui_scale: appearance::SCALE.load(&prefs),
            font_size: appearance::FONT_SIZE.load(&prefs),
            prefs,
        };
        // A list page opens in its saved order, before the first rows are built.
        if this.page != "processes" {
            (this.sort, this.descending) = tables::saved_sort(&this.page, &this.prefs);
        }
        this.subscriptions.push(
            cx.subscribe_in(&search, window, |this, _, event, window, cx| match event {
                InputEvent::Change => {
                    this.query = this.search.read(cx).value().to_string();
                    this.rebuild_rows(false, cx);
                    cx.notify();
                }
                InputEvent::PressEnter { .. } => {
                    this.focus.focus(window, cx);
                }
                _ => {}
            }),
        );
        // Marked text changes notify without an event.
        this.subscriptions
            .push(cx.observe_in(&search, window, |this, _, window, cx| {
                this.composition_settled(window, cx)
            }));
        this.watch_menu_window(window, cx);
        if let Some(path) = &options.fixture {
            match std::fs::read(path)
                .ok()
                .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
            {
                Some(fixture) => {
                    use base64::{Engine as _, engine::general_purpose::STANDARD};
                    this.fixture_icons = values(&fixture["icons"])
                        .iter()
                        .map(|value| Some(STANDARD.decode(value.as_str()?).ok()?.into()))
                        .collect();
                    if let Some(data) = fixture.as_object() {
                        for (key, value) in data {
                            if !matches!(key.as_str(), "snapshot" | "snapshots" | "icons") {
                                this.data.insert(key.clone(), value.clone());
                            }
                        }
                    }
                    this.take_list_data();
                    for raw in values(&fixture["snapshots"]) {
                        if let Ok(snap) =
                            serde_json::from_value::<argus_core::Snapshot>(raw.clone())
                        {
                            this.fixture_raw = Some(raw.clone());
                            this.accept_snapshot(Arc::new(snap), window, cx);
                        }
                    }
                    if let Some(raw) = fixture.get("snapshot")
                        && let Ok(snap) =
                            serde_json::from_value::<argus_core::Snapshot>(raw.clone())
                    {
                        this.fixture_raw = Some(raw.clone());
                        this.accept_snapshot(Arc::new(snap), window, cx);
                    }
                }
                None => log::warn!("fixture unavailable"),
            }
        }
        this.request(
            crate::app_command::AppCommand::SetInterval { ms: this.interval },
            None,
            crate::app_command::RequestMeta::default(),
            window,
            cx,
        );
        // Whether an administrator start fell back to standard permissions.
        this.request(
            crate::app_command::AppCommand::AdministratorStatus,
            Some("administrator"),
            crate::app_command::RequestMeta::default(),
            window,
            cx,
        );
        if let Some(outcomes) = prefs::async_outcomes(&mut this.prefs) {
            cx.spawn_in(window, async move |this, cx| {
                while let Ok(saved) = outcomes.recv().await {
                    if this
                        .update_in(cx, |this, window, cx| {
                            this.preferences_written(saved, window, cx)
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            })
            .detach();
        }
        let receiver = host.notifications();
        cx.spawn_in(window, async move |this, cx| {
            while receiver.recv().await.is_ok() {
                if this
                    .update_in(cx, |this, window, cx| this.notifications(window, cx))
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        cx.spawn_in(window, async move |this, cx| {
            loop {
                smol::Timer::after(Duration::from_millis(250)).await;
                if this
                    .update_in(cx, |this, window, cx| {
                        if this.host.exit_code().is_some() {
                            cx.quit();
                            return;
                        }
                        this.tick_ui(window, cx);
                        if this.host.get_window("main").is_some_and(|w| {
                            w.is_visible().unwrap_or(false) && !w.is_minimized().unwrap_or(false)
                        }) {
                            this.hidden_since = None;
                            if this.last_poll.elapsed() >= this.poll_interval() {
                                this.last_poll = Instant::now();
                                this.poll_page(window, cx);
                            }
                            this.prefetch(window, cx);
                            // The privilege badge follows the service: it may start after Argus.
                            // An administrator needs no service, but reads its state once:
                            // a damaged registration is reported whoever runs Argus.
                            if this.last_privilege.elapsed() >= Duration::from_secs(30)
                                && (!boolean(&this.data["info"], "elevated")
                                    || !this.data.contains_key("privilege"))
                            {
                                this.last_privilege = Instant::now();
                                this.request(
                                    crate::app_command::AppCommand::PrivilegedServiceStatus,
                                    Some("privilege"),
                                    crate::app_command::RequestMeta::default(),
                                    window,
                                    cx,
                                );
                            }
                        } else {
                            this.release_hidden_memory(window, cx);
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        if options.test || options.control_stdin {
            let host = host.clone();
            let test = options.test;
            std::thread::spawn(move || {
                use std::io::BufRead;
                for line in std::io::stdin().lock().lines().map_while(Result::ok) {
                    if let Ok(value) = serde_json::from_str::<Value>(&line) {
                        if value["exit"].as_bool() == Some(true) {
                            host.exit(0);
                        } else if test {
                            host.emit(crate::native_runtime::HostEvent::TestControl(value));
                        }
                    }
                }
            });
        }
        this.poll_page(window, cx);
        this.apply_motion(cx);
        this
    }
}
pub fn run(host: Host, options: Options) -> anyhow::Result<()> {
    gpui_kit::application()
        .with_assets(assets::Assets)
        .run(move |cx| {
            gpui_kit::init(cx);
            // GPUI Base takes the layout direction from the system's preferred
            // language: on an Arabic or Hebrew system the components laid out
            // with logical sides (table rows, menus) would mirror while the rest
            // stays left to right. Argus follows its own language setting, and
            // all of its languages read left to right.
            gpui_kit::base::LayoutDirection::Ltr.set_global(cx);
            theme::install_surface(cx);
            let manifest = argus_app::config::manifest();
            let minimum = size(
                px(manifest["window"]["minWidth"]
                    .as_f64()
                    .expect("minimum width") as f32),
                px(manifest["window"]["minHeight"]
                    .as_f64()
                    .expect("minimum height") as f32),
            );
            // Keep the minimum within the work area on small or high-DPI displays.
            let minimum = cx.primary_display().map_or(minimum, |display| {
                minimum.min(&display.visible_bounds().size)
            });
            let opts = WindowOptions {
                window_bounds: Some(WindowBounds::centered(
                    size(px(options.width), px(options.height)),
                    cx,
                )),
                focus: !options.hidden && !options.test,
                show: !options.hidden,
                app_id: Some(options.identifier.clone()),
                window_min_size: Some(minimum),
                inactive_frame_interval: None,
                window_background: if crate::platform::supports_backdrop() {
                    WindowBackgroundAppearance::MicaBackdrop
                } else {
                    WindowBackgroundAppearance::Opaque
                },
                ..TitleBar::window_options()
            };
            let owner = host.clone();
            gpui_kit::open_window(opts, cx, move |window, cx| {
                window.set_window_title(&argus_app::config::app_title());
                let mut prefs = prefs::Prefs::load(
                    host.path()
                        .app_config_dir()
                        .expect("application config")
                        .join("preferences.json"),
                );
                prefs.migrate();
                // Before the theme and the first layout: text sizes and the
                // viewport depend on them.
                appearance::apply_font_size(appearance::FONT_SIZE.load(&prefs));
                appearance::apply_scale(appearance::SCALE.load(&prefs), window, cx);
                units::ByteUnit::load(&prefs).apply();
                let saved = host.settings().get();
                theme::apply(
                    if crate::platform::is_dark(saved.theme) {
                        ThemeMode::Dark
                    } else {
                        ThemeMode::Light
                    },
                    window,
                    cx,
                );
                scrollbar::style_library(crate::platform::is_dark(saved.theme), cx);
                // Test instances stay at the bottom of the desktop (`keep_on_top`).
                let on_top = prefs.get(caption::KEEP_ON_TOP, false) && !options.test;
                let view =
                    cx.new(|cx| Desktop::new(host.clone(), options.clone(), prefs, window, cx));
                // The rows carry the counters of the saved columns from the start.
                view.read(cx).sync_extra_counters(true);
                // Apply platform integration after the component root is constructed.
                window.defer(cx, move |window, cx| {
                    crate::platform::attach_window(&host, &options, window, cx);
                    if on_top {
                        crate::platform::keep_on_top(&host, true);
                    }
                });
                let placements = view.read(cx).chart_placements.clone();
                let clock = view.read(cx).chart_clock.clone();
                let active = view.read(cx).active_charts.clone();
                let shift = view.read(cx).page_shift.clone();
                let pane = view.read(cx).pane_motion.clone();
                let motions = view.read(cx).live_motions.clone();
                let charts = cx.new(|_| {
                    charts::ChartLayer::new(placements, clock, active, shift, pane, motions)
                });
                view.update(cx, |desktop, _| desktop.chart_layer = Some(charts.clone()));
                let place = view.read(cx).hundred_place.clone();
                let shift = view.read(cx).page_shift.clone();
                let owner = view.downgrade();
                let hundred = cx.new(|_| hundred::HundredLayer::new(owner, place, shift));
                let state = view.read(cx).scrim.clone();
                let scrim = cx.new(|_| dialogs::Scrim {
                    state,
                    captions: false,
                });
                view.update(cx, |desktop, _| desktop.scrim_view = Some(scrim.clone()));
                cx.new(|_| DesktopRoot {
                    desktop: view,
                    charts,
                    hundred,
                    scrim,
                })
            })
            .inspect_err(|error| {
                argus_core::diagnostics::warn(
                    "native window creation",
                    argus_core::diagnostics::error_chain(error.as_ref()),
                );
            })
            .expect("create native window");
            cx.on_app_quit(move |_| {
                owner.exit(0);
                // A quit and the end of the Windows session both come here.
                crate::disk_reads::finish();
                crate::window_state::flush();
                // Preferences are written in the background: finish before exit.
                prefs::flush(Duration::from_secs(2));
                async {}
            })
            .detach();
        });
    Ok(())
}
/// Writes the interface preferences still queued (they are saved in the
/// background), for exits that skip the application quit handlers.
pub(crate) fn flush_preferences() {
    prefs::flush(Duration::from_secs(2));
}
/// Opt-in record of UI-thread work outside drawing, for the frame trace
/// (`ARGUS_GPUI_FRAME_TRACE`): what ran and for how long, on the probe's clock.
fn trace_work(event: &str, detail: Option<&str>, started: Instant) {
    use gpui_kit::gpui::profiler;
    if profiler::phase_trace_enabled() {
        let us = started.elapsed().as_micros();
        if us >= 300 {
            println!(
                "{}",
                json!({"event":"ui-work-slice","what":event,"detail":detail,"us":us,"atQpc":profiler::trace_clock_100ns()})
            );
        }
    }
}
struct DesktopRoot {
    desktop: Entity<Desktop>,
    charts: Entity<charts::ChartLayer>,
    hundred: Entity<hundred::HundredLayer>,
    scrim: Entity<dialogs::Scrim>,
}

impl Render for DesktopRoot {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .relative()
            .size_full()
            .child(
                self.desktop
                    .clone()
                    .cached(StyleRefinement::default().size_full()),
            )
            .child(self.charts.clone())
            .child(self.hundred.clone())
            .child(self.scrim.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::{DetailsMode, PAGES, cycle_page, start_page, start_pages, tray_page};
    use serde_json::{Value, json};

    #[test]
    fn ctrl_tab_steps_through_every_page_and_goes_round() {
        let mut page = PAGES[0].0;
        let mut forward = Vec::new();
        for _ in 0..PAGES.len() {
            page = cycle_page(page, false);
            forward.push(page);
        }
        // Each page once, back where it started.
        let mut expected = PAGES.iter().map(|(page, _)| *page).collect::<Vec<_>>();
        expected.rotate_left(1);
        assert_eq!(forward, expected);
        // Backward undoes forward, round the first page too.
        assert_eq!(cycle_page(PAGES[0].0, true), PAGES[PAGES.len() - 1].0);
        for (page, _) in PAGES {
            assert_eq!(cycle_page(cycle_page(page, false), true), page);
        }
        // An unknown page counts as the first.
        assert_eq!(cycle_page("unknown", false), PAGES[1].0);
    }

    #[test]
    fn the_details_mode_keeps_an_earlier_choice_and_cycles_through_three() {
        assert_eq!(DetailsMode::parse(&Value::Null), DetailsMode::Open);
        assert_eq!(DetailsMode::parse(&json!(false)), DetailsMode::Open);
        for mode in [DetailsMode::Open, DetailsMode::Auto, DetailsMode::Closed] {
            assert_eq!(DetailsMode::parse(&json!(mode.key())), mode);
        }
        assert_eq!(DetailsMode::Open.next(), DetailsMode::Auto);
        assert_eq!(DetailsMode::Auto.next(), DetailsMode::Closed);
        assert_eq!(DetailsMode::Closed.next(), DetailsMode::Open);
    }

    #[test]
    fn a_start_opens_a_saved_page_other_than_settings() {
        // Every page can be chosen except Components, Settings and About.
        let choices = start_pages().map(|(page, _)| *page).collect::<Vec<_>>();
        assert_eq!(
            choices,
            [
                "processes",
                "performance",
                "services",
                "startup",
                "network",
                "history"
            ]
        );
        for page in &choices {
            assert_eq!(start_page(&json!(page)), *page);
        }
        // Anything else opens the process page.
        assert_eq!(PAGES[0].0, "processes");
        for saved in [
            Value::Null,
            json!("settings"),
            json!("components"),
            json!("Performance"),
            json!(""),
            json!(2),
            json!({"page": "history"}),
        ] {
            assert_eq!(start_page(&saved), "processes", "{saved}");
        }
    }

    #[test]
    fn tray_page_is_opt_in_and_uses_the_current_default() {
        let restored = crate::native_runtime::RestoredInfo {
            from: "tray".into(),
            away_ms: 0,
            first_show: Some(false),
        };
        for mode in ["", "current", "unknown"] {
            assert_eq!(tray_page(mode, &json!("processes"), &restored), None);
        }
        for (page, _) in start_pages() {
            assert_eq!(tray_page("default", &json!(page), &restored), Some(*page));
        }
        assert_eq!(
            tray_page("default", &json!("invalid-page"), &restored),
            Some("processes")
        );
    }

    #[test]
    fn tray_page_preserves_initial_update_and_minimized_restores() {
        for restored in [
            crate::native_runtime::RestoredInfo {
                from: "tray".into(),
                away_ms: 0,
                first_show: Some(true),
            },
            crate::native_runtime::RestoredInfo {
                from: "minimized".into(),
                away_ms: 0,
                first_show: Some(false),
            },
            crate::native_runtime::RestoredInfo {
                from: "minimized".into(),
                away_ms: 0,
                first_show: Some(true),
            },
            crate::native_runtime::RestoredInfo {
                from: "tray".into(),
                away_ms: 0,
                first_show: None,
            },
            crate::native_runtime::RestoredInfo {
                from: "unknown".into(),
                away_ms: 0,
                first_show: Some(false),
            },
        ] {
            assert_eq!(tray_page("default", &json!("processes"), &restored), None);
        }
    }
}
