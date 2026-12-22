//! Inline UI/runtime sub-structs stored directly inside [`super::Desktop`] so
//! `Region` slice replay and 165 Hz hot paths keep zero extra `Entity`
//! indirections while grouping state cleanly by domain.

use super::*;

/// A failure shown on a card, with the section of the guide that tells how to
/// resolve it, where there is one.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::frontend) struct CardError {
    pub text: String,
    pub help: Option<crate::help::Help>,
}

impl CardError {
    pub fn new(text: String, help: Option<crate::help::Help>) -> Self {
        Self { text, help }
    }
}

impl From<String> for CardError {
    fn from(text: String) -> Self {
        Self { text, help: None }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(in crate::frontend) struct ProcessChromeMeasurement {
    pub bar_width: Pixels,
    pub reserved_height: Pixels,
    pub top_navigation: bool,
}

/// Process list state: rows, query/view/sort/folds, row selection/picks,
/// details pane sizing, process icons, and window picker tracking.
pub(in crate::frontend) struct ProcessPageState {
    pub view: ProcessView,
    /// What the distribution view shows when that view is chosen.
    pub treemap_mode: TreemapMode,
    /// The distribution view's box, as last laid out.
    pub treemap_area: Rc<Cell<Size<Pixels>>>,
    /// The block under the pointer, by its panel and key: kept by the block's
    /// own hover, so that it survives a sample reordering the blocks.
    pub treemap_hovered: Rc<RefCell<Option<String>>>,
    /// The order of each list page, the process list's among them.
    pub sorts: tables::Sorts,
    pub query: String,
    pub queries: HashMap<Page, String>,
    pub search: Entity<InputState>,
    pub composing: Option<type_search::ComposedSearch>,
    pub expanded: HashSet<String>,
    pub tree_expanded: HashSet<String>,
    pub sections: HashSet<String>,
    /// Folded user groups of the process list (`collapsedUsers`).
    pub user_folds: HashSet<String>,
    pub rows: Arc<Vec<Row>>,
    pub rows_epoch: u64,
    /// The latest sample arrived while the main process table was hidden.
    pub rows_deferred: bool,
    /// Process list as automatic column widths measure it (`tables::WidthRows`).
    pub width_rows: Option<tables::WidthRows>,
    /// A build of `width_rows` is under way off the UI thread.
    pub width_pending: bool,
    /// Full process page height, independent of whether the overview band
    /// exists; `None` until the page area was first laid out.
    pub page_height: Rc<Cell<Option<Pixels>>>,
    pub regular_chrome: Rc<Cell<Option<ProcessChromeMeasurement>>>,
    pub selected: HashMap<Page, String>,
    /// Process rows picked together with the selected one (`picks`).
    pub picks: argus_view_logic::selection::Picks,
    /// A row that can still receive the second press of a double click.
    pub details_hold: Option<row_click::DetailsHold>,
    /// The outgoing pane's content during a close, never a selection.
    pub closing_details: Option<String>,
    pub details_mode: DetailsMode,
    /// The row whose details were asked for while the pane is hidden: the
    /// pane shows while it stays selected, without changing the saved mode.
    pub details_peek: Option<String>,
    pub details_width: f32,
    /// What the details pane's overview of the machine showed when a sample
    /// last drew it (`Desktop::details_follow_sample`).
    pub overview_seen: Cell<Option<u64>>,
    /// The sample each running process first appeared in; 0 for those present at start.
    pub first_seen: HashMap<Arc<str>, u64>,
    pub leaks: Arc<leaks::LeakAnnotations>,
    pub icons: RefCell<process_icons::ProcessIcons>,
    /// Whether the crosshair window picker is currently held down / targeting.
    pub picking_window: bool,
    /// Picked `(pid, create_time)` awaiting the next sample before revealing.
    pub pending_window_pick: Option<(u64, Option<i64>)>,
}

impl ProcessPageState {
    /// Whether the search box narrows the list: it names at least one term
    /// (`a|b`), not just separators or spaces.
    pub fn searching(&self) -> bool {
        !argus_view_logic::search_fold::is_blank(&self.query)
    }
}

/// Secondary list pages state: services, startup entries, and network connections.
pub(in crate::frontend) struct NetworkListState {
    pub services: Option<lists::ServiceList>,
    pub startup: Option<Arc<Vec<Arc<argus_core::startup::StartupItem>>>>,
    /// Connection list as last read, shared with row builds off the UI thread.
    pub connections: Option<Arc<Vec<Arc<argus_core::connections::Connection>>>>,
    /// Precomputed `(listen, established, udp)` counts for the Network page footer.
    pub connection_counts: (usize, usize, usize),
    /// Reads of the connection list that changed it.
    pub connections_read: u64,
    /// Owners of the connections in the current snapshot, and how often they changed.
    pub owners: Arc<lists::Owners>,
    pub owners_read: u64,
    /// The sample and list read the owners were last taken from.
    pub owners_sequence: Option<(u64, u64)>,
    /// How the connection list shows: every connection on its own, or
    /// gathered under their programs, of which `connection_folds` are opened.
    pub connection_view: ConnectionView,
    pub connection_folds: HashSet<String>,
    /// Network page rows as last built, shown or not.
    pub connection_rows: Option<lists::ConnectionRows>,
    /// Latest connection build; stale builds are dropped.
    pub connection_build: u64,
    /// Inputs for the connection build in progress, if any.
    pub connection_building: Option<lists::ConnectionInputs>,
}

/// Performance, vitals, and history/watch page state.
pub(in crate::frontend) struct PerformanceState {
    pub device: String,
    pub cpu_mode: CpuMode,
    pub cpu_page: DevicePage,
    pub disk_page: DevicePage,
    /// Network adapter page: ordinary charts or the port topology canvas.
    pub network_topology: bool,
    pub topology_layout: argus_core::network_topology::TopologyLayout,
    pub topology_selected: HashSet<String>,
    pub topology_drag: Option<TopologyDrag>,
    pub topology_marquee: Option<TopologyMarquee>,
    pub topology_scroll: ScrollHandle,
    pub topology_series: argus_view_logic::network_topology::RecentTopologySeries,
    /// Wireshark detection, loaded capture summary and analysis panel tab.
    pub network_analysis: NetworkAnalysisState,
    /// Third-party firewall detection and the firewall center card.
    pub firewall_center: FirewallCenterState,
    /// Whether SMART raw values display in hexadecimal rather than decimal.
    pub disk_raw_hex: bool,
    /// Currently open disk details subpage, if one is open.
    pub disk_details_open: Option<DiskDetailsOpen>,
    pub sidebar_width: f32,
    /// Viewport height less performance card content height, as last laid out.
    pub card_chrome: Rc<Cell<Option<Pixels>>>,
    pub device_scroll: ScrollHandle,
    pub grid_bounds: RefCell<HashMap<String, Bounds<Pixels>>>,
    /// Room the logical processors grid last had before scrolling, and visible height below top.
    pub core_grid_size: Rc<Cell<(Size<Pixels>, Pixels)>>,
    pub core_columns: Cell<usize>,
    pub core_caption: Cell<model::CoreCaption>,
    /// Kind of reading or individual reading dragged on Components to arrange a monitor.
    pub readings_order: reorder::Reorder,
    /// The history subpage shown, the system's or the observation's
    /// (`HistoryState::source`).
    pub history: pages::history::HistoryState,
    /// Inactive history subpage (system or watch) preserved across switches.
    pub history_parked: pages::history::HistoryState,
    pub history_glide_queued: bool,
    pub history_pixel_timer: Option<Task<()>>,
    /// Where the history is about to move, while its card asks: an empty
    /// path for the default folder.
    pub history_move_to: Option<String>,
    /// Whether the records move along with it.
    pub history_move_records: bool,
    /// Why the process watch's last status query failed.
    pub watch_error: Option<String>,
    /// Counts the watch actions sent, so that the answer to an earlier one
    /// is dropped; none until the first.
    pub watch_generation: Option<u64>,
    /// When the watch was last asked for its status, Unix ms.
    pub watch_query_at: Option<i64>,
    /// Where the About page left room for the hundred dots (`hundred`).
    pub hundred_place: Rc<RefCell<hundred::Place>>,
}

/// State of the offline network analysis card: optional Wireshark integration
/// plus the last parsed capture. Parsing never produces topology edges.
#[derive(Default)]
pub(in crate::frontend) struct NetworkAnalysisState {
    pub expanded: bool,
    /// Detection runs once per page lifetime unless the user retries.
    pub detect_attempted: bool,
    pub detecting: bool,
    pub install: Option<argus_core::network_analysis::WiresharkInstall>,
    pub file_path: Option<std::path::PathBuf>,
    pub file_name: Option<String>,
    pub summary: Option<argus_core::network_analysis::CaptureSummary>,
    pub tab: NetworkAnalysisTab,
    pub loading: bool,
    /// Technical parse/launch error text; shown verbatim in the card.
    pub error: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub(in crate::frontend) enum NetworkAnalysisTab {
    #[default]
    Packets,
    Conversations,
}

/// State of the firewall center card: read-only OS-fact detection of the
/// built-in and registered third-party firewalls. Rule writes stay disabled
/// until the privileged service channel is implemented.
#[derive(Default)]
pub(in crate::frontend) struct FirewallCenterState {
    pub expanded: bool,
    /// Detection runs once per page lifetime unless the user refreshes.
    pub detect_attempted: bool,
    pub detecting: bool,
    pub products: Vec<argus_core::firewall_center::FirewallProduct>,
    /// Launch/open errors only; detection itself degrades to empty inputs.
    pub error: Option<String>,
}

#[derive(Clone, Debug)]
pub(in crate::frontend) struct TopologyDrag {
    pub start: Point<Pixels>,
    pub origins: Vec<(String, f64, f64)>,
}

#[derive(Clone, Copy, Debug)]
pub(in crate::frontend) struct TopologyMarquee {
    pub start: Point<Pixels>,
    pub end: Point<Pixels>,
}

/// What a fixture run keeps in place of an effect on the system, or is told
/// in place of the system's state. The layout report reads it; the interface
/// itself only `disk_reads_held`.
#[derive(Default)]
pub(in crate::frontend) struct FixtureTrace {
    /// The diagnostic summary a copy would have put on the clipboard.
    pub diagnostic_copy: Option<String>,
    /// What any other copy would have put there (`Desktop::copy_text`).
    pub last_copy: Option<String>,
    /// The CSV an export would have written, with its suggested name.
    pub table_csv: Option<Value>,
    /// The configuration JSON an export or import would have written or read.
    pub config_transfer: Option<Value>,
    /// The last command a fixture did not carry out, with its arguments.
    pub skipped_request: Option<Value>,
    /// The last process watch action sent.
    pub watch_action: Option<Value>,
    /// Stands in for `disk_reads::held` (the `diskReadsHeld` test control).
    pub disk_reads_held: bool,
}

/// Retained chart runtime: timeline, sensor masks, clocks, sprites, and active transforms.
pub(in crate::frontend) struct ChartRuntime {
    pub timeline: model::Timeline,
    pub sensor_layout: model::SensorFieldMask,
    pub clock: Rc<RefCell<motion::Clock>>,
    pub entries: RefCell<HashMap<String, charts::ChartEntry>>,
    pub preview_count: Cell<usize>,
    pub layer: Option<Entity<charts::ChartLayer>>,
    pub active: Rc<RefCell<HashSet<String>>>,
    pub placements: charts::Placements,
    /// Entering page offset followed by the retained chart layer.
    pub page_shift: Rc<Cell<Point<Pixels>>>,
    /// Details pane drawn motion, shared with its charts (`details_pane`).
    pub pane_motion: Rc<RefCell<charts::PaneMotion>>,
    /// Shared entrance slide for device content and separately painted plots.
    pub slide: Option<charts::DeviceSlide>,
    /// Whether charts being built draw captions inside the frame (short performance card).
    pub captions_inside: Rc<Cell<bool>>,
    /// Stack of active live transforms around charts being built (`shift::live`).
    pub lives: Rc<RefCell<Vec<charts::Live>>>,
    /// Animations of live transforms stepped by the chart layer every frame.
    pub live_motions: Rc<shift::LiveMotions>,
    pub tick_queued: bool,
    pub frame: u64,
}

/// Table chrome state: mounted table entities, list handle, column filters, tips, and touch.
pub(in crate::frontend) struct TableChromeState {
    pub table: Option<Entity<gpui_kit::component::table::TableState<tables::NativeTable>>>,
    pub table_frame: Option<Entity<tables::TableFrame>>,
    pub tables: HashMap<Page, TablePair>,
    pub list: ListState,
    /// Column filters in force by preference key (`tables::ColumnFilter`).
    pub filters: HashMap<&'static str, String>,
    pub pointer_in_table: bool,
    pub held_order: bool,
    /// The row to bring into view, how, and whether by gliding there, once
    /// the table shows the selection (`Desktop::bring_into_view`).
    pub reveal: Option<(String, ScrollStrategy, bool)>,
    pub horizontal: f32,
    pub header_bounds: Rc<RefCell<HashMap<String, Bounds<Pixels>>>>,
    /// Table item under a touch contact, retained while live rows reorder.
    pub touch: Rc<RefCell<Option<tables::touch::Target>>>,
    /// Hover hints on table cells and their floating overlay layer.
    pub tips: tips::Tips,
    pub tip_layer: Entity<tips::TipLayer>,
}

/// Window navigation, layout regions, rails, scale/font/palette, and control motions.
pub(in crate::frontend) struct NavigationChromeState {
    pub palette: Palette,
    pub ui_scale: u32,
    pub font_size: u32,
    pub page: Page,
    pub page_epoch: u64,
    /// Where the last page change came from: -1, 0 (start-up), or 1.
    pub page_direction: f32,
    pub page_switched: Instant,
    pub page_enter_pending: bool,
    /// Set while an entering page frame only measures layout (`hold_entrance`).
    pub page_unseen: Rc<Cell<bool>>,
    /// Deferred desktop render / connection build waiting for entrance end.
    pub entrance_queued: bool,
    pub render_count: Rc<Cell<u64>>,
    pub regions: regions::Regions,
    pub nav_top: bool,
    pub nav_expanded: bool,
    pub nav_width: f32,
    pub mark: Cell<widgets::NavMark>,
    pub navigation_regions: Rc<RefCell<[Bounds<Pixels>; PAGES.len() + 1]>>,
    /// Title row's brand, search box, and the row itself.
    pub toolbar_regions: Rc<RefCell<[Bounds<Pixels>; 3]>>,
    /// Page bar's end controls, the bar, and its drag stretch.
    pub bar_regions: Rc<RefCell<[Bounds<Pixels>; 3]>>,
    /// Set while the page bar searches for a compact level that fits.
    pub bar_settling: Rc<Cell<bool>>,
    pub toolbar_fit: RefCell<widgets::ToolbarFit>,
    /// Narrowest search box: placeholder, text size, and width (`Desktop::search_fit`).
    pub search_fit: RefCell<Option<(String, Pixels, Pixels)>>,
    pub settings_rail: pages::section_rail::SectionRail,
    pub components_rail: pages::section_rail::SectionRail,
    pub about_scroll: ScrollHandle,
    pub focus: FocusHandle,
    pub widget_focus: RefCell<HashMap<SharedString, FocusHandle>>,
    pub drag: Option<(String, Point<Pixels>, f32)>,
    pub anchors: Rc<RefCell<HashMap<SharedString, Bounds<Pixels>>>>,
    pub icon_motions: icon_motion::IconMotions,
    /// Segmented controls: where each selection was and is `(x, width)`.
    pub slides: Rc<RefCell<HashMap<SharedString, widgets::Slide>>>,
    /// Link cards easing between rest, hover, and press.
    pub lifts: HashMap<&'static str, widgets::Lift>,
    /// Where a test's pointer gesture began (`pointer` test control).
    pub gesture_origin: Cell<Option<Point<Pixels>>>,
    pub system_motion: Option<bool>,
    pub ticks: u64,
    pub located: Option<(String, Instant)>,
    /// Whether the settings card of the marks beside names shows its switches.
    pub name_marks_open: bool,
    pub focus_rule: Option<(String, Instant)>,
    /// Page epoch when the About page last polled privileged service status.
    pub about_epoch: Option<u64>,
    /// A check for updates asked for on the About page, followed until its
    /// outcome is told.
    pub update_check: pages::UpdateCheck,
    /// Page epoch when Settings last polled history usage and taskmgr status.
    pub settings_epoch: Option<u64>,
}

/// Overlay, menu, dialog, toast, form, busy/error card, and workflow draft state.
#[derive(Default)]
pub(in crate::frontend) struct OverlayModalState {
    pub popup: Option<menus::Popup>,
    /// Control whose menu a press closed, and when (`menu_just_shut`).
    pub menu_shut: Option<(String, Instant)>,
    pub select: Option<widgets::OpenSelect>,
    pub select_leaving: Option<(widgets::OpenSelect, Instant)>,
    pub modal: Option<dialogs::Modal>,
    /// Dialogs stacked beneath `modal`, bottom first.
    pub below: Vec<dialogs::Modal>,
    pub modal_seq: u64,
    /// Dialogs waiting for onboarding to close.
    pub queued: Vec<(dialogs::ModalKind, Value)>,
    /// The full-window dim shared by the dialog stack.
    pub scrim: Rc<dialogs::ScrimState>,
    pub scrim_view: Option<Entity<dialogs::Scrim>>,
    /// Measured body/footer heights per `(modal_id, slot)`.
    pub dialog_parts: Rc<RefCell<HashMap<(u64, u8), Pixels>>>,
    pub dialog_frames: RefCell<HashMap<u64, dialogs::DialogFrame>>,
    /// When each dialog was first drawn visible.
    pub dialog_shown: RefCell<HashMap<u64, Instant>>,
    /// Top dialog fading out: `(id, started_at, cancelled)`.
    pub dialog_leaving: Option<(u64, Instant, bool)>,
    pub dialog_follow: Option<Instant>,
    /// Release versions toggled opposite to their default open/closed fold state.
    pub release_folds: Vec<String>,
    pub release_heights: Rc<RefCell<HashMap<SharedString, Pixels>>>,
    pub release_hover: RefCell<Option<SharedString>>,
    pub toasts: Vec<widgets::Toast>,
    pub toast_seq: u64,
    pub star: star::State,
    pub portable_ready: Option<Instant>,
    pub welcome_checked: bool,
    /// Recovery notices wait for a visible window and any startup dialogs.
    pub recovery_checked: bool,
    /// The notice that the saved settings could not be read has been shown
    /// (`check_welcome`).
    pub unread_noticed: bool,
    /// Whether start-up noticed an older privileged service to offer updating once visible.
    pub offer_service: bool,
    pub administrator_announced: bool,
    pub order_drag: RefCell<Option<flip::Drag>>,
    pub order_flips: flip::Flips,
    pub forms: HashMap<String, Entity<InputState>>,
    pub inputs: HashMap<String, Entity<InputState>>,
    pub input_subscriptions: Vec<Subscription>,
    pub proxy_draft: Option<String>,
    pub spin: Option<widgets::Spin>,
    pub spin_hover: Option<(&'static str, bool)>,
    pub color_picker: Option<ColorPickerState>,
    pub hotkey: widgets::HotkeyCard,
    pub busy: HashSet<String>,
    pub file_picker: super::file_picker::Slot,
    /// Memory dumps being written, keyed by process instance (`pid:createTime`).
    pub dumps: HashMap<String, u64>,
    /// File-lock searches started.
    pub lock_searches: u64,
    pub inspector_generation: u64,
    pub inspector_table: Option<
        Entity<gpui_kit::component::table::TableState<super::dialogs::inspector::InspectionTable>>,
    >,
    /// Error messages surfaced on settings cards and inline controls.
    pub errors: HashMap<String, CardError>,
    /// Whether the active Explorer restart was triggered from file-lock detection.
    pub explorer_locker: bool,
    /// Pending "restarting Explorer" toast ID while the operation runs.
    pub explorer_toast: Option<u64>,
    /// Process display name for an in-flight file-locker kill confirmation.
    pub locker_end_name: Option<String>,
    /// User display name for an in-flight sign-out operation.
    pub sign_out_name: Option<String>,
    /// Whether the hotkey action in flight is disabling the global shortcut.
    pub hotkey_off: bool,
    /// Last requested privileged service action (`install`, `update`, `uninstall`, etc.).
    pub privilege_action: Option<argus_service::ManageServiceAction>,
    /// Last requested Task Manager replacement action (`enable` / `restore`).
    pub taskmgr_action: Option<argus_service::taskmgr::ManageTaskmgrAction>,
    /// Whether a damaged service registration warning toast was already shown this run.
    pub privilege_damage_noticed: bool,
    /// Whether an unexpected service stop warning toast was already shown this run.
    pub privilege_stop_noticed: bool,
    /// The service manager's answer, still to come, on whether the service
    /// stopped once the kernel sensors lost it (`Desktop::notice_service_stop`).
    pub privilege_stop_check: Option<smol::Task<bool>>,
    /// Sample timestamp when the last privileged service action finished.
    pub privilege_acted_at: Option<i64>,
    /// Imported preferences waiting for settings persistence before replacement.
    pub pending_import_prefs: Option<argus_app::preferences::Preferences>,
    /// Pre-import in-memory preferences kept for rollback if writing fails.
    pub import_prefs_backup: Option<argus_app::preferences::Preferences>,
    /// The installed families the font dialog lists.
    pub fonts: FontCatalog,
}

/// Which monitor colour field is being edited in the colour picker popover.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::frontend) enum ColorTarget {
    DesktopValue,
    TaskbarLabel,
    TaskbarValue,
}

/// Active mouse drag inside the colour picker popover.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::frontend) enum ColorDrag {
    Sv,
    Hue,
}

/// Open state and HSV working coordinates of the colour picker popover.
#[derive(Debug, Clone, Copy)]
pub(in crate::frontend) struct ColorPickerState {
    pub target: ColorTarget,
    pub hue: f32,
    pub sat: f32,
    pub val: f32,
    pub drag: Option<ColorDrag>,
    /// Whether the hex field has a user edit not yet submitted.
    pub hex_dirty: bool,
}

/// The installed font families the font dialog lists, read off the
/// interface's thread (`system_fonts::installed_families`) each time it opens;
/// the last list shows meanwhile, if it was read in the same language.
#[derive(Default)]
pub(in crate::frontend) struct FontCatalog {
    pub families: Option<(
        argus_core::i18n::Locale,
        Rc<Vec<argus_view_logic::fonts::Family>>,
    )>,
    pub reading: Option<Task<()>>,
    pub scroll: UniformListScrollHandle,
}

/// RAII guard that pops/truncates entries pushed onto `ChartRuntime::lives` on drop.
pub(in crate::frontend) struct ChartLivesGuard {
    lives: Rc<RefCell<Vec<charts::Live>>>,
    saved_len: usize,
}

impl ChartLivesGuard {
    /// Pushes one live transform onto `lives` and pops back to the prior length on drop.
    pub fn push(lives: &Rc<RefCell<Vec<charts::Live>>>, live: charts::Live) -> Self {
        let mut stack = lives.borrow_mut();
        let saved_len = stack.len();
        stack.push(live);
        drop(stack);
        Self {
            lives: Rc::clone(lives),
            saved_len,
        }
    }

    /// Extends `lives` with `pushed` and truncates back to the prior length on drop.
    pub fn extend(lives: &Rc<RefCell<Vec<charts::Live>>>, pushed: &[charts::Live]) -> Self {
        let mut stack = lives.borrow_mut();
        let saved_len = stack.len();
        stack.extend(pushed.iter().cloned());
        drop(stack);
        Self {
            lives: Rc::clone(lives),
            saved_len,
        }
    }
}

impl Drop for ChartLivesGuard {
    fn drop(&mut self) {
        self.lives.borrow_mut().truncate(self.saved_len);
    }
}

/// RAII guard that sets `ChartRuntime::captions_inside` and restores its previous flag on drop.
pub(in crate::frontend) struct CaptionsInsideGuard {
    flag: Rc<Cell<bool>>,
    previous: bool,
}

impl CaptionsInsideGuard {
    pub fn set(flag: &Rc<Cell<bool>>, inside: bool) -> Self {
        let previous = flag.replace(inside);
        Self {
            flag: Rc::clone(flag),
            previous,
        }
    }
}

impl Drop for CaptionsInsideGuard {
    fn drop(&mut self) {
        self.flag.set(self.previous);
    }
}

/// RAII guard that swaps `NavigationChromeState::render_count` for a nested region
/// render and restores the parent render count on drop.
pub(in crate::frontend) struct RenderCountGuard {
    count: Rc<Cell<u64>>,
    previous: u64,
}

impl RenderCountGuard {
    pub fn swap(count: &Rc<Cell<u64>>, next: u64) -> Self {
        let previous = count.replace(next);
        Self {
            count: Rc::clone(count),
            previous,
        }
    }
}

impl Drop for RenderCountGuard {
    fn drop(&mut self) {
        self.count.set(self.previous);
    }
}

/// Minimum delta in physical device pixels treated as a genuine layout change
/// across pre-paint measurement feedback observers.
pub(in crate::frontend) const MEASUREMENT_DEADBAND_PX: f32 = 1. / 64.;

/// Returns `true` when `previous` and `measured` differ by at least `1/64`
/// device pixel at `scale` (filtering fractional-DPI ULP alternation).
#[inline]
pub(in crate::frontend) fn measurement_changed(
    previous: Pixels,
    measured: Pixels,
    scale: f32,
) -> bool {
    (f32::from(measured - previous) * scale).abs() >= MEASUREMENT_DEADBAND_PX
}

/// Returns `true` when two `Size<Pixels>` measurements differ on either axis by
/// at least `1/64` device pixel at `scale`.
#[inline]
pub(in crate::frontend) fn size_changed(
    previous: Size<Pixels>,
    measured: Size<Pixels>,
    scale: f32,
) -> bool {
    measurement_changed(previous.width, measured.width, scale)
        || measurement_changed(previous.height, measured.height, scale)
}

/// Returns `true` when two `Bounds<Pixels>` measurements differ in origin or
/// size on any axis by at least `1/64` device pixel at `scale`.
#[inline]
pub(in crate::frontend) fn bounds_changed(
    previous: Bounds<Pixels>,
    measured: Bounds<Pixels>,
    scale: f32,
) -> bool {
    measurement_changed(previous.origin.x, measured.origin.x, scale)
        || measurement_changed(previous.origin.y, measured.origin.y, scale)
        || size_changed(previous.size, measured.size, scale)
}

#[cfg(test)]
mod tests {
    use super::{bounds_changed, measurement_changed, size_changed};
    use gpui_kit::gpui::{Bounds, point, px, size};

    #[test]
    fn deadband_filters_fractional_scale_ulp_jitter_but_accepts_real_changes() {
        for scale in [1., 1.25, 1.5, 1.75, 2.25, 3.] {
            let base = px(435.7143);
            let ulp_jitter = px(f32::from(base) + 0.000_06);
            assert!(!measurement_changed(base, ulp_jitter, scale));
            assert!(measurement_changed(base, base + px(0.25 / scale), scale));

            let prev_size = size(base, px(120.));
            assert!(!size_changed(prev_size, size(ulp_jitter, px(120.)), scale));
            assert!(size_changed(
                prev_size,
                size(base + px(0.25 / scale), px(120.)),
                scale
            ));

            let prev_bounds = Bounds::new(point(px(12.25), base), prev_size);
            let jitter_bounds =
                Bounds::new(point(px(12.25), ulp_jitter), size(ulp_jitter, px(120.)));
            assert!(!bounds_changed(prev_bounds, jitter_bounds, scale));
            let moved_bounds = Bounds::new(
                point(px(12.25) + px(0.25 / scale), base),
                size(base, px(120.)),
            );
            assert!(bounds_changed(prev_bounds, moved_bounds, scale));
        }
    }
}
