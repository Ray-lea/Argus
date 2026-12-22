# Test Controls

This page lists the test controls accepted by test instances by category, describes their behavior, values, and constraints, and documents the fields returned by layout inspection.

When verifying the actual presentation path of charts, layout receipts can be aligned with renderer events from `ARGUS_GPUI_CHART_DECISIONS`; see [Foreground and surface reclamation](../performance/frame-trace.md#foreground-and-surface-reclamation).

Instances launched with `--test` can set `ARGUS_GPUI_TEST_OUTPUTLESS_RESIZE` to verify the outputless-adapter resize path; see [Frame trace records](../performance/frame-trace.md#frame-trace-records).

The `control` key of a step sends a test control to the test instance; see [Step keys](verification.md#step-keys). A control is a JSON object that may carry multiple keys at once; unknown keys are ignored without error. The sections below list controls by category, followed by their values and constraints.

Processing order within a single control is fixed by the program regardless of key order in JSON. Inspection keys (`inspectLayout`, etc.) are processed before `data`, `sample`, `page`, and `theme` in the same control, so place inspections in a step after the change being checked. The exact order is the sequence of category handlers called by `Desktop::test_control` in `src-gpui/src/frontend/test_control.rs`, with each category implemented in a separate file under `test_control/`.

Controls marked "fixture only" have no effect under live data (`--live`). Under a mock fixture, only the following command categories execute: reading settings and app info, refresh interval and pause, update status, theme, language, hardware acceleration, rendering GPU, and settings for the two monitors. All other commands are skipped, and the most recently skipped command and its arguments are recorded in `inspectLayout.skippedRequest`; periodic polling reads from pages (such as `desktop_shell` and `list_services` on the Processes page) are not recorded so they do not overwrite commands triggered by test controls.

Read commands are dropped if an earlier read with the same cache key is still in flight. Settings commands share a cache key but are never dropped: theme and language run immediately, while settings for the two monitors run sequentially after the preceding settings command finishes (see [settings command ordering](../../architecture/host.md#settings-command-ordering)).

Every control triggers a full-window redraw when finished, except controls carrying `passive`. Synthetic input is dispatched via `window.defer` while requesting a frame, so an idle window does not hold input until the next sample.

## Pages and appearance

| Control | Purpose |
| --- | --- |
| `page` | Switch the active page |
| `theme`, `language` | Switch theme or UI language through the settings command |
| `view` | Switch the Processes page view |
| `treemapMode` | Switch the Distribution view metric |
| `connectionView` | Switch the Connections page view |
| `device`, `deviceKind` | Select a device on the Performance page and switch to it |
| `cpuMode` | Switch the CPU overview mode or open the CPU details view |
| `details`, `detailsWidth` | Open or close the details pane, or set its width |
| `dialog` (with `args`) | Open a dialog of that kind, or execute an action that needs no confirmation |
| `dismiss` | `true`: close the topmost menu or dialog |
| `settingsSection` | Switch to Settings and jump to that section |
| `componentsSection` | Switch to Components and jump to that section (`tray`, `desktop`, `taskbar`, `thresholds`, `planned`); works even when the window is too narrow to show the left list |
| `reveal` | Scroll a recorded element (test anchor) in Settings or Components to the middle of the page, clamped by scroll range and independent of section order; the left-list marker follows; when a dialog is open, scrolls the dialog body instead |
| `locate` | Open Settings and highlight that card, just like a notification button |
| `preference` | Set any preference through the normal preference path |
| `navPosition` and other preference names | Shorthand for `preference`; see details below |
| `motion` | Set the chart animation mode |
| `contentZoom` | Set the window content zoom factor; fixture only |
| `toast` | Display a toast notification with that text |
| `starPrompt` | Show the Star prompt card, bypassing the once-per-day limit |
| `portableNotice` | Show the bottom-right portable version notice, bypassing the once-only limit |
| `updateNotice` | `true`: show the new-version notice according to `updates` in the fixture; fixture only |
| `recordHotkey` | `true`: start recording a keyboard shortcut |

Values for each control:

- `page`: `processes`, `performance`, `services`, `startup`, `network`, `history`, `components`, `settings`, or `about`.
- `theme`, `language`: execute under mock fixtures as well, changing only the test instance's own settings.
- `view`: `apps`, `tree`, `list`, or `treemap`.
- `treemapMode`: `cpu`, `memory`, `sideBySide` (side by side), or `stacked` (stacked).
- `connectionView`: `apps` (by app) or `list` (flat list).
- `device`: device identifier, one of `cpu`, `memory`, `gpu:<id>`, `disk:<index>`, `nic:<id>`, or `npu:<id>`.
- `deviceKind`: `cpu`, `memory`, `gpu`, `npu`, `disk`, or `network`, selecting the first device of that kind in the snapshot.
- `cpuMode`: `overall` or `logical` for the CPU overview overall and logical-processor views, or `details` for the CPU details view.
- `details`: `"auto"` for automatic, `"closed"` or `false` to close, and any other value to open. `detailsWidth` sets its width as if dragging the edge.
- `dialog`: kinds include `end`, `priority`, `columns`, `visibility`, `shortcuts`, `historyRange`, `onboarding`, and `whatsnew`. See `open_dialog` in `frontend/dialogs.rs` for the full list; `args` supplies its arguments.
- `reveal`: anchor name; anchors exist only after painting. When a dialog is open, scrolls the dialog body so the element sits in the middle of the body, or does not scroll if the body fits. Anchors in the History custom-range dialog: `history-event-first` (first event), `history-day-right` (last selectable day in the rightmost calendar column), `history-day-today` (today), and `history-picker-overview` (overview toggle).
- `locate`: `{ "section", "item" }`; when `section` is `components`, opens the Components page.
- `preference`: `{ "key": value }`, setting a persisted preference and forwarding UI action keys such as `filter.<page>`, `dialog.<field>`, column width/sort resets, process watch, and rule toggles to `FrontendAction`.
- Preference shorthands: keyed directly by preference name, supporting `navPosition`, `navExpanded`, `coreFilter`, `diskPage`, `historyPage`, and `uiMotion`, as well as `windowMotion`, `historyRange`, `netUnit`, `fontSize`, and `uiScale`.
- `motion`: `balanced`, `pixel`, `off`, or any other value for smooth.
- `contentZoom`: 0.5–3, used to reproduce layout and scrolling at fractional scaling.

## Lists and forms

| Control | Purpose |
| --- | --- |
| `query` | Set the search box text and rebuild the list |
| `sort` | Sort by that column; sending the same column again reverses the order |
| `selectRow`, `foldRow`, `rowMenu` | Select a row by index, collapse or expand it, or open its context menu |
| `headerMenu` | Open the header menu for a column |
| `clickHeader` | Click the header of that column; fixture only |
| `columnSearch` | Set the search text in the **Select columns** dialog; fixture only |
| `formValues` | Set inputs in an open form; fixture only |

Row indices for `selectRow`, `foldRow`, and `rowMenu` are 0-based indices in the current list. `formValues` takes `{ "inputName": "text" }`, after which the form can be saved or canceled through the real keyboard path.

## Pointer, keyboard, and touch

| Control | Purpose |
| --- | --- |
| `keys` | Send a key sequence through the normal dispatch path; fixture only |
| `hoverAnchor` | Move the pointer to the center of a recorded element |
| `clickAnchor`, `dragAnchor` | Click an element, or drag from one element to another; fixture only |
| `clickSelect` | Click a recorded dropdown select; fixture only |
| `pointer` | Hover, press, drag, or release; fixture only except hover |
| `touch` | Send raw touch events; fixture only |
| `mouse` | Send a single raw mouse event at window coordinates |
| `wheel` | Scroll a number of lines at window coordinates; when `pages` is given, scroll by pages (matching "one screen at a time"), with negative values scrolling down; when `pixels` or `pixelsX` is given, send precise touchpad pixel deltas |
| `pinch` | Send one touchpad pinch at window coordinates |
| `menuWheel` | Dispatch a wheel event at the center of a scrollable menu; fixture only |
| `menuClick` | Click an item in a scrollable menu; fixture only |
| `hoverChart`, `hoverHeader` (with `hoverAt`) | Move the pointer to a relative position inside that chart or column header |
| `pointerOutside` | `true`: move the pointer outside the window |
| `passive` | `true`: dispatch only the input in the same control without requesting an extra full-window redraw |

`dragAnchor` is `[source, target, fraction]`, dragging from one element to `fraction` of the target element's height (default 0.5). `hoverAt` for `hoverChart` and `hoverHeader` is `[fx, fy]` (default center). `menuWheel` takes `{ "surface": "menu" | "submenu", "lines" }`. `menuClick` takes `{ "surface": "menu" | "submenu", "index" }`.

### Pointer and touch

`pointer` takes `{ "at"?, "fraction"?, "event", "dx"?, "dy"?, "clicks"?, "modifiers"? }`, with fields as follows:

- `event`: hover, press, drag, or release; `context` is right-click and `double` is left double-click. `hover` also works under live data; all other events are fixture only.
- `clicks`: `down` with `"clicks": 2` is the second press of a double-click and can be followed by a drag; `up` with `"clicks": 2` is the release ending the double-click. Two separate clicks simulate a slower double-click.
- `at`: a recorded element, `header:<column>`, `row:<index>` (0-based row in the current table), `about-scroll`, or window coordinates `[x, y]`. When omitted, coordinates are relative to the gesture origin, unaffected if the element moves during dragging.
- `fraction`: `[fx, fy]`, relative position inside the element (default center).
- `modifiers`: `ctrl`, `shift`, or `ctrl-shift`, held during input for this step (used for multi-selection in the process list). Modifiers are released only after handling for this step completes, matching real input; when press and release are sent in separate steps, include `modifiers` on both.

`touch` takes `{ "id", "at"?, "fraction"?, "event", "dx"?, "dy"? }` and passes through the production gesture-recognition path. `event` is `down`, `move`, `up`, `cancel`, or `tap`. Use a fresh `id` per contact and keep it constant throughout that contact; `at` and `fraction` match `pointer`. Long-press requires waiting at least 500 ms after `down`.

> [!WARNING]
> Do not use `mouse` on controls that perform real actions: it is not restricted to mock fixtures and will still click under live data.

`mouse` takes `{ "type", "x", "y", "button"? }`. `type` is `down`, `up`, or `drag` (move while pressed), or any other value for move; `button: "right"` uses the right mouse button.

`passive` takes effect when sent together with `mouse`, `wheel`, `hoverChart`, `hoverHeader`, or `pointerOutside`, allowing frame traces to reflect the redraw region triggered by real input. `hoverAnchor`, `pointer`, and `touch` always request a redraw and do not support `passive`.

### Wheel and pinch

`wheel` takes `{ "x", "y", "lines" | "pages" | "pixels" | "pixelsX", "linesX"?, "shift"?, "phase"? }`. `phase` is `started`, `moved` (default), or `ended`, meaning the finger touches down, moves, and lifts; bounce and touchpad gestures use it to tell where a swipe starts and ends. `pinch` takes `{ "x", "y", "delta", "phase"? }`, where a `delta` of 0.1 means the two fingers spread by 10%.

## Data and commands

All controls in this section except `freezeChartGroups` are fixture only.

| Control | Purpose |
| --- | --- |
| `data` | Replace top-level keys in mock data |
| `sample` | Generate a new sample based on the current snapshot and ingest it through the normal path |
| `hold` | Suspend a command so the UI stays in its waiting state |
| `resolve` | Complete a suspended or on-the-fly command with success or failure |
| `restored` | Inject a first-show or restore event into the window-restore handler |
| `chartTime` | Hold the chart clock at that timestamp and advance one frame |
| `fullPaint` | `true`: bypass the render cache and perform a full redraw on the next frame |
| `freezeChartGroups` | Freeze charts in the listed groups; pass an empty array to unfreeze |

Values for each control:

- `data`: `{ "key": value }`, replacing each entry wholesale; top-level keys include `services`, `info`, and `updates`. Keys are the names of host answers in `Answer::named` (`src-gpui/src/frontend/answers.rs`), including `details:<row-key>` and `diskDetails.<index>`.
- Values in `data` are decoded using the same types the host returns, so the UI receives the exact same structure as from the host; rules live in `src-gpui/src/frontend/fixture.rs`. Omitted fields take their type defaults, and omitted keys in `settings` match a fresh installation.
- Fields the host never returns, out-of-range values, and unknown keys are rejected, leaving the entry unchanged. The test instance emits `ui-control-refused` with `reason` set to `field`, `value`, or `name`, and `detail` carrying the field path or parse error.
- `info` must provide `version`. When `build` is omitted, the displayed version uses `version`; when `buildKind` is omitted, it is inferred from the displayed version.
- On the History page, `historyPoints` and `historyTable` include the queried window (`from`, `to`) in addition to the host answer fields, and `historyPoints` also includes the bucket origin `origin`. `historyFrame` set to `null` means no record exists at that timestamp; `historyRange` set to `null` means no history exists yet.
- Queries targeting a single timestamp, channel, or range on the History page cannot be provided via `data` and are rejected: `historyTip`, `historyOverview`, `historyTrends`, `historyAhead.<range>`, and `historyCurve.<metric>`.
- `data` also accepts four UI-internal states: `diskReadsHeld`, `skippedRequest`, `historyMoveTo`, and `historyMoveRecords`.
- Top-level keys in mock fixture files follow the same rules as `data`. Script-only keys (such as `historySeries`) are ignored; rejected keys also emit `ui-control-refused` with `control` set to `fixture`.
- `sample`: `{ "at"?, "set"? }`. `at` is milliseconds relative to the current time; `set` patches fields keyed by JSON Pointer, filling in fields omitted from the snapshot while ignoring paths whose parent also does not exist. In mock fixtures, processes with `appWindow: true` may also set `windowState` (`normal`, `minimized`, or `maximized`; defaults to `normal`) to test the **Window** submenu in the process context menu.
- `hold`: `{ "command", "cache"?, "args"? }`. `cache` is the answer storage key, using the same names as `data`; `resolve` uses the same `cache`.
- `resolve`: `{ "command", "ok", "value", "args"?, "cache"? }`, updating the UI through the normal completion path. On success, `value` is decoded as that command's reply type with omitted fields taking type defaults; commands without a return value accept only `null`.
- Commands that `hold` can suspend are limited to those used by step files, listed in `AppCommand::from_test_control` (`src-gpui/src/app_command.rs`). When no matching command is pending, commands constructed on the fly by `resolve` are subject to the same list; any pending command issued by the UI itself can be completed by `resolve`.
- To suspend or construct another command, add it to that function; unit tests verify that every command referenced in step files can be constructed. If a command is not listed, the test instance emits `ui-control-refused` and ignores the key.
- `restored`: `{ "from", "firstShow", "awayMs", "backgroundIntervalMs" }`, used to verify page retention policies and restore notices. `backgroundIntervalMs` is the unified sampling interval actually used in the background; omitting it suppresses the notice.
- `chartTime`: numeric timestamp; emits `ui-chart-step`.
- `freezeChartGroups`: group names are `vitals`, `details`, and `other`.

Once the first `sample` is sent, charts begin scrolling with time. When a control contains only `sample`, only the regions affected by sampling redraw, matching live sampling.

When `chartTime` or `fullPaint` is present, all other keys in the same control are ignored.

## System tray

| Control | Purpose |
| --- | --- |
| `trayFlyout` | Open the hover card or quick panel at the synthetic tray position, or close both |
| `trayHover` | Simulate the shell reporting that the pointer rested on or left the tray icon |
| `trayPress` | `true`: record the timestamp of a right-button press on the tray icon |
| `testTrayUpdate` | `true`: trigger a tray update |

Values and constraints:

- `trayFlyout`: `card` or `panel` opens the hover card or quick panel at a synthetic tray position on the right side of the primary monitor's taskbar without taking foreground focus. `warm` pre-creates and lays out the flyout window just as when the tray icon receives pointer movement; any other value closes both.
- `trayHover`: `rest` or `leave`, opening or canceling the hover card at the synthetic tray position through the same host timer.
- `trayPress`: paired with a subsequent `trayFlyout: "panel"` in the same step to form a right-click. If the panel was open at press time (or closed by the press), it closes; otherwise it opens.
- `testTrayUpdate`: active only in test instances started with `ARGUS_TEST_TRAY_DELAY_MS`.

The test instance emits `tray-flyout` events, where `frames` is the number of frames drawn during fade-in. Values of `phase`:

- `made`: `ms` is the time spent creating the window.
- `primed`: pre-layout completed.
- `visible`, `shown`: `ms` is the elapsed time in milliseconds from the request to fade-in start and fade-in completion, respectively.

## Monitors and windows

| Control | Purpose |
| --- | --- |
| `desktopMonitor`, `taskbarMonitor` | Modify desktop monitor or taskbar monitor settings |
| `thresholds` | Modify metric thresholds |
| `desktopMonitorMenu` | Simulate choosing an item from the desktop monitor context menu |
| `desktopCard` | Open or close the reading card for a metric group on the desktop monitor |
| `taskbarPanel` | Open, close, or interact with the taskbar monitor panel |
| `taskbarPanelDrag` | Drag an item in the taskbar monitor panel; fixture only |
| `taskbarAdjust` | Interact with the floating bar while adjusting position, or drag the monitor along the taskbar |
| `taskbarDisplays` | Replace system displays with synthetic test displays |
| `taskbarEdge` | Place the stand-in taskbar along an edge of the primary display |
| `taskbarLength` | Change the length of the stand-in taskbar |
| `taskbarWork` | Change the work-area height used by taskbar monitor cards and the panel |
| `taskbarCard` | Open or close a taskbar monitor reading card or the overflow card listing hidden metrics |
| `taskbarCardWheel` | Simulate scrolling the mouse wheel over the list in the overflow card |
| `taskbarCardMenu` | Open or close the menu for an app inside a reading card |
| `taskbarHover` | Simulate moving the pointer onto a taskbar monitor metric or "+N", or leaving the monitor |
| `nativeResize` | Synchronously resize the main window's native client area; fixture only |
| `restoreWindow` | Write a window placement and apply it through the production restore path; fixture only |
| `pickWindow` | Drive the page bar's window-picker state or inject a pick result; fixture only |

Values and constraints:

- `desktopMonitor`, `taskbarMonitor`: modify settings via `set_desktop_monitor` and `set_taskbar_monitor` used by the Components page, such as `{ "enabled": true }`, `{ "metrics": ["cpu", "network"] }`, or `{ "opacity": 70 }`. Active under mock fixtures as well, affecting only the test instance's own settings and windows.
- `format` on `taskbarMonitor` replaces the taskbar monitor's number format as a whole, with omitted fields taking defaults, such as `{ "format": { "brief": true, "average": 3 } }`.
- `names` on `taskbarMonitor` replaces custom taskbar metric names as a whole, keyed by persisted metric name, such as `{ "names": { "cpuTemperature": "Core" } }`. Names are normalized the same way as in the name input box: leading and trailing whitespace trimmed, maximum 12 characters; empty names and unrecognized metrics are discarded.
- `trayOffset` and `startOffset` on `taskbarMonitor` set the offsets beside the tray and from the left edge of the taskbar respectively, in pixels at 100% scale up to 4000, such as `{ "trayOffset": 120 }`.
- `thresholds`: saves via `set_thresholds` just like editing the threshold table on the Components page, updating the table inputs accordingly. Example: `{ "limits": { "cpu": { "high": 30, "critical": 60, "hold": 3 } } }`; setting a metric to `null` restores its default, and `{ "reset": true }` restores all defaults. `hold` must be 0, 3, 5, or 10; invalid metric names or values abort the test instance. Active under mock fixtures as well.
- `desktopMonitorMenu`: `topmost`, `locked`, `hide`, or `look:list`, `look:curves`, `look:gauges`, `look:strip`.
- `desktopCard`: persisted name of the group's first metric (such as `cpu` or `memory`), opening that device's reading card beside the desktop monitor as if hovering over the group. Other behavior matches `taskbarCard`: does not take foreground focus, replaces an existing monitor card in place, and closes the card for groups without one. `false` closes the card as if clicking on the mini-window. Aborts the test instance if the monitor is not displaying that group.
- `taskbarPanelDrag`: `[[list, part, item], [list, part, item], fraction]`. Presses at the center of the first item, moves in eight steps to `fraction` of the second item's height, and releases; the panel must already be open.
- `taskbarDisplays`: `[{ "key", "name", "primary", "rect" }, …]`. The Components page and panel list these displays, and the taskbar monitor creates a stand-in taskbar for each display; an empty array restores system displays. When displays change, the primary display's stand-in taskbar is kept and reassigned to the new primary display, while others are recreated.
- `taskbarEdge`: `bottom` (default), `top`, `left`, or `right`, attaching the taskbar monitor accordingly; any other value aborts the test instance. Left and right edges create vertical taskbars with the tray at the bottom and a hidden `Start` window slightly above center (where centered buttons begin).
- `taskbarLength`: length of the stand-in taskbar along its edge in logical pixels, from 200 to 4000; `null` restores the default length (display length, capped at 1280 horizontally and 900 vertically). When the stand-in taskbar is too short, the taskbar monitor shows only the metrics that fit.
- `taskbarCard`: opens a card without taking foreground focus as if hovering over the taskbar monitor; does not open if another flyout is visible, and replaces an existing taskbar monitor card in place. `false` closes the card. Because test instances ignore system pointers, real hovering never opens cards.
  - Persisted metric name (such as `cpu` or `network`): opens that device's reading card above the block (adjacent metrics of the same device) containing the metric. Aligns to the whole monitor if the metric is not shown, and closes the card for metrics without cards (battery, uptime). When a card is already open and moves elsewhere, it glides to the new position just like real pointer movement.
  - `true`: opens the overflow card listing hidden metrics above "+N"; does nothing if no metrics are hidden.
- `taskbarWork`: height of the work area used for cards opened by `taskbarCard` and the panel opened by `taskbarPanel`, in logical pixels from 200 to 4000; preserves the edge adjacent to the taskbar (top edge for a top taskbar, bottom edge otherwise) without exceeding the display's work area. This makes the number of metrics that fit in a card and whether the panel needs scrolling independent of the test machine's monitor. `null` restores the display's work area.
- `taskbarCardWheel`: number of lines, simulating scrolling the mouse wheel in the middle of the overflow card's list (negative scrolls down); aborts the test instance if that card is not visible.
- `taskbarCardMenu`: 0-based index of an app in the reading card, simulating clicking "⋯" on that row to open its menu; `null` closes the menu.
- `taskbarHover`: persisted metric name (such as `cpu`) or `true` ("+N"), simulating moving the pointer there: metrics with cards highlight along with their block and "+N", while battery and uptime do not highlight. `false` simulates leaving the monitor. Changes only the monitor's appearance without opening cards (use `taskbarCard` for cards); resets to unhighlighted when the monitor hides and reappears.
- `nativeResize`: `[width, height]` in logical pixels, each from 64 to 8192.
- `restoreWindow`: `{ "rect": [left, top, right, bottom], "maximized" }`; the main window must still be hidden.
- `pickWindow`: `start` (or `true`), `cancel` (or `false`), `clicked`, or `{ "pid", "createTime"? }`. Mock fixtures do not enable native mouse capture or window lowering, allowing tests to verify crosshair button state, click prompts, and cross-page navigation.

### Taskbar monitor panel

In `taskbarPanelDrag`, a category name is written `["kinds", "name", <category>]`, a full category row is `["kinds", "", <category>]`, and a metric is `["chips/<category>", <device-tab-index>, <metric>]`.

Values for `taskbarPanel`:

- `open`: open the taskbar monitor panel above the stand-in taskbar's monitor without taking foreground focus; `close` closes the panel.
- `style:<style>`, `reading:<metric>`, `settings`, `adjust`, or `hide`: simulate clicking the corresponding control in the panel. `adjust` enters position-adjustment mode, replacing the panel with the floating bar once the monitor reports its position.
- `kinds:<category>,…`, `metrics:<metric>,…`: simulate dragging categories or metrics within a category into that order in the panel.
- `display:<display>`: simulate selecting that display in the panel, or empty for the primary display.

Sending `open` when the taskbar monitor is hidden, or naming a control absent from the panel, aborts the test instance.

### Adjusting position

Values for `taskbarAdjust` (the floating bar must already be visible, or the test instance aborts):

- `reset`, `cancel`, `done`: simulate clicking **Restore default**, **Cancel**, or **Done** on the floating bar.
- `{ "by": pixels }`: simulate pressing arrow keys, in pixels at 100% scale (positive values increase the offset).
- `{ "drag": pixels }`: simulate dragging the monitor along the taskbar by that distance, in pixels at 100% scale (positive values move right, or down on a vertical taskbar), with the same snapping behavior. Because test instances ignore system pointers, real dragging must be verified manually.

## Inspection and diagnostics

Each inspection control takes a label string, and the reply event carries the same label. When a step's `inspect` is `layout`, `columns`, `menu`, or `vitals`, it sends the corresponding control from the first four rows and waits for its event.

| Control | Purpose |
| --- | --- |
| `inspectLayout` | Emit `ui-layout` and related diagnostic events |
| `inspectColumns` | Emit `ui-process-columns`: columns, scroll position, sort, and grouping on the current page |
| `inspectMenu` | Emit menu state and items |
| `inspectVitals` | Emit `ui-vitals`: bounds of each reading in the overview band |
| `inspectText` | Emit `ui-text`: text across windows that overflows, is clipped, or is truncated |
| `inspectProcessSampling` (with `pids`) | Emit `process-sampling`: sample sequence, list/counter completion state, and per-PID details for `pids` |
| `dumpRows` | Emit `rows`: key, title, depth, member count, and readings of each row on the current page |
| `scrollTrace` | Emit per-frame `scroll` events for every scrollbar over a time window |
| `delayProcessQuery` | Delay the next process-counter reply; debug builds only |
| `settle` (with `within`) | Emit `ui-settled` once the instance becomes idle |
| `exit` | `true`: exit the instance |

Additional details:

- `inspectLayout`: also emits `ui-conditions`, `ui-retained-frames`, `ui-work`, `ui-chart-work`, and `ui-memory`. Window details also include `ui-caption`, `ui-frame-duration`, and `ui-render-counts`. When chart layers are present, `ui-chart-states` is emitted as well. See [Layout inspection fields](#layout-inspection-fields) for `ui-layout` fields.
- `inspectColumns`: includes width, resizability, reorderability, required width, and bounds for each column.
- `inspectMenu`: reports open state, keyboard focus, hovered item (`hovered`), main menu (`items`, with empty strings for separators), and active submenu page (`submenuItems`). `menuScroll` and `submenuScroll` report bounds, `withinViewport`, offset, and max offset. Priority tabs report `focus.in` as `tab` with 0-based `focus.index`, clickable via `clickAnchor` on `menu-tab-<index>`.
- `inspectVitals`: readings are recorded elements whose names start with `vital-`.
- `inspectText`: checks laid-out text across all visible windows and reports only items flagged as issues; see [Text inspection fields](#text-inspection-fields).
- `dumpRows`: used to verify titles and sort order.
- `scrollTrace`: duration in milliseconds. During this period each scrollbar emits a `scroll` event every frame (offset, range, and thumb position) while also recording when `wheel` events are dispatched.
- `delayProcessQuery`: delay in milliseconds, up to 30 seconds.
- `settle`: idle means no commands awaiting replies and no windows with pending draw or presentation demand (`Window::has_frame_demand`) across three consecutive checks. `ui-settled` carries `settled` and `ms`; if still busy after `within` milliseconds (default 5000), it replies with `settled: false`. Timers are not counted.

### Text inspection fields

`ui-text` carries the matching `label`, a `windows` array, and `missing`. Each visible window repaints one frame and records its text; windows that do not finish painting within 3 seconds are omitted from `windows` and counted in `missing`. Each window entry includes `main` (whether it is the main window), window `title`, `scale` (logical pixels multiplied by `scale` yield device pixels), logical viewport `size` (`[width, height]`), number of inspected text runs `texts`, and `findings`.

Text is reported by both GPUI text elements and Argus custom-drawn text elements (table cells and `plain` text). `key` matches against the active language's catalog: exact matches first, followed by matching templates whose literal segments outside placeholders appear in order (templates with fewer than two literal letters, such as quotes or separators alone, are excluded). Text inside `invisible` or fully transparent elements and text exposing only line-height whitespace are skipped; overflowing a scroll container along its scroll axis does not count as clipping, and intentionally partial boxes (sticky floating headers, truncated previews) are treated the same way.

Fields of each item in `findings`:

| Field | Contents |
| --- | --- |
| `kind` | Issue kind: `overflow` (exceeds its own layout box without truncation), `clipped` (clipped by a non-scrolling container or window edge), or `truncated` (ellipsized) |
| `text` | Full original text |
| `shown` | Actual text shown after truncation (including ellipsis); provided only for `truncated` |
| `key` | Locale catalog key when the text matches a UI string, or `null` for dynamic data |
| `filled` | `true` when the text came from a template populated with runtime values whose length varies with data |
| `role` | `cell` for text inside a table cell, or `null` otherwise |
| `bounds` | Element layout box `[x, y, width, height]` in logical pixels (window client coordinates) |
| `ink` | Actual painted text bounds `[x, y, width, height]` in logical pixels: line widths horizontally, and font ascent plus descent vertically (excluding leading, or line height when smaller) |
| `clip` | Effective clip rectangle `[x, y, width, height]` for `clipped`, or `null` otherwise |
| `edges` | Overflowed or clipped edges, drawn from `left`, `right`, `top`, `bottom` |

### Memory inspection fields

`ui-memory` reads entry counts and buffer capacities from existing caches; byte fields end with `Bytes`:

| Field | Scope |
| --- | --- |
| `icons` | Source PNG bytes held by the UI, built GPUI encoded copies, and already-decoded frame pixels. Each category deduplicates shared objects; inspecting does not trigger decoding |
| `metadata` | Collector file-metadata cache entries, pending entries, and source PNG bytes. The UI typically shares raw PNGs with this cache, so the two source-byte totals overlap |
| `tables` | Two-generation layout key counts and capacities for mounted tables, text-run and glyph-array capacities deduplicated by layout object, plus cell and name slot capacities |
| `timeline` | Metric, process, and group series counts and sample counts. `sampleCapacityBytes` sums element capacities across sample queues and the shared timeline |
| `recentHistory` | Recent 10-minute samples published by the active recorder, retained time span, frame count, and gap count. `valueCapacityBytes` counts the capacities of sample-value arrays. `null` when no active recorder exists for the current directory |
| `snapshots` | After deduplicating the UI snapshot and latest collector snapshot, counts process-row vector capacity separately from other directly read vectors (system CPU cores, process GPU engines, sessions, leak annotations, and hardware devices) |

Capacities represent container storage capacity for elements. Windows private commit and working set remain authoritative from the window probe's process counters.

## Layout inspection fields

All top-level fields of `ui-layout` (other than `event` and `label`) are listed below, grouped by UI area. Nested fields are documented in the `about` descriptions of the step files that inspect them.

<details>
<summary>All top-level fields of layout inspection</summary>

| Field | Contents |
| --- | --- |
| `page` | Current page, matching the values of the `page` control |
| `keyboardFocus` | Keyboard focus: `titleSearch` for the title-bar search box, `<page>Search` for per-page search boxes, `page` for the page itself, `other` for anything else, or `null` when unfocused |
| `selectedRow` | Title of the selected row on the current page, or `null` if none |
| `inspector` | Fixture only: `opening` window sequence, `rows` count, `selectedRow` index, and `columnWidths`; preserved when replaced, `null` once closed |
| `pickedRows` | Titles of all multi-selected rows on the Processes page in list order; empty array when zero or one row is selected |
| `processTree` | Processes page view, visible row and child counts, expanded parent count, search state, row titles, whether sorting is paused, and whether the selected row is fully in view (`selectedInView`) |
| `treemap` | Distribution view metric (`mode`), chart size (`panel`), blocks (`blocks`), and the block the hover card points to (`card`); `null` in other views |
| `visibility` | Whether **Hide system processes** is enabled on the current page, plus PIDs of listed processes |
| `userGroups` | User-grouping mode, whether grouping is active, session users, and group titles |
| `vitals` | Whether the Processes overview band is shown, its height (`height`), target height (`target`), and whether its transition has finished (`settled`; see [rounding](#units-and-fixture-values)) |
| `dialog` | Kind, title, position, and scroll state of the topmost dialog, or `null` when no dialog is open |
| `toasts` | Text of currently visible toast notifications |
| `star` | Whether the Star prompt card is visible and whether reminders are enabled |
| `pageBar` | Compactness level of the page bar, whether top tabs show icons only, whether window picking is active, whether the crosshair button sits to the left of **More actions**, the left edge of the view buttons `viewsLeft`, and sidebar `sideMarker` |
| `caption` | Whether **Always on top** is enabled, whether the pin button is in the client area, and whether dragging works beneath title-bar buttons |
| `device` | Selected device identifier on the Performance page |
| `performance` | Listed and hidden devices, devices showing names (`named`), and their order on the Performance page, CPU chart mode and core grid, kernel time, and disk details |
| `cpuPlot` | Bounds array `[left, top, width, height]` of the CPU overview plot area, or `null` if not drawn |
| `performanceScrollY` | Vertical scroll range of the Performance details card; 0 when content fits without scrolling |
| `performanceCardHeight` | Content height of the Performance details card, or `null` before first layout |
| `cpuTemperatureHistory` | Count of the latest 60 CPU temperature samples, missing-sample count, and latest reading |
| `history` | History page range, view, selection, curves, data points, and hover position, process-table selected row and focus (`tableSelected`, `tableFocused`), and range dialog (`pickerState`) |
| `watch` | Process watch PID, status, run count, data points, missing count, and curves on the History page |
| `watchAction` | Fixture only: most recently issued process-watch action |
| `sections` | Highlighted section in both pages' lists, card left offset and width, visible section and card counts after search (`search`), collapsed cards (`folded`), and the section at the top of the viewport (`atTop`) |
| `settingsScrollY` | Vertical scroll range of the Settings page |
| `settingsTop` | 0-based index of the section at the top of the Settings viewport |
| `aboutScroll` | Scroll range, current offset, scrollability, and at-bottom flag of the About page |
| `diagnosticCopy` | Fixture only: text copied by **Copy diagnostic information** |
| `diagnosticCopyReady` | Fixture only: whether diagnostic information has been copied |
| `tray` | State of the tray hover card, quick panel, taskbar monitor panel and cards, and whether the sampler treats the main window as visible |
| `monitors` | Window state, settings, display, and panel contents for desktop and taskbar monitors, per-row readings and color levels (`level`) on the desktop monitor, and thresholds configured on the Components page (`thresholds`) |
| `nativeWindow` | Main window visibility, maximized state, always-on-top state, physical client dimensions, and whether they match the viewport |
| `width`, `height` | Viewport width and height |
| `scaleFactor` | Effective scale factor (product of system scale and UI scale) |
| `remSize` | Root `rem` size |
| `animations` | Whether **Interface animations** and **Window transitions** are enabled, whether Task Manager entry points fade in (`taskManager`, the preference), plus the chart animation mode |
| `graphics` | Requested rendering mode and adapter from settings, plus the adapter and software flag actually used by the window |
| `systemBackdrop` | Whether system backdrop material is available, used to verify solid-color fallback; see [Related tests and tools](probe.md#related-tests-and-tools) |
| `backgroundAlpha` | Opacity of the window background color; 1 under solid-color fallback |
| `sequence` | Sequence number of the most recently received snapshot |
| `timestamp` | Sampling timestamp of the current snapshot in Unix milliseconds |
| `processIcons` | Number of process icons retained for the current snapshot |
| `allocationHeadroomBytes` | Memory headroom in bytes for optional rendering allocations, taking the smaller of available memory and job memory-limit headroom |
| `skippedRequest` | Fixture only: most recently skipped command and its arguments, excluding periodic polling reads |
| `lastCopy` | Fixture only: most recently copied text |
| `tableCsv` | Fixture only: default filename `name` and full CSV text `content` for table export |
| `configTransfer` | Fixture only: configuration export or import `action`, filename or version, and configuration JSON `content` |

</details>

### Units and fixture values

Fields marked "Fixture only" are `null` under live data, except `diagnosticCopyReady` which is `false`. `width`, `height`, `remSize`, `cpuPlot`, `performanceScrollY`, `performanceCardHeight`, and `settingsScrollY` are in logical pixels; multiplying by `scaleFactor` gives physical pixels. `nativeWindow` client dimensions are in physical pixels.

At fractional scaling, element bounds round to device pixels, so logical-pixel readings can differ from their target by less than one physical pixel (for example, 138 reads as 137.6 at 125%). Accordingly, `vitals.settled` checks whether the overview band height is within one physical pixel of its target, and `pageBar.sideMarker.fullWidth` likewise checks whether the selected sidebar item reaches within one physical pixel of the visible right edge.

Under mock fixtures, copy operations (menus, shortcuts, and copy buttons in the details pane) do not write to the system clipboard and instead store the text in `lastCopy`. `tableCsv` is used to verify filenames, headers, filtering, and row order.

`settings` and `components` under `sections.folded` list keys of cards collapsed because their parent feature is turned off (`SectionCard::folded`), in page order, such as `aiAccessStatus`. Cards mid-collapse animation are already included; both lists are empty while searching.

`sections.atTop` reports the section at the top of the viewport on both pages (`key`) and how far its top edge sits above the viewport top (`above`, rounded to one decimal place; negative when the first section is scrolled to the top). When content above the viewport grows or shrinks, the page preserves that section's position so both values remain unchanged.

### Monitor, tray, and History page fields

`monitors`, `tray`, and `history.pickerState` export diagnostic state for monitors, tray flyouts, and the History custom-range dialog. Full field definitions live in `src-gpui/src/frontend/inspect.rs` (and projections in `shell/taskbar.rs`); common groups are summarized below:

| Group | Key fields |
| --- | --- |
| `monitors` | Number format, readings, overflow, offsets, position adjustment, hover highlight, rename popup, and `desktop.spots` |
| `tray` | Flyout state (`adjust` / `cut` / `detail`), glide position (`gliding` / `rect`), and work-area scrolling |
| `history.pickerState` | Custom-range dialog state: `range`, `column`, `picking`, and `overview` |

`monitors.taskbarReach` reports monitor reach in pixels at 100% scale; the first read triggers calculation for the next 5 seconds and reflects the current value after one refresh. `monitors.taskbarLit` reports the highlighted region in physical pixels; the name-box input is `taskbarName` in `formValues`, and the restore-default anchor is `taskbarName-reset`.
