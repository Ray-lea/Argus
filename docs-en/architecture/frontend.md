# Native Frontend

This page describes the modules and mechanisms of the native frontend. [`src-gpui/src/frontend`](../../src-gpui/src/frontend) contains the window layout, virtualized tables, charts, menus, dialogs, and pages; sampling and system operations are scheduled by the [Native Host](host.md).

## GPUI-Independent Logic

UI logic that does not depend on GPUI, OS interfaces, or `argus-app` lives in [`crates/argus-view-logic`](../../crates/argus-view-logic), including:

- `model/` (`app_keys`, `core_grid`, `process_rows`, `process_tree`, `sensor_layout`, `timeline`, `user_groups`)
- `collation`, `fonts`, `gpu_usage`, `prefs`, `update_notice`, `regional` and `units` (values with units for capacity, rates, power and duration)
- Column definitions and column preferences in `columns` (`ProcessColumn`)
- System process filtering rules in `visibility`, featured process matching in `featured`, list search and direct type-ahead in `search_fold` and `type_ahead`, and multi-selection (Ctrl, Shift, and Select All) in `selection`
- `name_marks` (marks after process names) and `signatures` (digital signature descriptions)
- `cores` (core and cache groups for the core picker) and `rules` (available programs and cores in the rules window)
- `section_search` (section and item search on the Settings and Components pages) and `inspector` (process inspector tabs and export formatting)
- `history_series` (history curve buckets), `held_order` (process row order when sorting pauses in History) and `taskbar_layout` (taskbar monitor layout)
- `rate_scale` (Y-axis ceiling and unit labels for disk and network throughput charts)
- `disk_health_sheet` (disk health evaluation, media and bus names and the responsive multi-table `Sheet` layout solver)
- `monitor_projection` (shared gauges, curves, device keys, and taskbar labels for the desktop monitor, taskbar monitor, and device list) and `heat` (high/critical severity levels and hold-duration settlement)
- `desk_blocks` (readings and width allocation for desktop monitor tiles and matrices) and `treemap` (rectangle layout in the treemap view)
- `reading_card` (hover reading-card data and top-5 application aggregation) and `sensor_gap` (missing kernel-sensor reasons and guided actions)
- `value_format` (taskbar monitor number formats: presets, formatted percentages, temperatures, and rates, and recent-sample smoothing)
- `page` (the nine window pages `Page`: navigation order plus names used for preferences, locale keys, and test controls)
- `views` (in-page selections: Processes and Connections views, CPU chart mode, device overview and details subpages, and their persisted names)
- `hardware_report` (hardware support report content) and `report_text` (preparation of hardware and system text for reports)
- `plugins` (English strings and translatable scope for language plugin checks)
- `catalog::register` for registering the UI string catalog

Platform-specific capabilities plug in through injected ports:

- `src-gpui/src/platform/collation.rs` implements `CollationProvider`.
- `src-gpui/src/platform/regional.rs` implements `RegionalFormatProvider`.
- `FilePreferenceStore` in `crates/argus-app/src/preferences.rs` implements `PreferenceStore`.

Same-named modules in `src-gpui`, including `model` and `units`, only re-export these items. Other callers reference `argus_view_logic` directly. The columns dialog, filter-rule editor, taskbar monitor's `Painter` and `catalog::set_locale` depend on GPUI or DirectWrite and remain in `src-gpui`.

This crate does not depend on `gpui` or `gpui_kit`. After editing its logic, `cargo test -p argus-view-logic` recompiles only this crate (for timings, see [Build and Caching](../development/build.md)).

## Data, Sorting, and Preferences

`Desktop` holds state grouped into seven inline substructs in `state.rs` (processes, network lists, performance, chart runtime, table frames, navigation/appearance, and overlays/modals), avoiding extra `Entity` indirection on hot paths. Interactions and modal dialogs are routed uniformly through `FrontendAction` and `ModalKind`.

The active page is the `Page` enum. Code branching on pages matches it exhaustively so adding a page produces compiler errors at every branch; page names are used only for preference keys, locale keys, control IDs, and test output. In-page selections are enums as well: Processes and Connections views, CPU chart mode, and device overview/details live in `views.rs`, while History's system records vs. process observation is `Source`. Any unrecognized persisted name falls back to the default.

`model/` identifies processes by PID and creation time and references processes in the current snapshot via zero-copy `(Arc<Snapshot>, u32)` indices (`RowKind::Process` and `RowKind::ProcessGroup`), avoiding per-row cloning of raw process data. Table column definitions and sorting use `ProcessColumn`, and each page persists its selection, filter, and sort independently.

`model/` also represents window rows in the By app view via `RowKind::Window`, storing only an index into `Snapshot::windows` and the index of the owning process. Window rows do not represent a process—`members()`, `pid()`, and `primary_process()` all return empty—so process actions, multi-selection (`selection::Picks`), and the Details pane skip them.

Each list has a sort column type in `tables/sorting.rs`. Processes uses `ProcessColumn`. Services, Startup, Connections and the History process table each have an enum containing only sortable columns. `SortColumn` combines these types. `Sorts` retains the order of the four list pages across page switches. The History table stores its order only in preferences and keeps the row positions in the table cache (`Places`) while sorting is paused. A header supports click sorting if its column appears in the table's enum.

`model/timeline.rs` manages curve timelines with strongly typed `SeriesKey`, skipping key construction for empty optional sensors and shrinking high-water buffer capacity after bursts of process exits or slower sampling. `SensorFieldMask` in `model/sensor_layout.rs` records only which sensor fields have been seen rather than their values, keeping card structure stable across transient missing readings. `frontend/leaks.rs` computes an immutable `LeakAnnotations` side table from `Snapshot::leaks` and filter rules, taking a zero-allocation fast path when there are no leaks or detection is off.

`collation` uses `CollationProvider` to call Win32 NLS (`LCMapStringEx`) on Windows and cache sort keys for the UI language. Digits compare numerically, Latin letters sort before Chinese characters, and comparisons ignore case and accents. Language plugins supply their language tag. If Windows does not recognize it, the order is language-neutral. List search supports allocation-free ASCII case folding and stack-based PID prefix matching.

While sorting is paused, row positions stay fixed as values keep updating; expanding or collapsing also preserves positions, placing newly revealed rows beneath their parent item (`Desktop::holds_order`). Newly appeared processes insert only within their own level without entering another item's subtree (`Row::keep_places`). Opening a context menu or dialog at the pointer ends table hover without counting as leaving the list: whether the pointer subsequently leaves is tracked by mouse movement outside the table or leaving the window (`Desktop::leave_watch`), keeping row positions held if the pointer is still over the list when the menu closes. When the pointer leaves the window directly, a platform patch sends the missing movement outside the window.

