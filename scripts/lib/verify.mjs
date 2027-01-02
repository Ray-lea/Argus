// Which checks a set of changed files calls for (scripts/verify.mjs): the
// "验证范围与频率" table of AGENTS.md as rules from paths to commands. Pure,
// so that the plan for given files can be tested.
import { CRATES } from "./module-cycles.mjs";

/** Locale-tagged environment of Rust tests, as CI runs them (English Windows). */
const TEST_ENV = { ARGUS_LOCALE: "en-US" };
const RUST_TARGET = ["--target-dir", "target/rust-analyzer"];

/**
 * The packages held to compile off Windows (docs/development/build.md): the
 * plugin format, the domain model, the interface's logic outside GPUI and the
 * use cases. A change to any of them lints them all for a macOS target, since
 * the later ones depend on the first (`pnpm check:portable`, a step of check.yml).
 */
export const PORTABLE_PACKAGES = ["argus-plugin", "argus-core", "argus-view-logic", "argus-app"];
const PORTABLE_TARGET = "aarch64-apple-darwin";
const PORTABLE_CLIPPY = ["clippy", "--locked", "--target", PORTABLE_TARGET, ...PORTABLE_PACKAGES.flatMap((p) => ["-p", p]), ...RUST_TARGET, "--", "-D", "warnings"];

/**
 * Step files (tools/window-probe/steps) to run when a source file changes,
 * by path. A frontend file no rule names falls back to `localization`, which
 * passes every page. Every step file is named by at least one rule
 * (scripts/tests/verify.test.mjs).
 */
