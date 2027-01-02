//! Native views share the existing sampling and application services.
mod answers;
mod appearance;
mod assets;
mod backend;
mod bounce;
mod caption;
mod charts;
mod collation;
mod columns;
mod command_backend;
mod cores;
mod crop;
mod diagnostic_summary;
mod dialogs;
mod fade;
mod featured;
mod file_picker;
mod fixture;
mod flip;
mod hardware_support;
mod held;
mod hundred;
mod icon_motion;
mod inline;
mod layout;
mod leaks;
mod list_copy;
mod lists;
mod menu_presence;
mod menus;
mod mirror;
mod model;
mod monitor_editor;
mod monitors;
mod motion;
mod pages;
mod picks;
mod plain;
mod portable;
mod prefs;
mod process_icons;
mod process_types;
mod recorder;
mod regions;
mod release_notes;
mod reorder;
mod row_click;
mod rules;
mod scrollbar;
mod search_suggest;
mod sensor_hint;
#[cfg(target_os = "windows")]
mod text_aa;
use mirror::{PlacedAt, left_to_right, physical};
mod shift;
mod splitter;
mod star;
mod state;
mod tables;
mod test_control;
mod theme;
mod tips;
mod tool_window;
mod tray;
mod treemap;
mod type_search;
mod units;
mod users;
mod visibility;
mod welcome;
mod widgets;
use crate::{Options, native_runtime::Host};
use answers::Answer;
use argus_core::tr;
pub(in crate::frontend) use argus_view_logic::page::Page;
use argus_view_logic::side_nav::{self, SideNav};
pub(in crate::frontend) use argus_view_logic::views::{
    ConnectionView, CpuMode, DevicePage, ProcessView, TreemapMode,
};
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
use splitter::PanelSize;
use state::CardError;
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
/// The pages in the navigation's order (`Page::ALL`), each with its icon.
const PAGES: [(Page, &str); 9] = [
    (Page::Processes, "ProcessesIcon"),
    (Page::Performance, "PulseIcon"),
    (Page::Services, "ServicesIcon"),
    (Page::Startup, "PowerIcon"),
    (Page::Network, "GlobeIcon"),
    (Page::History, "HistoryIcon"),
    (Page::Components, "ComponentsIcon"),
    (Page::Settings, "SettingsIcon"),
    (Page::About, "InfoIcon"),
];
/// The pages a start can open on (the `startPage` preference).
fn start_pages() -> impl Iterator<Item = &'static (Page, &'static str)> {
    PAGES.iter().filter(|(page, _)| page.opens_at_start())
}
/// The page a start opens on: the saved `startPage` when it names one of
/// `start_pages`, the process page otherwise.
fn start_page(saved: &Value) -> Page {
    Page::at_start(saved.as_str())
}
/// Only a subsequent return from the tray can override the current page.
/// The first show keeps startup's choice, including an update's saved page,
/// and a return for a page the user asked for stays on that page.
fn tray_page(
    mode: &str,
    saved: &Value,
    restored: &crate::native_runtime::RestoredInfo,
) -> Option<Page> {
    (mode == "default"
        && restored.from == "tray"
        && restored.first_show == Some(false)
        && !restored.page_asked)
        .then(|| start_page(saved))
}
#[derive(Clone)]
pub(in crate::frontend) enum FrontendAction {
    /// Orders the list shown by this column of its table, or turns the order
    /// round when it is ordered by it already.
    Sort(tables::SortColumn),
    Page(Page),
    /// Opens a page already in place, without the slide and the navigation
    /// mark's glide: the window is only just appearing.
    PageInPlace(Page),
    View(ProcessView),
    /// What the distribution view measures, or that it shows both.
    TreemapMode(TreemapMode),
    ConnectionView(ConnectionView),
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
    /// What the CPU graphs draw; choosing it returns to the CPU's overview.
    CpuMode(CpuMode),
    CpuPage(DevicePage),
    Invoke(crate::app_command::UiCommand),
    /// Writes a monitor's readings this way, or shows what a format of one's
    /// own is made of.
    MonitorFormat(monitors::Monitor, Option<crate::settings::ValueFormat>),
    /// Turns the monitors' editor to this one.
    EditMonitor(monitors::Monitor),
    Dialog(String, Value),
    Popup(Vec<MenuItem>),
    /// Persisted preference key and new value.
    Preference(String, Value),
    /// Fits a single process column to its contents now.
    FitProcessColumn(String),
    /// Resets process columns to defaults.
    ProcessColumnsReset,
    /// Changes the unit of one primary resource column.
    ResourcePercentage(columns::ProcessColumn, bool),
    /// Orders the process list by a column, in the direction given.
    ProcessSort {
        column: columns::ProcessColumn,
        desc: bool,
    },
    /// Toggles visibility of a process column.
    ToggleProcessColumn(String),
    /// Hides a process column; one already hidden stays so.
    HideProcessColumn(String),
    /// Switches category inside the process-columns dialog.
    ColumnsCategory(String),
    /// Completes and closes onboarding.
    FinishOnboarding,
    /// Completes onboarding and jumps to privilege settings.
    ConfigurePrivilege,
    /// Refreshes SMART/NVMe details for the given disk index.
    RefreshDiskDetails(u64),
    InspectTab(argus_core::inspector::Kind),
    /// Dispatches a process-watch operation.
    WatchProcess(Value),
    /// Navigates to the Services page and selects a service.
    GoToService(String),
    /// Clears the active list search box.
    ClearSearch,
    /// Adds these executable names to the featured processes, or with false
    /// removes them (`featured`).
    Feature(Vec<String>, bool),
    /// Shows only the featured processes on the process page, or all again.
    FeaturedOnly(bool),
    /// Reveals a target process payload (`pid`, optional `createTime`/`historyFrame`).
    RevealProcess(Value),
    /// Toggles a saved process rule by id.
    RuleToggle(Value),
    /// Deletes a saved process rule by id.
    RuleDelete(Value),
    /// Opens the details pane and optionally selects a row key.
    OpenDetails(Option<String>),
    /// Deletes a saved mark note for a process key.
    DeleteNote(String),
    /// Toggles pin state for a process mark key.
    Pin(Option<String>),
    /// Navigates to Settings and selects a section.
    SettingsSection(String),
    /// Navigates to a card of a Settings section (both by key), pointing it out.
    LocateSetting(&'static str, &'static str),
    /// Hides or unhides a performance device in the rail.
    SetDeviceHidden(Value),
    /// Shows or leaves out a performance device's name in the rail.
    SetDeviceNameHidden(Value),
    /// Restores all hidden performance devices and device names.
    RestoreDevices,
    /// Changes the disk ordering in the performance rail.
    SetDiskOrder(pages::performance::rail::DiskOrder),
    /// Resets disk/device ordering in the performance rail.
    ResetDeviceOrder,
    /// Applies a column filter choice on the active table page.
    SetFilter {
        preference: &'static str,
        choice: String,
    },
    /// Switches between system and watch history subpages.
    HistoryPage(pages::history::Source),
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
            // Profiles still in use may hold a closed pane as the boolean it once was:
            // nothing rewrites the preference until the mode is changed.
            Value::Bool(false) => Self::Closed,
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
pub(in crate::frontend) struct MenuItem {
    label: String,
    action: FrontendAction,
    disabled: bool,
    checked: bool,
    icon: Option<&'static str>,
    danger: bool,
    hint: Option<&'static str>,
    /// A quiet figure at the end of the row, such as "4/13".
    detail: Option<String>,
    /// A label and live value, with no action or selection state.
    reading: bool,
    scrollable: bool,
    /// A check that toggles in place: the menu stays open for the next one.
    stay: bool,
    separator: bool,
    /// Children are tab headers, each with its own list of choices.
    tabbed: bool,
    children: Vec<MenuItem>,
    cores: Option<cores::CoreItem>,
}
impl MenuItem {
    fn new(label: impl Into<String>, action: FrontendAction) -> Self {
        Self {
            label: label.into(),
            action,
            disabled: false,
            checked: false,
            icon: None,
            danger: false,
            hint: None,
            detail: None,
            reading: false,
            scrollable: false,
            stay: false,
            separator: false,
            tabbed: false,
            children: Vec::new(),
            cores: None,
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
    /// The answer the reply is held under, if it is held.
    cache: Option<Answer>,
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
    // ---- Core runtime, host & sampler -----------------------------------------
    host: Host,
    /// The main window, for what another window of Argus asks of it.
    main_window: AnyWindowHandle,
    options: Options,
    backend: Box<dyn command_backend::CommandBackend>,
    prefs: prefs::Prefs,
    snapshot: Option<Arc<argus_core::Snapshot>>,
    sequence: u64,
    fixture_icons: Vec<Option<Arc<[u8]>>>,
    fixture_raw: Option<Value>,
    /// A fixture fed made-up samples (`sample` test control): its chart clock
    /// runs as in a live session instead of standing still.
    fixture_samples: bool,
    /// The host's answers the interface holds, each as its type.
    held: held::Held,
    trace: state::FixtureTrace,
    pending: HashMap<u64, Pending>,
    /// Settings commands waiting for the one in flight to answer, in the
    /// order they were made (`backend::admission`).
    settings_queue: backend::settings_edit::SettingsQueue,
    /// When the host asked to quit, if the settings changes made before
    /// were still being saved (`quit_when_settled`).
    quit_asked: Option<Instant>,
    /// The graphics adapters listed again in the background as Settings and
    /// its rendering GPU list open (`read_graphics_adapters`).
    adapter_listing: pages::AdapterListing,
    next_request: u64,
    interval: u64,
    paused: bool,
    control_paused: bool,
    /// The process rows last asked to carry the optional counters
    /// (`sync_extra_counters`).
    extra_counters: RefCell<argus_core::ExtraCounters>,
    process_user_names: Cell<bool>,
    snapshot_pending: bool,
    last_poll: Instant,
    last_privilege: Instant,
    /// Since when the window has been hidden or minimized, and whether its
    /// memory was given back since (`memory.releaseHidden`).
    hidden_since: Option<(Instant, bool)>,
    first_frame: bool,
    task_manager: backend::TaskManagerActivation,
    /// When the first snapshot was drawn; the other lists are read soon after.
    first_frame_at: Option<Instant>,
    prefetched: bool,
    subscriptions: Vec<Subscription>,
    work: WorkCounters,
    frame_trace: Option<gpui_kit::gpui::profiler::FrameTimingCollector>,
    view_trace: Option<gpui_kit::gpui::profiler::journal::ForegroundJournalCollector>,
    /// The tray's open flyouts (`tray`).
    tray: tray::Flyouts,
    /// The desktop monitor's window (`monitors`).
    monitors: monitors::Monitors,
    /// The monitors' editor (`monitor_editor`).
    editor: monitor_editor::Editor,
    /// The rules window (`rules`).
    rules: rules::Rules,

    // ---- Seven inline UI sub-structs (zero extra Entity<T> allocations) ----
    process: state::ProcessPageState,
    net_lists: state::NetworkListState,
    perf: state::PerformanceState,
    charts: state::ChartRuntime,
    table_chrome: state::TableChromeState,
    nav: state::NavigationChromeState,
    overlay: state::OverlayModalState,
}
impl Desktop {
    fn publish_memory(&self, cx: &App) {
        use argus_core::diagnostics::memory::Estimate;
        let (count, bytes) = self.charts.timeline.sample_memory();
        let [cells, shapes] = self.retained_cells(cx);
        let [sparks, rasters] = charts::retained(cx);
        let [mut history, mut tables] = self.perf.history.retained();
        let [parked, rows] = self.perf.history_parked.retained();
        history += parked;
        tables += rows;
        let connections = self.net_lists.connections.as_ref().map(|items| {
            let mut size = Estimate::vector(items);
            let strings: usize = items
                .iter()
                .take(32)
                .map(|c| {
                    c.local_address.capacity()
                        + c.remote_address.as_ref().map_or(0, String::capacity)
                })
                .sum();
            size.bytes += items.len()
                * (size_of::<argus_core::connections::Connection>()
                    + strings / items.len().clamp(1, 32));
            size
        });
        crate::memory_report::publish_ui([
            ("connections", connections),
            ("rows", Some(Estimate::vector(&self.process.rows))),
            ("icons", Some(self.process.icons.borrow().retained())),
            ("cells", Some(cells)),
            ("shapes", Some(shapes)),
            ("timeline", Some(Estimate::new(count, bytes))),
            ("history", Some(history)),
            ("tables", Some(tables)),
            ("sparks", Some(sparks)),
            ("rasters", Some(rasters)),
        ]);
    }

    fn process_image(&self, id: u32) -> Option<Arc<Image>> {
        self.process.icons.borrow_mut().get(id)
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
        let unit_panel_filter = cx.new(|cx| InputState::new(window, cx));
        let unit_panel_compact = prefs.get("perfUnitPanelCompact", false);
        let held = held::Held::new(
            crate::commands::get_settings(&host),
            crate::commands::app_info(&host),
        );
        let backend: Box<dyn command_backend::CommandBackend> = if options.fixture.is_some() {
            Box::new(command_backend::FixtureCommandBackend {
                live: command_backend::LiveCommandBackend { host: host.clone() },
            })
        } else {
            Box::new(command_backend::LiveCommandBackend { host: host.clone() })
        };
        let palette = Palette::current(cx);
        // Every list opens in its saved order, before its first rows are built.
        let sorts = tables::Sorts::saved(&prefs);
        let tips = tips::Tips::default();
        let tip_layer = cx.new(|cx| tips::TipLayer::new(tips.clone(), cx));
        // A name that is no page's, on the command line or saved by another
        // version, opens the process page.
        let page = if !options.page.is_empty() {
            Page::named(&options.page).unwrap_or_default()
        } else if held.info.updated {
            Page::named(&prefs.get::<String>("page", String::new())).unwrap_or_default()
        } else {
            start_page(&prefs.get("startPage", Value::Null))
        };
        crate::memory_report::page(page);
        let ui_scale = appearance::SCALE.load(&prefs);
        let font_size = appearance::FONT_SIZE.load(&prefs);
        let filters = tables::saved_filters(&prefs);
        let details_mode =
            DetailsMode::parse(&prefs.get("detailsPanel", Value::String("open".into())));
        let details_width = prefs
            .get("detailsWidth", f32::from(theme::dimension("detailsWidth")))
            .clamp(Self::DETAILS_MIN_WIDTH, Self::DETAILS_MAX_WIDTH);
        let nav_top = prefs.get::<String>("navPosition", "top".into()) == "top";
        let side_nav = SideNav::new(
            prefs.get("navExpanded", false),
            prefs.get("navWidth", side_nav::DEFAULT),
        );
        let sections: HashSet<String> = prefs
            .get::<Vec<String>>("collapsedSections", vec![])
            .into_iter()
            .collect();
        let user_folds: HashSet<String> = prefs
            .get::<Vec<String>>(model::USER_FOLDS, vec![])
            .into_iter()
            .collect();
        // A name that is no choice, saved by another version, reads as the
        // default of each.
        let saved = |key: &str| prefs.get::<String>(key, String::new());
        let view = ProcessView::saved(&saved("view"));
        let treemap_mode = TreemapMode::saved(&saved("treemapMode"));
        let connection_view = ConnectionView::saved(&saved("connectionView"));
        let connection_folds: HashSet<String> = prefs
            .get::<Vec<String>>("openedConnectionApps", vec![])
            .into_iter()
            .collect();
        let sidebar_width = prefs.get(
            "perfSideWidth",
            f32::from(theme::dimension("deviceRailWidth")),
        );
        let device = prefs.get("perfDevice", "cpu".into());
        let cpu_mode = CpuMode::saved(&saved("cpuMode"));
        let cpu_page = DevicePage::saved(&saved("cpuPage"));
        let disk_page = DevicePage::saved(&saved("diskPage"));
        let disk_raw_hex = prefs.get(DISK_RAW_HEX, false);
        let interval = prefs.get("interval", 1000);
        let mut this = Self {
            host: host.clone(),
            main_window: window.window_handle(),
            options: options.clone(),
            backend,
            prefs,
            snapshot: None,
            sequence: 0,
            fixture_icons: Vec::new(),
            fixture_raw: None,
            fixture_samples: false,
            held,
            trace: Default::default(),
            pending: HashMap::new(),
            settings_queue: Default::default(),
            quit_asked: None,
            adapter_listing: Default::default(),
            next_request: 0,
            interval,
            paused: false,
            control_paused: false,
            extra_counters: RefCell::default(),
            process_user_names: Cell::default(),
            snapshot_pending: false,
            last_poll: Instant::now() - Duration::from_secs(10),
            last_privilege: Instant::now() - Duration::from_secs(60),
            hidden_since: None,
            first_frame: false,
            task_manager: backend::TaskManagerActivation::default(),
            first_frame_at: None,
            prefetched: false,
            subscriptions: Vec::new(),
            work: WorkCounters::default(),
            frame_trace: None,
            view_trace: None,
            tray: tray::Flyouts::default(),
            monitors: monitors::Monitors::default(),
            editor: monitor_editor::Editor::default(),
            rules: rules::Rules::default(),
            process: state::ProcessPageState {
                view,
                treemap_mode,
                treemap_area: Rc::default(),
                treemap_hovered: Rc::default(),
                sorts,
                query: String::new(),
                queries: HashMap::new(),
                search: search.clone(),
                search_suggest: search_suggest::SearchSuggestState::default(),
                composing: None,
                expanded: HashSet::new(),
                search_folds: HashSet::new(),
                tree_expanded: HashSet::new(),
                sections,
                user_folds,
                rows: Arc::new(vec![]),
                app_counts: Default::default(),
                rows_epoch: 0,
                rows_deferred: false,
                width_rows: None,
                width_pending: false,
                page_height: Rc::new(Cell::new(None)),
                vitals: Default::default(),
                regular_chrome: Rc::new(Cell::new(None)),
                selected: HashMap::new(),
                picks: Default::default(),
                details_hold: None,
                details_mode,
                details_peek: None,
                details_width: PanelSize::new(details_width),
                overview_seen: Cell::new(None),
                first_seen: HashMap::new(),
                leaks: Arc::default(),
                icons: RefCell::default(),
                picking_window: false,
                pending_window_pick: None,
            },
            net_lists: state::NetworkListState {
                services: None,
                startup: None,
                connections: None,
                connection_counts: (0, 0, 0),
                connections_read: 0,
                owners: Arc::default(),
                owners_read: 0,
                owners_sequence: None,
                connection_view,
                connection_folds,
                connection_rows: None,
                connection_build: 0,
                connection_building: None,
            },
            perf: state::PerformanceState {
                device,
                cpu_mode,
                cpu_page,
                disk_page,
                disk_raw_hex,
                disk_details_open: None,
                unit_history: Default::default(),
                pinned_samples: HashMap::new(),
                gpu_unit_focus: HashMap::new(),
                unit_panel_compact,
                chart_scrub_origin: Rc::new(RefCell::new(None)),
                sidebar_width: PanelSize::new(sidebar_width),
                card_chrome: Rc::new(Cell::new(None)),
                device_scroll: ScrollHandle::new(),
                grid_bounds: RefCell::new(HashMap::new()),
                core_grid_size: Rc::new(Cell::new((size(px(0.), px(0.)), px(0.)))),
                core_columns: Cell::new(0),
                core_caption: Cell::new(model::CoreCaption::Full),
                history: Default::default(),
                history_parked: pages::history::HistoryState::watch(),
                history_glide_queued: false,
                history_pixel_timer: None,
                history_move_to: None,
                history_move_records: true,
                watch_error: None,
                watch_generation: None,
                watch_query_at: None,
                hundred_place: Rc::default(),
            },
            charts: state::ChartRuntime {
                timeline: model::Timeline::new(),
                sensor_layout: model::SensorFieldMask::default(),
                clock: Rc::new(RefCell::new(motion::Clock::new(motion::Mode::Off))),
                entries: RefCell::new(HashMap::new()),
                preview_count: Cell::new(0),
                page_reclaim: None,
                layer: None,
                active: Rc::new(RefCell::new(HashSet::new())),
                placements: Rc::new(RefCell::new(HashMap::new())),
                page_shift: Rc::new(Cell::new(Point::default())),
                pane_fade: Rc::default(),
                slide: None,
                captions_inside: Default::default(),
                lives: Default::default(),
                live_motions: Rc::default(),
                tick_queued: false,
                frame: 0,
            },
            table_chrome: state::TableChromeState {
                table: None,
                table_frame: None,
                tables: HashMap::new(),
                list: ListState::new(0, ListAlignment::Top, px(360.)),
                filters,
                pointer_in_table: false,
                held_order: false,
                startup_order: Default::default(),
                reveal: None,
                horizontal: 0.,
                header_bounds: Rc::new(RefCell::new(HashMap::new())),
                touch: Default::default(),
                tips,
                tip_layer,
            },
            nav: state::NavigationChromeState {
                palette,
                ui_scale,
                font_size,
                page,
                page_epoch: 0,
                page_direction: 0.,
                page_switched: Instant::now(),
                page_enter_pending: false,
                page_unseen: Rc::new(Cell::new(false)),
                entrance_queued: false,
                render_count: Default::default(),
                regions: regions::Regions::default(),
                nav_top,
                side_width: side_nav.width(),
                side_nav,
                mark: Default::default(),
                navigation_regions: Rc::new(RefCell::new([Bounds::default(); PAGES.len() + 1])),
                toolbar_regions: Rc::new(RefCell::new([Bounds::default(); 3])),
                bar_regions: Rc::new(RefCell::new([Bounds::default(); 3])),
                bar_settling: Rc::new(Cell::new(true)),
                toolbar_fit: Default::default(),
                search_fit: Default::default(),
                settings_rail: Default::default(),
                components_rail: Default::default(),
                about_scroll: ScrollHandle::new(),
                focus: cx.focus_handle(),
                widget_focus: Default::default(),
                drag: None,
                anchors: Default::default(),
                icon_motions: Default::default(),
                slides: Default::default(),
                lifts: Default::default(),
                gesture_origin: Default::default(),
                system_motion: None,
                ticks: 0,
                located: None,
                name_marks_open: false,
                about_epoch: None,
                update_check: Default::default(),
                settings_epoch: None,
            },
            overlay: state::OverlayModalState::default(),
        };
        this.subscriptions.push(cx.subscribe_in(
            &unit_panel_filter,
            window,
            |_, _, event, _, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            },
        ));
        this.overlay
            .inputs
            .insert("unitPanelFilter".into(), unit_panel_filter);
        this.subscriptions.push(
            cx.subscribe_in(&search, window, |this, _, event, window, cx| match event {
                InputEvent::Change => {
                    let query = this.process.search.read(cx).value().to_string();
                    if this.nav.page == Page::Processes && this.process.query != query {
                        this.process.search_folds.clear();
                    }
                    this.process.query = query;
                    this.process.search_suggest.dismissed = false;
                    let cursor = this.process.search.read(cx).cursor();
                    let query = this.process.query.clone();
                    this.process
                        .search_suggest
                        .sync_context(this.nav.page, &query, cursor);
                    this.rebuild_rows(false, cx);
                    cx.notify();
                }
                InputEvent::Focus => {
                    this.leave_startup_keyboard(cx);
                    this.process.search_suggest.reset();
                    let value = this.process.search.read(cx).value().to_string();
                    let cursor = this.process.search.read(cx).cursor();
                    this.process
                        .search_suggest
                        .sync_context(this.nav.page, &value, cursor);
                    cx.notify();
                }
                InputEvent::Blur => {
                    this.process.search_suggest.dismissed = false;
                    cx.notify();
                }
                InputEvent::PressEnter { .. } => {
                    this.nav.focus.focus(window, cx);
                }
            }),
        );
        // Marked text and cursor changes notify without an event.
        this.subscriptions
            .push(cx.observe_in(&search, window, |this, _, window, cx| {
                this.composition_settled(window, cx);
                this.note_search_input_observed(window, cx);
            }));
        // Intercept Tab, Enter, Up/Down, and Esc for the search suggestion
        // popover before GPUI keybindings (`FocusNext`, `Input::Enter`) run.
        let main_window = window.window_handle();
        let desktop = cx.weak_entity();
        this.subscriptions
            .push(cx.intercept_keystrokes(move |event, window, cx| {
                if window.window_handle() != main_window {
                    return;
                }
                let consumed = desktop
                    .update(cx, |this, cx| {
                        this.intercept_search_suggest_key(&event.keystroke, window, cx)
                    })
                    .unwrap_or(false);
                if consumed {
                    cx.stop_propagation();
                }
            }));
        this.publish_monitor_state();
        this.watch_menu_window(window, cx);
        let owner = cx.weak_entity();
        this.subscriptions
            .push(window.observe_window_visibility(move |visibility, _, cx| {
                if visibility.is_visible() {
                    let _ = owner.update(cx, |this, cx| this.resume_process_rows(cx));
                }
            }));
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
                    for (key, value) in fixture.as_object().into_iter().flatten() {
                        if matches!(key.as_str(), "snapshot" | "snapshots" | "icons") {
                            continue;
                        }
                        match this.inject(key, value) {
                            // An entry that is no answer's is for the
                            // scripts that read the same file.
                            Ok(()) | Err(fixture::Refused::Name) => {}
                            Err(refused) => println!("{}", refused.event("fixture", key)),
                        }
                    }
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
            Some(Answer::Administrator),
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
            let mut last_memory = None;
            loop {
                smol::Timer::after(Duration::from_millis(250)).await;
                if this
                    .update_in(cx, |this, window, cx| {
                        if this.host.exit_code().is_some() {
                            this.quit_when_settled(cx);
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
                                && (!this.held.info.elevated || !this.held.privilege.came())
                            {
                                this.last_privilege = Instant::now();
                                this.request(
                                    crate::app_command::AppCommand::PrivilegedServiceStatus,
                                    Some(Answer::Privilege),
                                    crate::app_command::RequestMeta::default(),
                                    window,
                                    cx,
                                );
                            }
                        } else {
                            this.release_hidden_memory(window, cx);
                        }
                        if last_memory
                            .is_none_or(|t: Instant| t.elapsed() >= Duration::from_secs(15))
                        {
                            last_memory = Some(Instant::now());
                            this.publish_memory(cx);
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
pub(crate) fn run(
    host: Host,
    options: Options,
    language_plugin: Option<crate::language_plugins::Loading>,
) -> anyhow::Result<()> {
    let open_error: Arc<std::sync::Mutex<Option<anyhow::Error>>> =
        Arc::new(std::sync::Mutex::new(None));
    let run_open_error = open_error.clone();
    gpui_kit::application()
        .with_assets(assets::Assets)
        .run(move |cx| {
            gpui_kit::init(cx);
            #[cfg(target_os = "windows")]
            text_aa::initialize(cx);
            tables::bind_keys(cx);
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
                    None,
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
            // GPUI makes the window in a task: the quit handler is in place
            // before it, so that a quit meanwhile (the end of the Windows
            // session) still saves. A window that could not be made leaves the
            // exit code at 1, as no handler ran then.
            let failed = Rc::new(Cell::new(false));
            cx.on_app_quit({
                let owner = owner.clone();
                let failed = failed.clone();
                move |_| {
                    if !failed.get() {
                        crate::memory_report::finish();
                        owner.exit(0);
                        // A quit and the end of the Windows session both come here.
                        let started = Instant::now();
                        crate::disk_reads::finish();
                        let disk = started.elapsed();
                        let mut prefs_done = disk;
                        if !crate::portable_cleanup::data_deleted() {
                            crate::window_state::flush();
                            // Preferences are written in the background: finish before exit.
                            prefs::flush(Duration::from_secs(2));
                            prefs_done = started.elapsed();
                            // So are the settings changed on the interface thread.
                            crate::flush_settings(&owner);
                        }
                        let saved = started.elapsed();
                        // At the end of the Windows session the process may
                        // end before the end of `run`. A network session left
                        // then has a name no later logon looks for.
                        crate::stop_network_session();
                        let finished = started.elapsed();
                        if finished >= Duration::from_millis(250) {
                            log::info!(
                                "quit timing ms: disk={} preferences={} settings={} network={}",
                                disk.as_millis(),
                                (prefs_done - disk).as_millis(),
                                (saved - prefs_done).as_millis(),
                                (finished - saved).as_millis()
                            );
                        }
                    }
                    async {}
                }
            })
            .detach();
            let opened = gpui_kit::open_window(opts, cx, move |window, cx| {
                // The interface's first texts come after this. The plugin was read
                // while the sampler and the window were made.
                if let Some(plugin) = language_plugin {
                    plugin.settle(&host);
                }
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
                appearance::apply_font_families(&prefs);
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
                // The rules window and the monitors' editor draw the same
                // state; their tasks and commands stay with this one.
                cx.keep_in_window(view.entity_id(), window.window_handle().window_id());
                // The rows carry the counters of the saved columns from the start.
                view.read(cx).sync_extra_counters();
                // Apply platform integration after the component root is constructed.
                window.defer(cx, move |window, cx| {
                    crate::platform::attach_window(&host, &options, window, cx);
                    if on_top {
                        crate::platform::keep_on_top(&host, true);
                    }
                });
                let placements = view.read(cx).charts.placements.clone();
                let clock = view.read(cx).charts.clock.clone();
                let active = view.read(cx).charts.active.clone();
                let shift = view.read(cx).charts.page_shift.clone();
                let pane = view.read(cx).charts.pane_fade.clone();
                let motions = view.read(cx).charts.live_motions.clone();
                let charts = cx.new(|_| {
                    charts::ChartLayer::new(placements, clock, active, shift, pane, motions)
                });
                view.update(cx, |desktop, _| desktop.charts.layer = Some(charts.clone()));
                let place = view.read(cx).perf.hundred_place.clone();
                let shift = view.read(cx).charts.page_shift.clone();
                let owner = view.downgrade();
                let hundred = cx.new(|_| hundred::HundredLayer::new(owner, place, shift));
                let state = view.read(cx).overlay.scrim.clone();
                let scrim = cx.new(|_| dialogs::Scrim { state });
                view.update(cx, |desktop, _| {
                    desktop.overlay.scrim_view = Some(scrim.clone())
                });
                cx.new(|_| DesktopRoot {
                    desktop: view,
                    charts,
                    hundred,
                    scrim,
                })
            });
            cx.spawn(async move |cx| {
                if let Err(error) = opened.await {
                    argus_core::diagnostics::warn(
                        "native window creation",
                        argus_core::diagnostics::error_chain(error.as_ref()),
                    );
                    *run_open_error.lock().unwrap_or_else(|e| e.into_inner()) = Some(error);
                    failed.set(true);
                    owner.exit(1);
                    cx.update(|cx| cx.quit());
                }
            })
            .detach();
        });
    if let Some(error) = open_error.lock().unwrap_or_else(|e| e.into_inner()).take() {
        return Err(error.context("create native window"));
    }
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
    use super::{DetailsMode, PAGES, Page, start_page, start_pages, tray_page};
    use serde_json::{Value, json};

    #[test]
    fn the_navigation_lists_every_page_in_its_own_order() {
        // Ctrl+1–9 and the tabs count along `PAGES`; `Page::index` and
        // `Page::cycle` along `Page::ALL`.
        assert_eq!(PAGES.map(|(page, _)| page), Page::ALL);
    }

    #[test]
    fn the_details_mode_keeps_an_earlier_choice_and_cycles_through_three() {
        assert_eq!(DetailsMode::parse(&Value::Null), DetailsMode::Open);
        assert_eq!(DetailsMode::parse(&json!(false)), DetailsMode::Closed);
        assert_eq!(DetailsMode::parse(&json!(true)), DetailsMode::Open);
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
                Page::Processes,
                Page::Performance,
                Page::Services,
                Page::Startup,
                Page::Network,
                Page::History
            ]
        );
        for page in &choices {
            assert_eq!(start_page(&json!(page)), *page);
        }
        // Anything else opens the process page.
        assert_eq!(PAGES[0].0, Page::Processes);
        for saved in [
            Value::Null,
            json!("settings"),
            json!("components"),
            json!("Performance"),
            json!(""),
            json!(2),
            json!({"page": "history"}),
        ] {
            assert_eq!(start_page(&saved), Page::Processes, "{saved}");
        }
    }

    #[test]
    fn tray_page_is_opt_in_and_uses_the_current_default() {
        let restored = crate::native_runtime::RestoredInfo {
            from: "tray".into(),
            first_show: Some(false),
            ..Default::default()
        };
        for mode in ["", "current", "unknown"] {
            assert_eq!(tray_page(mode, &json!("processes"), &restored), None);
        }
        for (page, _) in start_pages() {
            assert_eq!(tray_page("default", &json!(page), &restored), Some(*page));
        }
        assert_eq!(
            tray_page("default", &json!("invalid-page"), &restored),
            Some(Page::Processes)
        );
    }

    #[test]
    fn tray_page_preserves_initial_update_minimized_and_asked_restores() {
        for restored in [
            crate::native_runtime::RestoredInfo {
                from: "tray".into(),
                first_show: Some(false),
                page_asked: true,
                ..Default::default()
            },
            crate::native_runtime::RestoredInfo {
                from: "tray".into(),
                first_show: Some(true),
                ..Default::default()
            },
            crate::native_runtime::RestoredInfo {
                from: "minimized".into(),
                first_show: Some(false),
                ..Default::default()
            },
            crate::native_runtime::RestoredInfo {
                from: "minimized".into(),
                first_show: Some(true),
                ..Default::default()
            },
            crate::native_runtime::RestoredInfo {
                from: "tray".into(),
                ..Default::default()
            },
            crate::native_runtime::RestoredInfo {
                from: "unknown".into(),
                first_show: Some(false),
                ..Default::default()
            },
        ] {
            assert_eq!(tray_page("default", &json!("processes"), &restored), None);
        }
    }
}