### Host Replies

Host replies are named by `Answer` in `answers.rs` and stored in `Held` in `held.rs`: each entry holds the exact type returned by the host so the UI reads fields directly, with `Heard` distinguishing unanswered, empty, and populated responses. Services, Startup, and Connections lists live separately in `NetworkLists`. The same enum tracks in-flight requests (`Desktop::awaits`), with per-process and per-disk replies carrying their own parameters. UI-only state does not live here: process observation and history migration state live in `PerformanceState`, while clipboard, export-file, and disk-read-marker stubs under fixture snapshots live in `FixtureTrace`.

History queries tied to the current viewport (curve points, channels, processes at a timestamp, range process table, recorded span) depend on the queried window and are stored alongside that window in `HistoryState`, still using the host's reply types; `Held` stores only the range navigator's hourly data and events. Fixture snapshots have no query round-trip, so their pre-populated entries and windows are placed in `Held::history_given` for the page to consume.

Fixture snapshot files and the `data` test control decode strongly against the host's reply types via `fixture.rs` and enter the UI through `Held::keep` (for rules, see [Data and commands](../development/gpui/test-controls.md#data-and-commands)).

### Process Multi-Selection

The primary selected row on the Processes page (`ProcessPageState::selected`) drives keyboard navigation and process actions. `selection::Picks` tracks additional selected rows and the Shift-selection anchor; `frontend/picks.rs` feeds click modifiers, Shift+Arrow keys, and Ctrl+A into it and builds batch menus, confirmation dialog arguments, and clipboard text. For user-facing behavior, see [Multi-Select and Batch Actions](../guide/processes.md#multi-select-and-batch-actions).

Clicking an already-selected expandable row clears selection immediately in `frontend/row_click.rs`, measuring the double-click interval from the first button-down. If a second press hits the same row in time, selection is restored and releasing expands or collapses the row. `Desktop::details_target` temporarily retains the process identity across the double-click window for the pinned Details pane and for restoring temporary inspection.

`Desktop::details_visible_key` controls when automatic and temporary details panes collapse. `PaneFade` in `frontend/fade.rs` fades the pane in place. During the fade, the list extends beneath it. The covered portion uses complementary opacity (`PaneFade::under`), keeping the background visible throughout. `Window::with_live_band` splits full-row backgrounds at the pane edge. Scrollbars and group bars are drawn both beside the pane and at the card edge and crossfade with it.

`PaneFade::placed` determines whether column widths reserve space for the pane. Selection reserves it immediately. The transition to wider columns starts only after the pane fades out, keeping columns stationary during the fade. Treemap tiles scale to the available width. `Desktop::treemap_beside` draws both the layout beside the pane and the full-card layout and crossfades between them.

`PaneFade::subject` keeps the previous content visible during fade-out. Selecting another row reverses the fade from its current opacity. The fade starts gently enough to dim the pane only slightly by the second press of a rapid double-click. The remaining change is spread evenly.

When the pane stays open, switching rows fades in only the content. If a fade is underway, the new content starts at the current opacity to prevent flicker. With animations off, the pane waits up to 100 ms to coalesce rapid double-clicks. The system double-click recognition interval still applies.

After rows rebuild, only still-visible rows remain selected (`Desktop::follow_picks`), and batch actions deduplicate target processes by PID and creation time before running sequentially. When syncing selection back to the table component, the desktop records row indices in order (`NativeTable::echo`) so subsequent selection events reported by the component are matched and ignored rather than treated as new clicks.

Rows in the Distribution view also include rows without their own tile on the chart, such as programs with zero usage or merged into "Other", and child processes expanded by search. Therefore `ProcessView::picks_together` is false for this view, `Desktop::picking` is always false, and batch actions apply only to the selected row. Switching to this view keeps only the selected row; within it, `Desktop::pick` and Ctrl+A no longer multi-select, and Shift with an arrow key behaves the same as the arrow key alone.

### Services, Startup, and Connections Rows

`lists` builds table rows for Services, Startup, and Connections. Connection data is read every two seconds, with process names and icons taken from sampling.

A background thread prepares rows whenever connections or owning processes change and hands the results to the UI thread. On re-entering a page, cached rows whose filter, search, sort, and notes still match display immediately.

### Hiding System Processes

System process hiding is inspired by [System Informer's filter implementation](https://github.com/winsiderss/systeminformer/blob/32ef60573927b26a153df29c258e63db15ab4f7c/SystemInformer/mwpgproc.c#L399): it filters displayed rows by process metadata and persists the filter state. For user-facing behavior, see [Hiding System Processes](../guide/processes.md#hiding-system-processes).

System Informer checks Windows signatures, falling back to Microsoft as the company name when signature checks are disabled. Argus reuses its existing `windowsProcess` flag (system directory, Windows product/company metadata, or kernel pseudo-process identity), avoiding extra collection or signature verification.

`visibility.rs` edits the always-show and also-hide lists, while the rules themselves live in `visibility` in `argus-view-logic`; filtering runs before app grouping and process tree construction. The Connections list's cache key includes the visibility rules and owning processes' Windows flags so it rebuilds whenever either changes.

### Process Icons

`process_icons` retains the current snapshot's original PNGs for files, packages, windows and WebView2 hosts. The table, details pane and rules window share them. Decoded `Arc<Image>` entries use reference counting and deduplicate by PNG content hash. An LRU cache retains up to 128 decoded images and atlas textures while the app is visible in the foreground.

Both table renderers, the treemap and the details pane choose images by current theme and physical pixel size. App entries provide 20, 32 and 48 pixel candidates with priority for theme-specific versions. When the small window icon is too small, Argus uses a larger icon verified to have the same design. Theme and scale changes select again from the snapshot without shell queries during painting.

`argus_view_logic::process_icon::Source` retains the app, host or file icon and service host identity. Processes, Connections, the live History list, rule candidates, tray cards and monitor reading cards share icon selection. When processes with the same name or connections from one executable belong to different hosts, the aggregate row keeps the file icon. History looks up the file icon by program name to avoid borrowing a window icon from another instance. The service list distinguishes hosts running one or multiple services. Summaries of several hosts use a gear on a blue background.

Expanded Edge and WebView2 children show role icons when all work unit types agree and are recognized. Extensions use a puzzle piece, pages and renderers a document, prerenderers and spare renderers a speedometer, utilities a toolbox and GPU processes a chip. Main tasks and children with mixed or unknown roles retain the process or host icon.

When the main window is hidden or minimized, GPU and WARP atlas textures are dropped immediately (paired with `IDXGIDevice3::Trim` to release 4 MiB multicolor atlas pages), keeping only the 24 most recently used decoded buffers in memory so restoring the window has no first-frame flicker. Once the **Free memory when hidden** timeout elapses, `release_hidden` clears the remaining decoded buffers (borrowing `&mut Window` directly inside the main window update callback); raw PNG references from the snapshot stay intact while paused or hidden.

### UI Preferences

UI preferences take effect in memory immediately, are written to disk on a background thread, and flush before exit. Preference keys are:

| Key | Stored Data |
| --- | --- |
| `tableSort.<tableName>` | Sort state for each table |
| `tableWidths.<tableName>` | Manually dragged column widths for Services and Startup tables |
| `services.filter` | Service status filter |
| `connections.filter` | Connection state filter |
| `connections.protocolFilter` | Connection protocol filter |
| `view` | Processes page view: `apps`, `tree`, `list`, or `treemap` |
| `treemapMode` | Distribution view metric: `cpu`, `memory`, `sideBySide`, or `stacked` |
| `connectionView` | Connections page view: `list`, or `apps` grouped by application |
| `openedConnectionApps` | Expanded groups in the by-application view |
| `processes.featured`, `processes.featuredOnly` | Featured process list, and whether to show only featured processes |
| `confirmEndProcess` | Whether to confirm before ending a process or process tree (on by default) |
| `cpuKernelTime` | Whether the Performance CPU chart overlays kernel time (on by default) |
| `perfHiddenDevices` | Identifiers of hidden devices in the Performance device list |
| `perfHiddenDeviceNames` | Identifiers of devices whose names are hidden in the Performance device list (empty by default, showing all names) |
| `perfDeviceOrder`, `perfDiskOrder` | Custom drag order in the Performance device list, and sort order among disks |
| `memoryEmptySlots` | Whether Memory details shows empty slots (off by default) |

`openedConnectionApps` identifies groups by normalized executable path, falling back to lowercase filename when the path is missing.

### Hidden Device Identifiers

`monitor_projection` in `argus-view-logic` generates identifiers for `perfHiddenDevices`, `perfHiddenDeviceNames` and `perfDeviceOrder`. `performance/rail.rs` re-exports the per-device functions `disk_key`, `nic_key`, `gpu_key`, `npu_key` and `battery_key`. Each identifier combines the fields below.

- **Disks**: bus type, model, and capacity.
- **Network adapters**: adapter model and connection name.
- GPUs use the original driver-reported name. Filling in a model from device properties preserves the existing identifier, saved ordering, hidden devices and monitor readings.
- NPUs use the device name.
- **Batteries**: name and serial number.

Devices with identical identifiers append an ordinal by list order. Disk numbers and adapter LUIDs change across reconnects and reboots and are not used.

The list always shows at least one item: if saved preferences hide every currently present device, the first item is shown.

## Tables, Scrolling, and Tooltips

The Process Inspector dialog reuses the page bar's `segments`, `tool_face`, and `tool_button`, and its process icon reuses instance verification and icon resolution from the Details pane. `dialogs/inspector/table.rs` feeds read-only inspection results through a lightweight `TableDelegate` into the same `DataTable` component used by primary lists, letting the component provide headers, virtualized rows, column resizing, keyboard selection, and assistive technology support.

Scrolling continues using `scrollbar` and `wheel_glide`; numeric cells use `theme::count` and `theme::tabular`, and long text uses the shared tooltip widget. Inspection data never enters the primary lists' `Page`, `Row`, or sampling models.

`tables` uses `DataTable` from the component library for headers, while Argus virtualizes and paints visible rows itself; see [Row Rendering](#row-rendering). The Processes table pins the Name column on the left and arranges the remaining columns in saved order.

### Group Headers and Group Labels

`tables::groups` derives row ranges and colors (`Tone`, backed by theme `group-*` tokens) for user and category groups from process rows. Layered above the list and below the page-drawn scrollbar, it paints sticky group headers at the top alongside group markers and labels next to the scrollbar.

These elements are painted outside the list so they do not reflow with rows. Sticky headers are painted by the row-owning view (`TableBody`, or `TableFrame` when the component paints rows); they sit below the header with the same pixel rounding as rows (`process_list_top`), aligned with the list's top edge. Group markers and labels are painted by the page together with the scrollbar (`Rail`), and when the Details pane slides, they stop with the scrollbar at the exposed edge of the list.

Smooth wheel scrolling advances the offset during the list's prepaint phase, and sticky headers reposition in their own prepaint phase from the advanced offset (`Follow`). `Rail` prepaints after the list and lays out from the current row count, offset, and scrollable range, so it matches the rows and the scrollbar thumb on the same frame as expanding, collapsing, and sliding. Group labels stay for one second after the last scroll and then fade out, notifying the view that paints them when the timer ends.

Sticky headers paint an opaque fill over rows beneath them, blocking hover and clicks while letting wheel scrolling pass through.

### Column Reordering

Processes table headers handle dragging directly in Argus: crossing an adjacent column's midpoint swaps and saves the order, and displaced columns slide to their new positions via `flip`.

Moving cell content is deferred and clipped to the table viewport rather than its own cell bounds.

### Column Widths

Automatic widths measure headers and summary values, accounting for the right padding the component reserves for sort icons. Numeric columns such as percentages, memory, and rates (and their summaries) first reserve space for typical format maximums (`tables::widths::envelope`). Digits are measured with tabular glyphs, numeric columns only grow and round to 8 px steps, and `AutoWidths` caches measurements per font-size role for zero-allocation `&str` lookups while performing tabular digit mapping and badge-count formatting on the stack.

Other columns measure the full process list (`tables::WidthRows`): all groups expanded, with no search filter and no window rows, built separately from displayed rows. Each entry keeps only the Name cell structure and column text (`WidthRow`), without retaining process data.

This list is built on a background thread at most once every 5 seconds with sampling, or immediately when switching views, name sorting, grouping, selected columns, or language, reusing the previous list until ready. Searching and collapsing change only displayed rows and do not trigger re-measurement; between full rebuilds, only visible rows are measured and only to widen.

#### Text Column Width Allocation

Text columns such as Name and Image path record two widths: what most rows need and what all rows need (`Natural`). For the former, rows above the interquartile-range upper fence are treated as outliers while guaranteeing at least 95% of rows fit.

`widths::allocate` first grants each column its typical width, then distributes remaining table width proportionally to each column's deficit up to its full width, never stretching any column beyond what it needs. Text columns narrow only when shrinking by more than one step.

#### Manual Widths and Transitions

Manually dragged columns persist their width in `processColumns.overrides` and opt out of automatic allocation without disturbing other columns; double-clicking a column edge removes the override. **Full width** lets an un-dragged Name column take remaining width.

Because the component's resize handles intercept hover on header edges, Argus places a canvas over the header that tracks the hovered edge via window-level mouse events (`header::edge_probe`) and draws the guide line.

Width changes interpolate per frame in `TableFrame` (`WidthGlide`), applying immediately when window size, font size, font family, or language changes; changing font size, font family, or language triggers re-measurement. Widths freeze during header drags or scrolling, and summary values clip within their columns and scroll in sync.

#### Services and Startup Tables

The Services and Startup tables measure their full loaded list the same way (`AutoWidths::apply_list`), unaffected by search or filters:

- Name, Service name, and Publisher record typical and full widths.
- PID and Location use full width.
- Badge columns such as Status and Startup type use the widest badge (`fit_fixed`).

The last column (Description, Command) is not draggable and takes the remaining width (`widths::fill`). If that width is less than one third of the table and narrower than its longest content, text columns shrink proportionally down to their lower bounds; if still below the last column's lower bound, manually dragged columns yield space too before horizontal overflow appears. When extra width exceeds the last column's longest content, text columns expand up to full fit.

While dragging a column edge, `TableFrame` reallocates live so the last column flexes accordingly. A column can usually be widened only until the last column and the other text columns have yielded all the width they can. On release, the width is saved to `tableWidths.<tableName>`, and double-clicking the edge clears it.

When the lower bounds of the automatic column widths in the Startup table add up to more than the available width, `list_layout` keeps the manual widths and lets columns be widened further, which extends the horizontal scroll range. The last column still cannot be dragged, and the pinned first column leaves at least 48 px for the scrolling area.

### Row Rendering

Every table rebuild lays out all visible cells, making element count the dominant per-frame cost. The component library's table wraps each visible cell in two containers and gives each row's horizontally scrolled columns a separate layout root. `tables::body` therefore lets Argus paint rows directly: the component draws only the header, while rows live in a standalone `TableBody` view.

In a release build at 1240×800 with a fixed snapshot, vertical scrolling frame time on the process list dropped from ~4.5 ms to 2.3 ms, reducing UI-thread CPU time during scrolling by ~40%.

Each row keeps identical row semantics—background, hover, selection and context-menu highlights, left-click, and right-click. Cells inside a row are placed by a single element:

- The Name cell lays out as before.
- Horizontally scrolled columns compute positions with the component's formula, snap to device pixels, and paint directly.
- Cells containing status dots, switches, or badges keep their own elements.

Non-interactive boxes inside the Name cell and badge cells are built with `plain` (`frontend/plain.rs`): styled through a slim `PlainStyled` trait with the same layout, clipping, and fill as `div`, without interaction state or full reflection overhead. Single-line text boxes (name, image name, group headers) collapse box and text into one layout node (`PlainText`), and the Name cell merges its outer and padding frames. Expand buttons, switches, icons, and images remain individual elements.

After a row is clicked, keyboard focus is on the component's table. `tables::bind_keys` removes the component's bindings for the arrow keys, PageUp, PageDown, Home and End in each list, so `Desktop::key_down` handles these keys as it does when focus is on the page. Moving the selection skips category headers. The left and right arrow keys expand or collapse rows on the Processes page and in the app view of the Network page. The table in the process inspection dialog keeps the component's keys.

The component draws rows during column drags and reorder animations. When assistive technology reads the process table, Argus keeps the current renderer while reporting rows and cells. Other tables use component-drawn rows during accessibility reads.

### Cell Text

Table text color reflects the role of the information. Process, service and connection PIDs, local and remote endpoints and startup publisher, location, trigger and enabled state use the primary text color. Service descriptions and startup commands use the secondary color. Monospaced fonts are independent of color. The Components threshold table uses the same primary color for device and metric names.

Process columns, header totals and history tables preserve missing data during formatting and dim placeholders according to data status. Inapplicable fields such as the remote address of a listening port stay blank. The process table retains its dimming rules for idle readings and highlights totals in collapsed groups.

Single-line text cells—such as readings, PIDs, paths, descriptions, and category totals—are painted by `tables::cell_text`. Using a two-generation bounded `ShapePool` and first-column `CachedInlineText` (`CachedTextLayout`), it caches single-line text shaping and ellipsis truncation by column width and scale factor across scroll frames and samples, matching standard nodes in device-pixel placement, alignment, clipping, and tooltip hit boxes.

`cells::CellValues` stores cell keys, colors, and heat fills in flat arrays indexed by column slot and row index with generation-tagged slots for `O(1)` sample invalidation. Stationary rows whose index and key have not changed retain `NameFacts` in place—reusing keys, titles, detail strings, and `CachedTextLayout` while refreshing only dynamic scalar flags—falling back to row-key lookup only when rows reorder; scrolling and hovering no longer touch process data. Switching pages automatically frees cell caches, row slices, and group bands of inactive tables as well as transient render and hover caches on the **History** page.

### Scrollbars

`scrollbar` reads range and offset from the scroll handle and draws the thumb along the content edge. Dragging jumps directly, and clicking the track pages by 87.5% of the viewport.

Vertical wheel, horizontal wheel, and Shift+wheel in virtual tables share smooth scrolling, chaining to outer containers once an inner scroll reaches its edge. See [GPUI Patches](../../vendor/gpui/ARGUS-PATCHES.md).

### Scroll Feel

The wheel's glide curve is chosen by `apply_motion` in `charts.rs` according to **Interface animations** (`smooth_scroll::set_curve`). When on, it uses a third-order critically damped curve (`WheelCurve::Spring`), modeled on the physics-based animation of Apple's interfaces: the point the content heads to approaches the wheel target exponentially, following UIKit's deceleration, and the content follows that point with a critically damped spring at the same rate. When off, there is no glide (`WheelCurve::Immediate`), and both wheel and page scrolling arrive on the next frame.

A 100 px notch starts from rest, with velocity and acceleration both starting at zero, yet moves immediately: 6 px in the first 16 ms, fastest at about 36 ms (about 1500 px/s), and settled within half a pixel in 170 ms. WebKit's animated scrolling lasts at most 200 ms, and the curve's settling time falls within that.

The curve is linear: another notch during a glide adds its motion to the glide in progress, with no jump in velocity or acceleration. By the curve's calculation, with one notch every 20–40 ms, velocity fluctuates within 2%–16%, and about 160 ms after the last notch the content settles within 1 px, regardless of how fast the wheel turns. The parameter trade-offs are described with `SPRING_OMEGA` in `smooth_scroll.rs`.

During fast continuous scrolling the curve is always gliding. With a `quick` build, a fixed snapshot, and 15 lines every 16 ms (`high-speed-scroll.json`), the previous impulse curve raised the Processes page's presented frame rate from 72–76 fps with the ease-in-out curve to about 100 fps, increasing process CPU time by 30%–40%. The third-order curve likewise glides throughout, at about 93 fps, with per-frame cost within 10% of the impulse curve. Scrolling at normal speed (`process-scroll.json`) costs the same as before.

When a touchpad or touch swipe passes either end, the content is pulled out a distance and springs back (gpui-base `ScrollBounce`), with the stretch taken from its touchpad defaults: following about 7.5% of the swipe distance, up to 36 px. Where it is enabled, and why:

- All tables: `ScrollBounce` handles vertical scrolling itself; the wheel first glides through `scrollbar::wheel_glide` and is unaffected.
- The Settings page, the components page (`section_rail`), and the About page: wrapped by `bounce::bouncing`, where the scroll container scrolls and glides itself and only touchpad deltas that cannot scroll further stretch. This needs an end event when the finger lifts, which the Windows platform patch sends on entering inertia ([GPUI Patches](../../vendor/gpui_platform_windows/ARGUS-PATCHES.md)).
- The Performance page, the History page process table, and the Details pane contain chart layers, and dialog bodies measure height from child element positions, so none of them stretch.

Stretching translates the scroll handle's bounds, from which the scrollbar and the Processes page's group markers are positioned, so they subtract the stretch amount (`bounce::Stretch`): tables record the stretch distance after list layout, with the scrollbar painted afterward; page containers record the unstretched top edge before the content is translated, with the scrollbar painted inside the container. The scrollbar and group markers therefore stay in place.

In tables, PageUp, PageDown, Home, and End scroll to the selected row with the wheel's glide curve (`tables::paging`), counting from the end point of any glide in progress and chaining on repeated presses; with interface animations off, they jump directly. ↑ and ↓ move one row at a time and jump directly. When the row count has changed since the last layout, they jump directly as before.

### Hover Tooltips

`tips` tracks the pointer centrally per table, asking only the hovered row to report bounds for names, readings, or descriptions. Moving to another row does not rebuild the table immediately: after resting on a row for 250 ms, the table rebuilds once so that row reports its regions; briskly passing over rows triggers no rebuilds.

A standalone view shows the tooltip 500 ms after the pointer enters the region (including the rebuild wait) and hides it on key presses, mouse presses, scrolling, or exit.

### Menus

`menus` lays out menus near the pointer, flipping direction near window edges. Arrow keys move focus and open submenus; Esc steps back.

Process priority and CPU cores share a single tabbed submenu. `menus/tabs.rs` positions the panel using the widest and tallest content across all tabs, keeping the tab bar stationary when switching tabs while resizing panel height to match the active tab's options. Single selection, app groups, and multi-selection share options generated by `Desktop::batch_items`.

`frontend/cores.rs` builds the **CPU cores** tab. Its first item is a nonselectable core bar that previews the hovered option. The UI-independent `cores` module in `argus-view-logic` handles processor grouping, presets, number parsing and selection rules. `dialogs/core_picker.rs` handles drawing and input. `dialogs/core_change.rs` submits changes, checks the readings returned and offers undo. The dialog and rules window share a core map, with `CoreHost` identifying the window.

The process table's **CPU cores** column and details pane read `core_limits` from samples without querying processes again. `cores/reading.rs` compares process limits and allocates whole device pixels to the cells of the core bar. When there are too many threads, a cell represents one or more cores. A partially available cell gets `Lit::Part`. One `canvas` draws the whole bar.

Menus and submenus vanish immediately on close without an exit animation; while a menu is open, table and control tooltips are suppressed.

### Rules window

`frontend/rules.rs` manages the separate rules window. Under `rules/`, `list`, `editor` and `programs` draw the rule list, editor and available programs respectively. The `rules` module of `argus-view-logic` sorts and filters candidates and converts between core selections and rules. `tool_window.rs` opens both this window and the monitor editor, sizes and positions them for the UI scale and display, and records creation failures.

- `Desktop` stores the state in `rules`. The window's view only paints. Its text fields belong to the window and are released when it closes.
- Commands travel through the main window (`in_main`) so replies survive early closure. The rules window also reads `Desktop` when drawing. `App::keep_in_window` pins `Desktop` updates to the main window. Otherwise GPUI uses the last window that drew it, causing background tasks to end when that window closes.
- Consecutive core selections coalesce into one save after 400 ms of inactivity. Changing rules, closing the window or exiting flushes pending selections first.
- Samples request a redraw of this window without invalidating cached main-window regions. Changes to theme, language and UI scale also update this window.

### Monitor editors

`frontend/monitor_editor.rs` manages the shared desktop and taskbar monitor editor. It follows the rules window's handling of commands, redraw requests and closure. `Desktop` stores state in `editor`. The components live under `monitor_editor/`.

- `stage` draws the preview with the same functions as the monitors (`monitors/desk` and `shell::taskbar_preview`). Only the window determines preview size and position. The simulated backdrop requires no desktop access.
- Actions on `stage` use the positions of readings and groups that the monitor reports while painting. For the taskbar monitor, `Layout.seams` in `taskbar_layout` gives the gaps. For the desktop monitor, `monitor_seams` derives them from the group positions.
- `arrange` handles the order and grouping of readings. The grouping rules are in the `monitor_groups` module of `argus-view-logic`. `monitor_drop` finds the drop position from the rectangles of groups and values. Groups in the taskbar monitor and the strip always form one row, so only the horizontal position counts there.
- `board` is the **Order and groups** page, with one box per group. It shares its dragging and cards with the preview.
- `card` is the card that opens when a reading or group is clicked. `content` provides its names, and `dress` provides its graph, color and similar options. The tabs at the top switch between the whole group and each reading. All cards share the expanded state of **More**, stored in `card_more`.
- `dress` holds the options for graphs, backgrounds, alignment, arrangement and color on the Shape page and in the cards. Choosing the option that the whole monitor uses removes the separate setting.
- `shots` draws the pictures on the options. Each one is the monitor with that option applied and current readings, not a sketch. It contains only the groups or readings that the option affects.
- `lift` handles dragging on the preview and the grouping page. The dragged content follows the pointer as it looks. The preview and the grouping page show the monitor as it would be after the drop, and nothing is saved until release. The drop position is judged from the layout at the start of the drag, so parts that make room do not change what the pointer is over.
- `glide` and `restage` slide each part from its old place to its new one after a rearrangement. Wider values and changed settings take effect at once.
- `looks` is **My styles**: saving, applying, naming and deleting styles, and restoring the look that comes with the style. `shots` also draws the picture of each style.
- `tabs` holds the tabs above the settings. Pages switch directly, with no entering or going back. Each page remembers its scroll position when left (`left_at`), and switching monitors stays on the same page. `sheet_says` writes the tooltip of each tab from the current settings.
- `home` is the **Common settings** page: styles, presets, readings shown, the three spacing levels and My styles. The presets are defined in the `reading_sets` module of `argus-view-logic`.
- `history` handles undo and redo. It compares the monitor settings at every paint and records a step when they differ from the last paint, so new settings need no extra registration.
- `tour` shows the four tips. The `monitorHints` preference stores whether they have been seen.
- `content` holds the devices and readings to choose from, and the names in the cards. It groups options from `option_rows` into devices by `desk_blocks::block_key`, as the monitors do for automatic groups.
- `names` prepares name fields for the open card and synchronizes them with saved names outside active edits.
- `look`, `bar` and `spacing` cover the shape, text and color, window, position and spacing of the two monitors. Larger controls live in `font`, `offset`, `value_format` and `color_picker`.

Monitor cards on the Components page (`pages/components/monitors.rs`) draw part of the same preview. The `DESKTOP` and `TASKBAR` tables in that file map settings to pages (`Sheet`) for search. Add a corresponding entry there for each new editor setting.

Monitor groups are stored in `groups` (`monitors::groups` in `argus-core`). When this field is empty, readings are grouped automatically from `metrics` and `order`, one group per device. If automatic grouping can produce a manual arrangement, it is still saved as `metrics` and `order`, so readings added later join the group of their device.

`monitors::look` in `argus-core` defines the look of the monitors:

- When `graph` and `plate` of the taskbar monitor are empty, the graph and background of the style apply. Choosing another style clears both.
- Separate settings are stored by reading or group, for example in `tones` and `graphs`. If one direction of a paired rate has no setting of its own, it uses the setting of the pair (`own_of`).
- `TaskbarLook` and `DesktopLook` list the fields saved with **My styles**. Register new appearance settings there. Otherwise they are neither saved with a style nor reset by **Restore default**.

## Region Painting and Curves

Scrolling or animating inside a region repaints only the affected region while replaying the previous frame for the rest. `regions` caches these regions separately:

- Title bar (`Toolbar`)
- Navigation and side-navigation header (`Navigation`, `Header`)
- Page (`Page`) and each page's virtual table
- **Processes** page overview band and Details pane (`Vitals`, `Details`)
- **History** page chart card and process-table card (`HistoryChart`, `HistoryTable`)

Regions replayed as part of the full desktop can still be replayed individually afterward. Region render counters, live chart transform stacks, and in-card title flags are restored automatically at scope exit by RAII guards in `state.rs`.

The **History** page process table renders inside its own `HistoryTable` region using `uniform_list` and `isolate_glides` with viewport virtualization, omitting elastic overscroll transforms so vertical wheel scrolling stays aligned to whole device pixels. The table reads live `ProcessRow` and historical `FrameProcess` or `TableProcess` entries uniformly via `ProcRef`, and reuses the cached region (`CachedHistoryTable`) directly when panning or zooming while paused without changing the selected sample time.

The rows are wrapped in a list that holds keyboard focus (`Role::List`); each row is a list item with a position and name, and the selected row reports its selected state and, while the list holds focus, serves as the active descendant that assistive technology follows. ↑, ↓, and Enter are passed by `history_key` to `history_table_step` and `history_table_enter`, which move the selection among rows of same-named processes using the cached rows and scroll it into view.

### Repaints During Table Scrolling

Frames of smooth vertical table scrolling rebuild only the row-owning view: rows, sticky group headers, and—on non-Processes tables—the vertical scrollbar. Headers, the page region, and the desktop replay their previous frame while rows repaint in place. Horizontal scrolling rebuilds the whole table.

This is requested by `isolate_glides` on the table's two scroll handles (`Window::request_isolated_animation_frame`). Vertical glides repaint only `TableBody` (or `TableFrame` when the component paints rows), and horizontal glides repaint `TableFrame`, composited back into place by the outer layer.

Sticky group headers and non-Processes vertical scrollbars are therefore painted inside `TableBody`. `TableBody` caches with `following`, renders with the table, and holds no state of its own.

Any element outside these views that paints from a scroll offset (such as `scrollbar::Scrollbar` painted by another view) must request isolated frames during glides or it will freeze at the scroll's starting offset.

The frame on which each wheel notch arrives still performs a full rebuild. Because the Processes page's vertical scrollbar, along with the group markers and labels beside it, is painted by the page region, the page region rebuilds per frame during vertical glides on Processes.

### Rebuild Scope After Sampling

New samples rebuild only the parts that display them:

- Processes page: rebuilds the list, overview band, and status bar. The Details pane skips sample tracking when hidden, rebuilds on each sample when showing a selected process, and rebuilds only when hardware info changes when showing system specs.
- Performance, History, and similar pages: rebuild the page region and status bar.
- Services, Startup, and Connections pages: rebuild only the status bar.

The title bar and navigation do not rebuild on sampling. When sensor status changes, a modal or menu is open, or a drag is active, sampling still rebuilds the full window. New list rows, popups, or layout changes rebuild their targets on demand.

### Hover and Press Repaints

Hover, press, release, and tooltip appearance/dismissal repaint only the view containing the element.

Tables and the Details pane are marked with `hover_fills_in_place`: elements whose hover style changes only their background fill (list rows, detail items, and buttons) patch the fill directly in the already-presented scene and commit without rebuilding the view.

Two pointer-driven features request their own repaints: cell tooltips via `tips` once the pointer settles, and animated icons via hover styles on `icon_probe`. See [GPUI Patches](../../vendor/gpui/ARGUS-PATCHES.md).

### Page Transitions

Complex pages may need additional UI elements. After the outermost draw releases all elements, GPUI checks the element arena for unused space. Once trailing blocks have been idle for 30 seconds, the arena shrinks to the period's peak usage, retaining the first two blocks for ordinary draws. Reclamation runs during drawing without an extra UI thread wakeup.

When switching pages or Performance devices, the target is laid out at its final position and slides in during paint. Both page transitions and the navigation selection marker run for 250 ms. Restoring from the tray to the default page places the page, selection marker and top tabs immediately (`FrontendAction::PageInPlace`).

Page slide-in starts timing on the first frame the new page actually presents. Because a new page's first frame requires full layout and painting—and Performance also runs a layout-only measurement pass first—timing from the click instant would make the page appear already more than halfway across.

Pages slide in with cubic ease-out. Fluent entrance motion concentrates displacement at the start, where a fade would normally mask it. The multi-core grid uses live transforms to replay content, moving and clipping charts in the same frame as their region. The details pane fades using the same mechanism, with its charts following the pane's opacity.

### Chart Layer

`frontend/charts/` and `frontend/pages/performance/` are split by responsibility into:

- `frontend/charts/`: geometry (`geometry.rs`), diagonal hatch fills (`hatch.rs`), rate scales (`rate.rs`), texture sprites (`sprites.rs`), rasterization (`raster.rs`), and background worker (`worker.rs`).
- `frontend/pages/performance/`: device subpages (CPU, memory and details, disk and details, network, GPU engines and details, battery, and NPU), plus shared rail and transition modules (`rail.rs`, `rail_view.rs`, `telemetry.rs`, `cpu_motion.rs`, `kernel_fade.rs`).

`ChartLayer` translates cached curve textures on scrolling frames and re-rasterizes when data or drawing styles change. For layers, GPU memory budgets, and range scaling, see [Charts and timelines](../design/charts.md).

The dot matrix on the About page (`hundred.rs`) is painted by `HundredLayer` above the chart layer; the page merely reserves space and records its bounds and clip rect. Intro animation frames and samples repaint only that layer without re-laying out the page.

### Chart Rasterization Budget

Chart rasterization (`charts/raster.rs`) adapts its budget to available allocatable memory headroom—the minimum of available physical memory, remaining process commit headroom, available virtual address space, and remaining job commit limit, computed by `src-gpui/src/memory_pressure.rs`. When headroom drops below 32 MiB, charts make these adjustments to preserve headroom for sampling and actions:

- Release existing textures and lower rasterization resolution.
- Cap concurrent worker scratch buffers to 4 MiB.
- Further downscale large charts against the pixel budget.

Live readings, curve data, smoothing, and fills remain intact. Full resolution is restored once headroom recovers to 64 MiB.

## Dialogs and Input

Dialogs are split by responsibility across `frontend/dialogs/` (frame, motion, backdrop, alerts, file locks, processes, services, and task launch) and `frontend/welcome/` (`onboarding.rs`, `update_reader.rs`). Window modal state is identified by `ModalKind`, and closing a dialog cleans up corresponding `modal-{id}-*` entries in the focus and anchor tables.

Dialogs open centered. On the first frame measuring body and footer height, a paint transform keeps the panel transparent while the window continues showing the previous frame. Once measured, the panel fades in directly at its centered position.

From its first visible frame, a dialog scales from 96% to 100% (250 ms, `cubic-bezier(0, 0, 0, 1)`) with a linear fade-in over the first 83 ms. On close, it shrinks from its current scale and opacity toward 96% (167 ms, same curve) and fades out linearly over 100 ms before removal (`dialogs/presence.rs`).

Because components override surface styling with their own opacity, while the shadow uses the flyout shadow set by Argus (`widgets::flyout_shadow`), scale and fade are carried via `Styled::paint_transform` (see [GPUI Patches](../../vendor/gpui/ARGUS-PATCHES.md)) so shadow, fill, border, and content transform together; at rest no transform is attached and text renders on whole pixels.

When **Interface animations** is off, dialogs and backdrops appear and disappear immediately.

### Backdrop

When the first dialog opens or the last dialog closes, the backdrop fades linearly over 167 ms while nested dialogs keep the underlying backdrop at steady brightness; for the layered compositing scheme on Mica and solid windows, see [Dialog backdrop](../design/window.md#dialog-backdrop).

### Height Changes

Forms keep their top edge fixed when asynchronous queries return or explanations expand, transitioning height over 167 ms.

The Update and What's New dialogs stay centered while loading, expanding, and transitioning height. When a release entry expands or collapses, the content itself animates height using the website changelog's timing and curve: 1.6 ms per pixel clamped to 240–420 ms on `cubic-bezier(0.2, 0.8, 0.2, 1)`. The window follows content height directly during that transition without stacking its own transition; hover highlights and entrance animations use the same curve.

Once content reaches the available window height, the body switches to a native scroll container with a persistent scroll handle and smooth wheel animation while the footer stays pinned. Resizing the window recenters the dialog.

While a dialog is open, notifications appear above the backdrop and the panel. `dialogs/toasts.rs` uses the dialog position, the footer area and the total notification height in the current frame, and keeps the position used on the page when possible. When space is tight, notifications move above the dialog. When the dialog is tall, they avoid the pinned footer. If there are too many notifications to fit, earlier ones can be reached by scrolling.

Dialog body/footer measurement, desktop monitor, tray panel, column widths, and layout feedback share `measurement_changed` in `state.rs` (a `1/64` physical-pixel deadband `MEASUREMENT_DEADBAND_PX`). The deadband ignores floating-point jitter under fractional scaling to avoid repeated layout and transition triggers, while real content or window size changes update normally.

### Text Fields and Keys

`widgets::text_field` standardizes focus and border styling for text inputs. Input elements are built by `widgets::input`; right-clicking opens a native system menu whose Cut, Copy, Paste, and Select All labels come from `common.edit` and follow the UI language.

Numeric steppers support click and hold-to-repeat, committing immediately on arrow-key steps.

On the Processes page, `SearchComposer` preserves an active IME composition context when typing directly into the list. Once composition begins, text and focus hand off to the search field; canceling restores the prior query and focus.

Modals, menus, and focused text inputs receive keyboard events first.

## Scaling and Typography

`appearance` combines UI scale with Windows DPI via `Window::set_content_zoom` so layout, painting, and hit-testing share one coordinate space. Font size scales independently from a 13 px base.

### Narrow Window Layout

The overview band adjusts figure sizes to both card width and height. While dragging the bottom edge, charts and text share the card height. The saved `vitalsHeight` excludes the 10 px gap below the card. Automatic mode uses the saved height to reserve space for at least ten process rows. A temporary collapse when window height shrinks preserves `vitalsMode` and card height.

See [Title bar and page bar](../design/window.md#title-bar-and-page-bar) for compact layout tiers. Each page caches required widths by font size, family, language and navigation position so returning to it selects the appropriate tier immediately. For unmeasured layouts, `Window::defer_presentation_until_layout` measures without presenting to avoid briefly showing controls at the end of a row before wrapping.

### Fonts and Line Height

`theme` loads palettes, fonts, and line heights from [`theme.json`](../../resources/theme.json). Latin text uses Segoe UI Variable (with the Display optical size for large figures), falling back to Microsoft YaHei UI for Simplified Chinese. Active tabs and group headers use weight 500.

Tooltips configure their own system tooltip font and line height. Body text defaults to 1.4× line height, wrapping via UAX #14 with ICU Chinese/Japanese tailoring.

Each font list picks the first font installed on the system. The UI font chosen in Settings (`fontFamily`) replaces the primary entry of `sans`, `display`, and `tooltip`, and the monospaced font (`monoFontFamily`) replaces `mono`; both are stored by DirectWrite English family name, with empty meaning the theme default.

When the selected font lacks a glyph, Argus tries the other fonts in its list. `argus_view_logic::fonts::fallbacks` then selects a list by UI language from `japanese`, `korean`, `traditionalChinese`, `hebrew`, `arabic` and `fallback`. For scripts outside the built-in languages, `catalog::script_fonts` derives the script from the plugin language tag. Thai, Lao and Khmer use `southeastAsian`. Devanagari and Tamil use `indic`.

If a saved font is uninstalled, a symbol font, or lacks Latin characters (`system_fonts`), Argus falls back to the theme font, explains why on the Settings card, and leaves the preference untouched. Because GPUI pins unresolved font names to fallback fonts for the lifetime of the process, installing a missing font with that name takes effect after restarting.

Whenever the effective font changes, `theme::font_epoch` increments. Column-width measurement (`NativeTable`'s font size and font epoch) and toolbar-tier width caches include it so switching fonts triggers re-measurement; other font-dependent caches key on `cx.theme().font_family`. The font picker reads installed fonts on a background thread, renders list names in the UI font, and previews only the selected entry so scrolling never loads every font.

### Tabular Digits

The UI enables tabular numerals (`tnum`) consistently, and text measurement uses the same setting. Numbers in the process list, performance readings, chart labels, details, status bar, and tooltips keep constant width for the same digit count and format, preventing horizontal jitter on refresh.

Process CPU, GPU, and group summary cells display percent signs, and automatic column widths reserve room for them.

### Text Rendering

Glyphs are rasterized with the rendering mode DirectWrite recommends for each font, size, and scale, matching Windows and Chromium. At 21 device pixels or smaller, Microsoft YaHei UI snaps to its font grid with horizontal-only antialiasing, switching to symmetric antialiasing above that; Segoe UI Variable always uses symmetric antialiasing.

Line ascent and descent come from the requested font's metrics rather than fallback fonts so pure CJK, pure Latin, and mixed lines share the same baseline at a given line height.

Main-window text takes RGB subpixel coverage per system settings; because each pixel of a Mica window has only one alpha, stroke edges are precomposited against the theme's window background color. When the system is set to grayscale antialiasing, or text sits above curves, DirectWrite grayscale coverage is used (4 samples per pixel both horizontally and vertically), giving stroke edges the same transition width as Direct2D grayscale text. Taskbar monitor text likewise uses grayscale coverage.

Text antialiasing uses DirectWrite's luminance-adaptive contrast enhancement: extra boost tapers off between 50% and 75% foreground luminance, leaving brighter text with raw coverage and gamma correction so light text on dark backgrounds does not thicken excessively and Markdown bold/emphasis hierarchy stays faithful. Reference: [DirectWrite blending implementation](https://github.com/microsoft/terminal/blob/1283c0f5b99a2961673249fa77c6b986efb5086c/src/renderer/atlas/dwrite.hlsl).

For how Mica windows use RGB subpixel antialiasing and the rules for foreground text over curves, see [ClearType on Mica windows](../design/window.md#cleartype-on-mica-windows) and [Static foreground](../design/charts.md#static-foreground); the regional approach evaluated earlier is described in [Regional ClearType proposal](../design/window.md#regional-cleartype-proposal).

### Inline Controls

`inline` embeds buttons and keycaps inside a line of text using equal-width placeholders so controls wrap together with prose. Numbers and units, as well as headings and model names, align on their first-line baseline snapped to device pixels.

Standalone extensions in `vendor/gpui` include pixel-alignment helpers (`argus_layout.rs`), text layout extensions (`argus_text.rs`), and a zero-clone style stack (`text_style_stack.rs`). On the image side, `argus_coverage.rs` adds single-channel coverage and `argus_cached_image.rs` adds read-only decode-cache queries. See [GPUI Patches](../../vendor/gpui/ARGUS-PATCHES.md), [Windows Platform Layer Patches](../../vendor/gpui_platform_windows/ARGUS-PATCHES.md), and [Windows Renderer Patches](../../vendor/gpui_renderer_d3d11/ARGUS-PATCHES.md).

## Assistive Technology

Screen readers and other assistive technologies read the window through AccessKit; GPUI builds the accessibility tree only while a client is attached. Elements with an ID and role become nodes in the tree.

### Reporting Text

Text without an ID is reported during prepaint via `Window::report_a11y_text`, covering plain strings, `StyledText`, and Argus's custom `PlainText`, `CellText`, and `InlineText`. Reported text attaches to its nearest enclosing node:

- Buttons, tabs, menu items, and cells without their own accessible name adopt the text as their name; additional text not included in the name becomes the description.
- Combo boxes adopt the text as their value.
- Text elsewhere becomes a standalone label node numbered by ordinal along its enclosing element ID path, keeping node identity stable when text or other paths change.

Special cases:

- Text inside `visibility: hidden` boxes (such as off-screen dropdown options kept for width measurement) is not reported.
- `InlineText` sentences containing placeholder tokens report each text segment and embedded element in reading order instead.
- Text-field placeholders are drawn with `Text::new_inaccessible` because the input itself is already named with the same string.

### Region-Replayed Frames

Frames that replay cached regions do not carry accessibility nodes and therefore do not push a tree update. Assistive technologies keep the previous complete tree while a full repaint is scheduled—immediately once motion pauses, or at most once every 250 ms during continuous animation. Focus changes always trigger a full repaint.

The direct process table renderer reports visible cells at their existing positions during prepaint (`Window::with_a11y_table_cell`), avoiding extra layout per cell. The row and original column index determine the cell ID. Total row count includes the header and offscreen rows. Both renderers use displayed text as the cell name (`cell_label`). The row name starts with the Name column's text and adds other column names and readings in order, skipping missing readings (`row_label`). While the table has focus, the selected row is the active descendant. See [GPUI patches](../../vendor/gpui/ARGUS-PATCHES.md).