export const STEP_RULES = [
  [/^(src-gpui\/src\/frontend\/pages\/performance\/memory_details(?:\/sensors)?|crates\/argus-service\/src\/sensors\/(?:cpu\/memory\/(?:amd|intel|mod|thermal)|memory)|crates\/argus-core\/src\/hardware\/memory)\.rs$/, ["memory-sensors", "hardware-support-disks"]],
  [/^(src-gpui\/src\/frontend\/(charts\/composition|pages\/performance\/(memory|engines|memory_details|gpu_details))|crates\/argus-core\/src\/hardware\/(memory|gpu_details|gpu|nvml\/details|vendor_gpu\/adl|vendor_gpu\/igcl\/telemetry))\.rs$/, ["hardware-details"]],
  [/^src-gpui\/src\/frontend\/dialogs\/inspector(?:\.rs$|\/)|^crates\/argus-view-logic\/src\/inspector\.rs$/, ["process-inspector"]],
  [/^src-gpui\/src\/frontend\/pages\/about(?:\.rs$|\/)/, ["about-links", "about-scroll", "about-update-check", "diagnostic-summary"]],
  [/^src-gpui\/src\/frontend\/diagnostic_summary\.rs$/, ["diagnostic-summary"]],
  [/^src-gpui\/src\/frontend\/(hardware_support|dialogs\/support_report)\.rs$|^crates\/(argus-core\/src\/hardware\/support|argus-view-logic\/src\/hardware_report(?:\/feedback)?)\.rs$/, ["hardware-support", "hardware-support-disks", "hardware-feedback"]],
  [/^src-gpui\/src\/frontend\/pages\/(history|watch)\/|^crates\/argus-view-logic\/src\/history_series\.rs$/, ["history-page", "history-menus", "history-picker"]],
  [/^src-gpui\/src\/frontend\/pages\/history\/(?!picker|settings)|^crates\/argus-view-logic\/src\/history_(presets|series)\.rs$/, ["history-presets", "history-presets-many", "history-lanes", "history-watch"]],
  [/^src-gpui\/src\/frontend\/pages\/history\/(mod|navigator|lanes\/(column|recording))\.rs$/, ["history-recording-off"]],
  [/^src-gpui\/src\/frontend\/(pages\/history\/(mod|readings|state)|pages\/performance\/rail_view|monitors)\.rs$|^crates\/(argus-core\/src\/history\/mod|argus-view-logic\/src\/monitor_projection)\.rs$/, ["gpu-numbering"]],
  [/^src-gpui\/src\/frontend\/(pages\/(history\/readings|performance\/battery_npu|vitals|components)|tray|monitors|columns)\.rs$|^crates\/(argus-core\/src\/(gpu_process|hardware\/(npu(?:\/memory)?|gpu\/metadata)|monitors|history\/catalog)|argus-view-logic\/src\/(monitor_projection|reading_card|columns))\.rs$/, ["npu"]],
  // What the history page draws while it slides in.
  [/^src-gpui\/src\/frontend\/(pages\/history\/(axes|mod|state|lanes\/(column|mod))|widgets)\.rs$/, ["history-enter"]],
  [/^src-gpui\/src\/frontend\/pages\/history\/settings\.rs$/, ["history-settings", "setting-folds"]],
  [/^src-gpui\/src\/frontend\/pages\/performance\/disk_details|^crates\/argus-view-logic\/src\/disk_health_sheet\.rs$/, ["disk-details-layout", "disk-details-held", "disk-counters-unavailable"]],
  [/^(src-gpui\/src\/frontend\/pages\/performance\/disk_details|crates\/argus-core\/src\/hardware\/disk_details)(?:\.rs$|\/)/, ["hardware-support-disks"]],
  [/^src-gpui\/src\/disk_reads\.rs$|^crates\/argus-app\/src\/read_marker\.rs$/, ["disk-details-held"]],
  [/^src-gpui\/src\/frontend\/pages\/performance/, ["performance-menus", "cpu-cores", "device-order", "device-drag-scroll", "gpu-low-power"]],
  [/^src-gpui\/src\/frontend\/(pages\/performance\/(app_card|rail_view)|tray\/detail)\.rs$|^crates\/argus-view-logic\/src\/reading_card\.rs$/, ["device-apps"]],
  [/^src-gpui\/src\/frontend\/pages\/performance\/app_card\.rs$/, ["touch-input"]],
  [/^src-gpui\/src\/frontend\/(charts|gpu_usage|hundred)|^crates\/argus-view-logic\/src\/(gpu_usage|rate_scale)\.rs$/, ["performance-menus", "cpu-cores", "gpu-low-power", "desk-live"]],
  [/^src-gpui\/src\/frontend\/pages\/(settings\/|section_rail\.rs$)/, ["section-rail", "setting-folds", "service-damaged", "hardware-acceleration", "history-settings"]],
  // Links from other pages open settings at one card.
  [/^src-gpui\/src\/frontend(\/(backend|pages|pages\/(settings\/(mod|cards)|section_rail)))?\.rs$/, ["history-setting-links", "leak-alerts"]],
  [/^src-gpui\/src\/frontend\/pages\/history\/(mod|table)\.rs$/, ["history-setting-links"]],
  [/^src-gpui\/src\/frontend\/pages\/settings\/data\.rs$/, ["byte-units"]],
  [/^src-gpui\/src\/frontend\/pages\/settings\/ai\.rs$/, ["ai-access"]],
  [/^src-gpui\/src\/(frontend\/pages\/settings\/(plugins|language)|language_plugins|catalog)\.rs$|^crates\/(argus-app\/src\/plugins(\.rs$|\/)|argus-plugin\/src\/|argus-view-logic\/src\/(plugins|catalog)\.rs$)|^resources\/plugin-policy\.json$/, ["language-plugin", "language-plugin-recovery", "language-plugin-missing"]],
  [/^src-gpui\/src\/frontend\/pages\/settings\/transfer\.rs$|^crates\/argus-app\/src\/settings\/transfer\.rs$|^src-gpui\/src\/restart\.rs$/, ["config-transfer"]],
  [/^src-gpui\/src\/frontend\/(pages\/settings\/fonts|theme|appearance)\.rs$|^src-gpui\/src\/platform\/fonts\.rs$|^crates\/argus-view-logic\/src\/fonts\.rs$/, ["font-family", "taskbar-font"]],
  [/^src-gpui\/src\/frontend\/pages\/components(?:\.rs$|\/(?!thresholds\.rs$))/, ["monitor-editor", "tray-icon", "tray-hide", "tray-card-hints", "setting-folds", "section-rail", "tray-flyouts", "thresholds"]],
  // The window that edits a monitor: its frame and preview, then its pages.
  [/^src-gpui\/src\/frontend\/monitor_editor(\.rs$|\/(parts|stage)\.rs$)/, ["monitor-editor", "monitor-stage", "monitor-groups", "monitor-looks", "monitor-spacing", "monitor-metrics", "monitor-order", "monitors", "monitor-display", "sensor-metrics", "desk-looks", "desk-tiles-settings", "taskbar-format", "taskbar-names", "taskbar-swap", "taskbar-font", "taskbar-offset"]],
  [/^src-gpui\/src\/frontend\/tool_window\.rs$/, ["rules-window", "monitor-editor"]],
  [/^src-gpui\/src\/frontend\/monitor_editor\/home\.rs$/, ["monitor-editor", "monitor-stage", "monitor-metrics", "monitor-spacing"]],
  // What is done on the preview itself.
  [/^src-gpui\/src\/frontend\/monitor_editor\/(card|history|tour)\.rs$|^crates\/argus-view-logic\/src\/(monitor_seams|reading_sets)\.rs$/, ["monitor-stage", "monitor-groups"]],
  [/^src-gpui\/src\/frontend\/monitor_editor\/(arrange|board)\.rs$|^crates\/argus-view-logic\/src\/monitor_(drop|groups)\.rs$|^crates\/argus-core\/src\/monitors\/groups\.rs$/, ["monitor-groups", "monitor-order", "monitor-stage"]],
  [/^src-gpui\/src\/frontend\/monitor_editor\/content\.rs$/, ["monitor-editor", "monitor-stage", "monitor-groups", "monitor-metrics", "monitor-order", "sensor-metrics", "desk-tiles-settings", "taskbar-names", "taskbar-swap"]],
  // What a monitor, its groups and its readings look like, and what is kept of it.
  [/^src-gpui\/src\/frontend\/monitor_editor\/(dress|looks|pictures)\.rs$|^crates\/argus-core\/src\/monitors\/look\.rs$|^crates\/argus-view-logic\/src\/taskbar_layout\/dress\.rs$/, ["monitor-looks", "desk-tiles-settings", "monitor-spacing"]],
  [/^src-gpui\/src\/frontend\/monitor_editor\/names\.rs$/, ["taskbar-names", "desk-tiles-settings"]],
  [/^src-gpui\/src\/frontend\/monitor_editor\/look\.rs$/, ["monitor-editor", "monitor-spacing", "desk-looks", "desk-color-upgrade", "desk-tiles-settings"]],
  // The page of a monitor's gaps, and how they are saved.
  [/^src-gpui\/src\/frontend\/monitor_editor\/spacing\.rs$|^crates\/argus-core\/src\/monitors\/spacing\.rs$/, ["monitor-spacing"]],
  [/^src-gpui\/src\/frontend\/monitor_editor\/bar\.rs$/, ["monitor-editor", "monitor-spacing", "monitors", "monitor-display"]],
  [/^src-gpui\/src\/frontend\/monitor_editor\/font\.rs$/, ["taskbar-font", "monitor-looks"]],
  [/^src-gpui\/src\/frontend\/monitor_editor\/color_picker\.rs$/, ["monitors", "monitor-looks", "desk-looks", "taskbar-font"]],
  // The taskbar monitor's offset: its row in the editor, and where the
  // monitor lies in its room.
  [/^src-gpui\/src\/frontend\/monitor_editor\/offset\.rs$|^src-gpui\/src\/shell\/taskbar\/(offset|classic|classic_tests)\.rs$/, ["taskbar-offset", "taskbar-overflow", "taskbar-adjust"]],
  [/^src-gpui\/src\/frontend\/tray\/adjust\.rs$|^src-gpui\/src\/shell\/taskbar\/adjust\.rs$/, ["taskbar-adjust"]],
  [/^src-gpui\/src\/frontend\/pages\/components\/thresholds\.rs$|^crates\/argus-view-logic\/src\/heat\.rs$/, ["thresholds", "sensor-metrics", "monitors"]],
  [/^src-gpui\/src\/frontend\/monitor_editor\/value_format\.rs$|^crates\/argus-view-logic\/src\/value_format\.rs$/, ["taskbar-format", "monitors"]],
  [/^src-gpui\/src\/frontend\/pages\/vitals(\.rs$|\/)|^crates\/argus-view-logic\/src\/vitals\.rs$/, ["vitals-visibility", "vitals-resize"]],
  [/^src-gpui\/src\/frontend\/(splitter|layout|pages\/details|pages\/performance\/(rail_view|engines))\.rs$/, ["panel-reset"]],
  [/^src-gpui\/src\/frontend\/pages\/details/, ["process-copy", "process-facts", "process-counters", "power-columns", "process-selection", "details-peek", "overview-tips", "process-network-loopback"]],
  [/^src-gpui\/src\/frontend\/picks\.rs$|^crates\/argus-view-logic\/src\/selection\.rs$/, ["process-selection", "process-window-rows", "treemap-picks"]],
  [/^src-gpui\/src\/frontend\/(row_click|fade|backend|pages\/details|tables\/(delegate|view))\.rs$/, ["process-row-click", "process-copy", "details-peek", "details-fade", "details-leave"]],
  [/^src-gpui\/src\/frontend\/(tables|plain)/, ["table-rows", "list-click-keys", "list-columns", "column-widths", "column-widths-stable", "column-totals", "process-network-loopback", "process-groups", "startup-tasks"]],
  [/^src-gpui\/src\/frontend\/(tables\/view|scrollbar)\.rs$/, ["empty-list-navigation", "table-scrollbars"]],
  [/^src-gpui\/src\/frontend\/(pages\/history\/table|scrollbar)\.rs$/, ["history-table-scroll"]],
  [/^src-gpui\/src\/frontend\/(pages\/history\/table|tables\/(rows|view))\.rs$|^crates\/argus-view-logic\/src\/held_order\.rs$/, ["history-order-held"]],
  [/^src-gpui\/src\/frontend\/(pages\/history\/(table|mod|bar|state)|pages\/history\/lanes\/header|widgets)\.rs$/, ["history-table-select"]],
  [/^src-gpui\/src\/frontend\/tables\/touch\.rs$/, ["touch-input"]],
  // The mark under an app's icon and the type column's cells.
  [/^src-gpui\/src\/frontend\/tables\/(cells|schema|widths)\.rs$/, ["process-app-marker"]],
  [/^src-gpui\/src\/frontend\/tables\/export\.rs$|^src-gpui\/src\/frontend\/list_copy\.rs$/, ["table-csv", "process-copy"]],
  [/^src-gpui\/src\/frontend\/columns|^crates\/argus-view-logic\/src\/columns\.rs$/, ["list-columns", "column-drag", "process-facts", "process-counters", "power-columns", "header-menu", "process-no-gpu", "process-app-marker", "process-network-slots", "process-network-loopback", "process-cores-column"]],
  [/^src-gpui\/src\/frontend\/menus(\.rs$|\/)/, ["header-menu", "performance-menus", "history-menus", "process-tree", "process-dump", "process-copy", "process-window", "process-window-rows", "process-menu-overflow", "process-priority", "process-selection", "process-suspend"]],
  [/^src-gpui\/src\/platform\/collation\.rs$/, ["process-groups", "process-selection", "process-copy", "details-peek"]],
  [/^src-gpui\/src\/frontend\/(lists|collation|type_search)\.rs$|^crates\/argus-view-logic\/src\/collation\.rs$/, ["process-tree", "process-groups", "process-order-held", "process-visibility"]],
  [/^src-gpui\/src\/frontend\/lists\.rs$/, ["connection-rows"]],
  [/^src-gpui\/src\/frontend\/(users|visibility)\.rs$|^crates\/argus-view-logic\/src\/visibility\.rs$/, ["process-users", "process-visibility"]],
  [/^src-gpui\/src\/frontend\/process_types\.rs$|^crates\/argus-view-logic\/src\/model\/type_grouping\.rs$/, ["process-type-groups"]],
  [/^src-gpui\/src\/frontend\/featured\.rs$|^crates\/argus-view-logic\/src\/(featured|search_fold)\.rs$/, ["process-featured"]],
  [/^src-gpui\/src\/frontend\/sensor_hint\.rs$|^crates\/argus-view-logic\/src\/sensor_gap\.rs$/, ["cpu-cores", "sensor-metrics", "taskbar-detail", "taskbar-format"]],
  [/^src-gpui\/src\/frontend\/(monitors|tray\/monitor)|^src-gpui\/src\/shell\/((desk|displays|gdi_icon|pixels)\.rs$|taskbar(\.rs$|\/(?!(offset|classic|classic_tests|adjust)\.rs$))|taskbar_draw(\.rs$|\/))|^crates\/argus-view-logic\/src\/(taskbar_layout(\.rs$|\/)|(monitor_projection|desk_blocks|desk_spacing)\.rs$)/, ["monitors", "monitor-display", "monitor-order", "monitor-metrics", "sensor-metrics", "monitor-vertical", "monitor-spacing", "desk-looks", "desk-start", "desk-live", "desk-strip", "desk-tiles", "desk-tiles-live", "desk-tiles-settings", "taskbar-format", "taskbar-names", "taskbar-swap", "taskbar-overflow", "taskbar-hover", "taskbar-font", "taskbar-offset", "taskbar-adjust", "desk-color-upgrade"]],
  // What lights up under the pointer on the taskbar monitor: only a reading
  // with a card, or the mark.
  [/^crates\/argus-view-logic\/src\/reading_card\.rs$/, ["taskbar-hover"]],
  [/^src-gpui\/src\/frontend\/tray|^src-gpui\/src\/shell(\.rs$|\/(tray|flyout|foreground|gdi_icon|main_wndproc|pixels))/, ["tray-flyouts", "tray-reopen", "tray-page", "tray-icon"]],
  // The hover card's hint setting is only controllable in a fixture plan.
  [/^src-gpui\/src\/frontend\/tray\.rs$/, ["tray-card-hints"]],
  // The cards that resting on the taskbar monitor opens: a reading's, and
  // the readings it has no room for.
  [/^src-gpui\/src\/frontend\/tray(\.rs$|\/detail\.rs$)|^src-gpui\/src\/shell\/(main_wndproc\.rs$|taskbar(\.rs$|\/(geometry|input|parts|surface)\.rs$))|^crates\/argus-view-logic\/src\/reading_card\.rs$/, ["taskbar-overflow", "taskbar-detail"]],
  // The card that resting on a group of the desktop monitor opens beside it.
  [/^src-gpui\/src\/frontend\/(tray(\.rs$|\/detail\.rs$)|monitors(\.rs$|\/desk(\.rs$|\/)))|^src-gpui\/src\/shell\/(desk(\.rs$|\/)|main_wndproc\.rs$)|^src-gpui\/src\/tray_anchor\.rs$|^crates\/argus-view-logic\/src\/(reading_card|monitor_projection|desk_blocks)\.rs$/, ["desk-detail"]],
  [/^src-gpui\/src\/errors\.rs$/, ["service-damaged", "criticality-unknown", "file-lock-layout", "error-help"]],
  // The way from an error to the guide's section on resolving it.
  [/^src-gpui\/src\/(help\.rs|frontend\/pages\/settings\/(cards|privilege|results)\.rs|frontend\/welcome\/onboarding\.rs)$/, ["error-help"]],
  [/^src-gpui\/src\/frontend\/caption\.rs$/, ["caption-buttons"]],
  [/^src-gpui\/src\/frontend\/dialogs\/file_lock\.rs$/, ["file-lock-layout"]],
  [/^src-gpui\/src\/frontend\/dialogs\/run_task\.rs$|^crates\/argus-app\/src\/tasks[/.]|^crates\/argus-view-logic\/src\/task_identity\.rs$/, ["run-task"]],
  [/^src-gpui\/src\/frontend\/dialogs\/process_actions\.rs$/, ["process-suspend", "criticality-unknown", "process-dump"]],
  [/^src-gpui\/src\/frontend\/dialogs\/service_actions\.rs$/, ["delete-entries"]],
  // The cores a process may use: the page of its menu and the picker.
  [/^src-gpui\/src\/frontend\/(cores\.rs|dialogs\/core_(picker|change)\.rs)$|^crates\/argus-view-logic\/src\/cores(\.rs$|\/)/, ["process-cores", "process-priority"]],
  // And where they are told: the column of the list and the details.
  [/^src-gpui\/src\/frontend\/(cores\.rs|tables\/(cells|display|schema|sorting|widths)\.rs|pages\/details(\/sheet)?\.rs)$|^crates\/argus-view-logic\/src\/cores(\.rs$|\/)/, ["process-cores-column"]],
  // The rules window; it draws the core picker's map too.
  [/^src-gpui\/src\/frontend\/(rules(\.rs$|\/)|pages\/settings\/rules\.rs$|dialogs\/core_picker\.rs$)|^crates\/(argus-view-logic\/src\/rules\.rs$|argus-core\/src\/rules(\.rs$|\/))/, ["rules-window"]],
  [/^src-gpui\/src\/frontend\/dialogs\/hide_tray\.rs$/, ["tray-hide"]],
  [/^src-gpui\/src\/frontend\/dialogs\/close_quit\.rs$|^src-gpui\/src\/shell\/main_wndproc\.rs$|^crates\/argus-app\/src\/settings\/closing\.rs$/, ["tray-close-quit"]],
  [/^src-gpui\/src\/(portable_cleanup\.rs$|frontend\/dialogs\/portable_cleanup\.rs$)|^crates\/argus-service\/src\/portable_cleanup\.rs$/, ["portable-cleanup"]],
  [/^src-gpui\/src\/frontend\/dialogs(\.rs$|\/(frame|scrim|toasts|outcomes|presence)\.rs$)/, ["localization"]],
  [/^src-gpui\/src\/frontend\/dialogs\/(frame|toasts)\.rs$/, ["toast-over-dialog"]],
  [/^src-gpui\/src\/frontend\/dialogs\/toasts\.rs$/, ["restore-notice"]],
  [/^src-gpui\/src\/frontend\/leaks\.rs$/, ["leak-alerts"]],
  [/^src-gpui\/src\/frontend\/star\.rs$/, ["star-reminder"]],
  [/^src-gpui\/src\/frontend\/(portable\.rs$|welcome(\.rs$|\/onboarding\.rs$))/, ["portable-notice", "onboarding-steps"]],
  [/^resources\/desktop\.json$|^locales\/[^/]+\/onboarding\.json$/, ["onboarding-steps"]],
  [/^src-gpui\/src\/frontend\/(release_notes\.rs$|welcome\/update_reader\.rs$)|^crates\/argus-view-logic\/src\/update_notice\.rs$/, ["update-reader", "about-update-check"]],
  [/^src-gpui\/src\/frontend\/(scrollbar|shift)\.rs$/, ["scale-scroll", "about-scroll"]],
  // The wheel's glide and how reduced motion turns it off.
  [/^vendor\/gpui\/src\/elements\/div\/(smooth_scroll|argus_glide)\.rs$|^src-gpui\/src\/frontend\/(charts|tables\/paging)\.rs$/, ["reduced-motion-scroll"]],
  // Where the pointer goes when it leaves the window.
  [/^vendor\/gpui_platform_windows\/src\/(events|pointer_leave)\.rs$/, ["process-order-held"]],
  [/^src-gpui\/src\/frontend\/(reorder|flip)\.rs$/, ["device-order", "device-drag-scroll", "monitor-order", "column-drag"]],
  [/^src-gpui\/src\/frontend\/(tips|icon_motion)\.rs$/, ["column-widths", "caption-buttons", "about-links"]],
  [/^src-gpui\/src\/frontend\/motion\.rs$|^src-gpui\/src\/window_motion/, ["window-motion", "vitals-visibility", "tray-reopen"]],
  [/^src-gpui\/src\/frontend\/(theme|appearance|assets)\.rs$/, ["localization", "backdrop-fallback", "caption-buttons"]],
  [/^src-gpui\/src\/frontend\/units\.rs$|^crates\/argus-view-logic\/src\/units\.rs$/, ["byte-units", "column-widths", "monitor-metrics", "vitals-visibility"]],
  [/^src-gpui\/src\/frontend\.rs$|^src-gpui\/src\/frontend\/(layout|pages|widgets|inline|state)\.rs$/, ["localization", "status-rate", "nav-icons", "window-picker"]],
  [/^(src-gpui\/src\/frontend\/layout|crates\/argus-view-logic\/src)\/status\.rs$/, ["status-rate"]],
  [/^src-gpui\/src\/window_picker\.rs$/, ["window-picker"]],
  [/^src-gpui\/src\/(window_state|platform\/)/, ["window-maximized-restore", "window-restore"]],
  [/^src-gpui\/src\/frontend\/(backend|command_backend)\.rs$/, ["localization", "process-order-held", "nav-icons"]],
  [/^src-gpui\/src\/frontend\/backend\.rs$/, ["empty-list-navigation", "list-click-keys", "service-type-ahead"]],
  [/^crates\/argus-view-logic\/src\/type_ahead\.rs$/, ["service-type-ahead"]],
  [/^src-gpui\/src\/frontend\/(backend\.rs$|pages\/(section_rail\.rs$|history\/(mod|table)\.rs$))|^crates\/argus-view-logic\/src\/page\.rs$/, ["search-shortcut"]],
  [/^src-gpui\/src\/frontend\/(search_suggest|lists)\.rs$|^crates\/argus-view-logic\/src\/(search_filter|search_fold)\.rs$/, ["structured-search", "search-shortcut", "process-search-command-line"]],
  [/^src-gpui\/src\/frontend\/(pages|layout)\.rs$|^src-gpui\/src\/frontend\/tables\/filters\.rs$/, ["reveal-filtered-service"]],
  // The more menu, its items checked by position.
  [/^src-gpui\/src\/frontend\/layout\.rs$/, ["table-csv", "history-menus"]],
  [/^src-gpui\/src\/frontend\/(tables\/(startup|rows|cells|view|delegate)|backend|test_control\/data)\.rs$/, ["startup-order"]],
  // The startup page's failure notices: the reason chosen in the backend and
  // its wording.
  [/^src-gpui\/src\/frontend\/backend\.rs$|^locales\/[^/]+\/startup\.json$/, ["startup-tasks", "delete-entries"]],
  // The startup page's location and user columns and their filters.
  [/^crates\/argus-view-logic\/src\/startup_place\.rs$/, ["startup-tasks", "table-csv"]],
  [/^crates\/argus-view-logic\/src\/model\/core_grid\.rs$/, ["cpu-cores"]],
  [/^crates\/argus-view-logic\/src\/model\/process_tree\.rs$/, ["process-tree"]],
  [/^crates\/argus-view-logic\/src\/model\/user_groups\.rs$/, ["process-users"]],
  [/^crates\/argus-view-logic\/src\/model\/(app_keys|process_rows)\.rs$/, ["process-groups", "process-facts", "process-counters", "power-columns", "process-window-rows", "process-search-command-line", "process-type-groups", "process-app-marker", "structured-search"]],
  // What counts as an app.
  [/^(crates\/argus-view-logic\/src|src-gpui\/src\/frontend)\/model\.rs$/, ["localization", "process-app-marker"]],
  [/^src-gpui\/src\/frontend\/treemap\.rs$|^crates\/argus-view-logic\/src\/treemap(?:\/|\.rs$)/, ["treemap", "treemap-hover-edge", "treemap-rtl", "treemap-picks", "details-leave"]],
  [/^crates\/argus-view-logic\/src\/model\/sensor_layout\.rs$/, ["performance-menus", "cpu-cores"]],
  [/^(src-gpui\/src\/frontend\/pages\/performance\/(telemetry|rail_view)|crates\/argus-view-logic\/src\/model\/sensor_layout)\.rs$/, ["cpu-sensors"]],
  [/^crates\/argus-view-logic\/src\/model\/timeline\.rs$/, ["performance-menus", "desk-live"]],
  // The rest of the interface's logic outside GPUI, as for a frontend file
  // no rule names.
  [/^crates\/argus-view-logic\/src\/(prefs|catalog|regional)\.rs$|^src-gpui\/src\/(catalog|regional)\.rs$/, ["localization"]],
  [/^crates\/argus-gpui\/src\//, ["localization", "table-rows"]],
  [/^locales\//, ["localization"]],
  [/^vendor\/gpui_renderer_d3d11\/src\/(device_fallback|adapter_selection|directx_devices)\.rs$|^vendor\/gpui_platform_windows\/src\/device_change\.rs$/, ["renderer-fallback", "hardware-acceleration"]],
  [/^vendor\/gpui_platform_windows\/src\/(frame_clock|vsync)\.rs$|^vendor\/gpui_renderer_d3d11\/src\/compositor_clock\.rs$/, ["compositor-clock-fallback"]],
  [/^vendor\/gpui\w*\/src\//, ["table-rows", "localization", "scale-scroll", "touch-input"]],
];

/** Workspace packages by folder (the tests hold it to Cargo.toml's members). */
export const RUST_PACKAGE_PATHS = {
  "crates/argus-core": "argus-core",
  "crates/argus-service": "argus-service",
  "crates/argus-app": "argus-app",
  "crates/argus-view-logic": "argus-view-logic",
  "crates/argus-gpui": "argus-gpui",
  "src-gpui": "argus",
  "tools/window-probe": "argus-window-probe",
  "tools/update-signer": "argus-update-signer",
  "crates/argus-update-signature": "argus-update-signature",
  "crates/argus-plugin": "argus-plugin",
  "tools/plugin-cli": "argus-plugin-cli",
  "crates/argus-fuzz": "argus-fuzz",
};

/** The workspace package a path belongs to, or null. */
export function packageOf(path, packages = RUST_PACKAGE_PATHS) {
  for (const [folder, name] of Object.entries(packages)) if (path === folder || path.startsWith(`${folder}/`)) return name;
  return null;
}

/** The step files a changed path calls for: its own name for a step file, the rules' otherwise. */
export function stepFilesFor(path) {
  const own = /^tools\/window-probe\/steps\/([\w-]+)\.json$/.exec(path);
  if (own) return own[1] === "known-failures" ? [] : [own[1]];
  const named = [...new Set(STEP_RULES.filter(([pattern]) => pattern.test(path)).flatMap(([, names]) => names))];
  if (named.length) return named;
  return /^src-gpui\/src\/frontend[/.]|^crates\/argus-view-logic\/src\//.test(path) ? ["localization"] : [];
}

const isRust = (path) => /\.rs$|(^|\/)Cargo\.toml$|^Cargo\.lock$|^\.cargo\/|^\.rust-version$/.test(path);

/** The documentation check itself (`pnpm docs:lint`): a change here lints every document. */
const DOCS_LINT = /^scripts\/docs-lint\.mjs$|^scripts\/lib\/docs-lint\/|^\.markdownlint-cli2\.jsonc$|^\.autocorrectrc$|^\.autocorrectignore$/;
/** Markdown the documentation check reads: not the agents' rules or the changelog. */
const isDocument = (path) => /\.md$/.test(path) && !/(^|\/)AGENTS\.md$/.test(path) && !/^changelog\//.test(path);

/**
 * The checks for `files` (paths relative to the repository, forward slashes),
 * in the order to run them: cheap and broad first. `dependents` maps a
 * package to the workspace packages that depend on it, so Clippy compiles
 * what a changed interface could break; tests run for the changed packages.
 * Each check is { name, command, args, env?, why }; `notes` are what no
 * command checks (docs, workflows, the installer).
 */
export function plan(files, { dependents = {}, ui = true, stepNames = null } = {}) {
  const checks = [];
  const notes = [];
  const why = (test) => files.filter(test);
  const add = (name, command, args, reasons, extra = {}) => {
    if (reasons.length) checks.push({ name, command, args, why: reasons, ...extra });
  };

  const biome = why((f) => /^(locales|resources)\//.test(f));
  add("biome", "pnpm", ["lint"], biome);
  // The changed documents, or all of them when the check itself changed.
  const documents = why(isDocument);
  const docsLint = why((f) => DOCS_LINT.test(f));
  if (docsLint.length) add("docs lint", "pnpm", ["docs:lint"], [...docsLint, ...documents]);
  else add("docs lint", "pnpm", ["docs:lint", ...documents], documents);
  add(
    "translations",
    "pnpm",
    ["i18n"],
    why(
      (f) =>
        /^(locales|website\/src\/locales)\//.test(f) ||
        f === "resources/terminology.json" ||
        f === "resources/plugin-policy.json" ||
        f === "packaging/windows/installer-template.nsi" ||
        /^scripts\/(i18n|lib\/(locale-validation|installer-locales|terminology|plugin-policy))\.mjs$/.test(f),
    ),
  );
  const scripts = why((f) => /^(scripts|tools\/window-probe\/(fixtures|scenarios))\/.*\.(mjs|ts)$/.test(f) || ["deny.toml", "scripts/module-cycles.json", "scripts/smu-upstream.json", "scripts/drivedb-upstream.json", "tools/window-probe/audit-allow.json"].includes(f) || DOCS_LINT.test(f) || /^\.github\/workflows\//.test(f) || /^tools\/window-probe\/(steps|fixtures|scenarios)\//.test(f));
  for (const file of scripts.filter((f) => /\.mjs$/.test(f))) add(`syntax ${file}`, "node", ["--check", file], [file]);
  add("script tests", "pnpm", ["test"], [...scripts, ...why((f) => /^tools\/build-cache\/.*\.rs$/.test(f) || /^sponsors\//.test(f))]);
  add("website", "pnpm", ["site:check"], why((f) => /^(website|sponsors)\//.test(f)));

  // A reference added between two modules can close a dependency cycle
  // (scripts/module-cycles.mjs): read from the sources, in well under a second.
  add("module cycles", "node", ["scripts/module-cycles.mjs"], why((f) => /\.rs$/.test(f) && CRATES.some((crate) => f.startsWith(`${crate}/src/`))));

  // A manifest can give one member features the others lack, and split the
  // compiled dependencies (scripts/feature-sharing.mjs): the graph alone, in seconds.
  add("feature sharing", "node", ["scripts/feature-sharing.mjs"], why((f) => /(^|\/)Cargo\.toml$|^Cargo\.lock$/.test(f)));

  // Rust: format the changed packages, Clippy them with what depends on them,
  // test the changed ones. Vendored GPUI is checked through Argus. The build
  // scripts of several packages share `build-support`; `.cargo` and
  // `.rust-version` choose the linker and the compiler of all of them.
  const changed = new Set();
  const reasons = new Map();
  for (const file of files.filter(isRust)) {
    const own = packageOf(file);
    const name = own ?? (/^vendor\/gpui/.test(file) ? "argus" : /^Cargo\.(toml|lock)$|^\.rust-version$|^(build-support|\.cargo)\//.test(file) ? "*" : null);
    if (!name) continue;
    changed.add(name);
    reasons.set(name, [...(reasons.get(name) ?? []), file]);
  }
  const everything = changed.has("*");
  const own = [...changed].filter((name) => name !== "*").sort();
  const allRust = [...reasons.values()].flat();
  const ownFiles = files.filter((f) => isRust(f) && packageOf(f));
  // What a change to a portable package could break off Windows: its own
  // files, or the manifests that say what it depends on there.
  const portable = everything ? allRust : PORTABLE_PACKAGES.flatMap((p) => reasons.get(p) ?? []);
  if (everything) {
    add("rustfmt", "cargo", ["fmt", "--all", "--check"], allRust);
    add("clippy", "cargo", ["clippy", "--locked", "--workspace", "--all-targets", ...RUST_TARGET, "--", "-D", "warnings"], allRust);
    add("portable clippy", "cargo", PORTABLE_CLIPPY, portable);
    add("rust tests", "cargo", ["test", "--locked", "--workspace", ...RUST_TARGET], allRust, { env: TEST_ENV });
  } else if (own.length) {
    const formatted = [...new Set(ownFiles.map((f) => packageOf(f)))].sort();
    add("rustfmt", "cargo", ["fmt", "--check", ...formatted.flatMap((p) => ["-p", p])], ownFiles);
    const linted = [...new Set([...own, ...own.flatMap((p) => dependents[p] ?? [])])].sort();
    add("clippy", "cargo", ["clippy", "--locked", "--all-targets", ...linted.flatMap((p) => ["-p", p]), ...RUST_TARGET, "--", "-D", "warnings"], allRust);
    add("portable clippy", "cargo", PORTABLE_CLIPPY, portable);
    add("rust tests", "cargo", ["test", "--locked", ...own.flatMap((p) => ["-p", p]), ...RUST_TARGET], allRust, { env: TEST_ENV });
  }
  // The vendored Windows packages' own tests.
  for (const vendored of ["gpui_platform_windows", "gpui_renderer_d3d11"]) {
    const changedFiles = why((f) => f.startsWith(`vendor/${vendored}/`) && f.endsWith(".rs"));
    add(`${vendored} tests`, "cargo", ["test", "--locked", "-p", vendored, "--lib", ...RUST_TARGET], changedFiles);
  }
  // The notices list the crates linked into argus.exe, the vendored code and bundled assets.
  add("third-party notices", "node", ["scripts/notices.mjs", "--check"], why((f) => /(^|\/)Cargo\.toml$|^Cargo\.lock$|^vendor\/[^/]+\/LICENSE|^resources\/tray\/runner\//.test(f)));

  // Interface: a development build, the probe if its source changed, then
  // the step files the changes call for.
  const steps = new Map();
  for (const file of files) for (const name of stepFilesFor(file)) steps.set(name, [...(steps.get(name) ?? []), file]);
  if (stepNames) for (const name of steps.keys()) if (!stepNames.includes(name)) steps.delete(name);
  if (steps.size) {
    const names = [...steps.keys()].sort();
    const stepWhy = [...new Set([...steps.values()].flat())];
    if (!ui) notes.push(`step files left out (--no-ui): ${names.join(" ")}`);
    else {
      add("development build", "cargo", ["build", "-p", "argus", "--bin", "argus"], stepWhy);
      add("window probe", "node", ["scripts/build.mjs", "--probe"], why((f) => /^tools\/window-probe\/(src|Cargo\.toml)/.test(f)));
      add("step files", "node", ["scripts/ui-steps.mjs", ...names], stepWhy);
    }
  }
  if (why((f) => f === "tools/window-probe/fixtures/desktop.json").length)
    notes.push("the shared fixture changed: every step file reads it (node scripts/ui-steps.mjs runs them all)");
  if (why((f) => /^scripts\/(lib\/)?(ui-shots|ui-steps|ui-audit|png|owned-test|window-probe|capture-pixels)\.mjs$/.test(f) || /^tools\/window-probe\/src\//.test(f)).length)
    notes.push("every step file runs through the changed script or probe: run a few of them, or node scripts/ui-steps.mjs for all");

  if (why((f) => /\.md$/.test(f)).length) notes.push("documents: check the diff, the facts and the links that changed (docs/AGENTS.md)");
  if (why((f) => /^\.github\//.test(f)).length) notes.push("workflows: actions pinned to a commit, nightly and release rules in .github/AGENTS.md");
  if (why((f) => /^packaging\//.test(f)).length) notes.push("installer: never run it on this machine; test builds of its hooks as packaging/AGENTS.md says");
  if (why((f) => /^changelog\//.test(f)).length) notes.push("changelog: entries and translations as changelog/AGENTS.md says");
  if (why((f) => f === "scripts/release.mjs").length) notes.push("release script: pnpm release --dry-run, then a full release in a throwaway clone (scripts/AGENTS.md)");
  return { checks, notes };
}

/** Workspace packages that depend on each package, from `cargo metadata --no-deps`. */
export function dependentsOf(metadata) {
  const names = new Set(metadata.packages.map((p) => p.name));
  const dependents = {};
  for (const pkg of metadata.packages)
    for (const dependency of pkg.dependencies)
      if (names.has(dependency.name) && dependency.name !== pkg.name) (dependents[dependency.name] ??= []).push(pkg.name);
  // Through more than one step (argus-core → argus-app → argus).
  const closure = {};
  for (const name of names) {
    const seen = new Set();
    const queue = [...(dependents[name] ?? [])];
    while (queue.length) {
      const next = queue.shift();
      if (seen.has(next)) continue;
      seen.add(next);
      queue.push(...(dependents[next] ?? []));
    }
    if (seen.size) closure[name] = [...seen].sort();
  }
  return closure;
}

/** Paths in `git status --porcelain=v1 -z` output: changed, added, renamed (the new name), untracked. */
export function changedPaths(porcelain) {
  const entries = porcelain.split("\0").filter(Boolean);
  const paths = [];
  for (let i = 0; i < entries.length; i++) {
    const entry = entries[i];
    const status = entry.slice(0, 2);
    paths.push(entry.slice(3));
    if (status.includes("R") || status.includes("C")) i++; // the old name follows
  }
  return paths;
}
