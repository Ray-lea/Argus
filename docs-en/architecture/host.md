# Native Host

This page describes the modules and mechanisms of the native host: startup and sampling scheduling, window and shortcut handling, system tray and both monitor windows, settings and data, disk-read markers, restarting Explorer, launching programs with standard permissions, and updates.

## Startup and Runtime

`src-gpui/src/lib.rs` orchestrates application startup: it first dispatches installer, task-launch, service, and Task Manager helper modes, then loads settings, diagnostic logging, single-instance IPC, the sampler, and the GPUI window. Before exiting or restarting for an update, `shutdown_all` tears down the sampler, shell threads, and single-instance IPC in order. After the update installer starts, `exit_now` performs the same cleanup as a normal exit (persisting window placement and UI preferences, clearing the disk-read marker, and calling `shutdown_all`) before terminating immediately.

`admin.rs` handles administrator startup and privilege handoff before window creation. The Settings page applies switches immediately, while onboarding applies them upon completion; see [Administrator Startup](administrator-startup.md). Before installation or uninstallation, `argus.exe --argus-close-copies` terminates UI copies in the administrator startup and Task Manager replacement directories to release the single-instance lock and files pending replacement.

`native_runtime.rs` provides the statically typed `HostServices` (`Host`), a coalesced `HostEvent` queue, and main-thread scheduling without a dynamic service locator. State owned by `Host` is defined in modules that do not reference it: shortcut rules and state machines live in `hotkey.rs`, update state in `update_state.rs`, and tray anchor geometry in `tray_anchor.rs`.

`app_command.rs` defines strongly typed `AppCommand`, `AppReply`, and `HostActionError`, and `execute` in `commands/dispatch.rs` routes each command to its use case. Background commands are scheduled directly on `cx.background_executor`, and password credentials are passed by value as `SecretString`. Polling commands such as system debugger queries return optional text via `AppReply::OptionalText`; the UI uses `Heard<String>` to distinguish unanswered, answered empty, and populated text, deduplicating identical replies.

`commands.rs` and `commands/` (`dispatch`, `history`, `process`, `services`, `settings`, `updates`) connect application use cases through port adapters. `errors.rs` translates structured errors into localized UI copy at the host-UI boundary, and `autostart.rs` manages the sign-in startup entry. For platform responsibilities, see [GPUI Development](../development/gpui.md#platform-boundaries).

`crates/argus-app` serves as the UI-independent application layer, defining the `PrivilegeRouter`, `ShellPort`, `GraphicsPort`, and `DialogPromptPort` ports in `ports.rs`. `commands.rs` returns `AppActionError`, the settings module is split into `settings/{store,monitors,graphics}.rs`, and UI preferences are persisted by `FilePreferenceStore` in `preferences.rs`.

`crates/argus-service` uses protocol version 13 (`PROTOCOL = 13`) with `Reply::ProtocolMismatch`. `VerifiedService` caches the verified service PID and synchronization handle (5-second TTL), and `HostSnapshotPoller<T>` provides a non-blocking worker thread and double-buffered cache for the network, disk, and sensor clients.

Service and driver maintenance is handled by `ServiceState`, `ManageServiceAction`, `install/{scm,health,tx,uac}.rs`, `driver/{probe,plan}.rs`, `pe_version.rs`, and `uac.rs`. They return structured `ServiceIssue`, `DriverError`, `AdminError`, and `HandleFailure` values to the host.

## Sampling Scheduling

Once the collector finishes its baseline setup, the sampler produces the first snapshot at the end of the shortest sampling interval (250 ms). Foreground, background, and pause settings loaded during startup preserve this initial deadline; subsequent snapshots are scheduled from the first sample timestamp at the chosen interval.

Task Manager replacement still confirms readiness and shows the window only after the first snapshot reaches the UI.

When the window is minimized or hidden, charts pause rendering while sampling continues at the corresponding background interval, calling `Collector::set_background` to reuse cached priority and efficiency-mode properties for running instances. Periodic sampling also triggers idle reclamation of daily history indices and stale service configuration caches. When the window is restored, a fresh snapshot is requested so the elapsed interval is shown using actual sample timestamps.

While the tray flyout is open, or while the desktop monitor or taskbar monitor is visible, the sampler's window probe calculates the interval as if the window were visible so readings update at the foreground refresh rate.

## Window and Shortcuts

The platform host manages the window, system tray, and global shortcut. Hotkey registration on the main window and `WM_HOTKEY` handling live in `shell/hotkey.rs`, wired into the state machine via `Registrar` in `hotkey.rs`.

### Deciding Whether to Show or Hide

Pressing the global shortcut hides the main window if it is currently in use, or brings it to the front otherwise. "In use" means either the main window is the foreground window, or the foreground window is the taskbar (including the hidden icons overflow) or null while the most recent other foreground window was the main window.

Because clicking the taskbar makes the taskbar the foreground window first, the host tracks the most recent non-taskbar foreground window via `EVENT_SYSTEM_FOREGROUND`.

Clicking the tray icon or taskbar monitor additionally checks visibility: the taskbar monitor is a non-activating child window, so the foreground window after a click does not necessarily reflect the app the user was just using. The main window is hidden only when all of the following hold:

- It is visible and not minimized.
- It is not cloaked (`DWMWA_CLOAKED`), which includes windows on other virtual desktops.
- It is not covered by another app's normal window.

Being covered means a window above it overlaps its center and at least one third of its area (`activation::covered`); topmost windows, tool windows, and click-through overlays do not count.

### Page After Restore

The host's `HostEvent::Restored` event (traced as `argus-restored`) distinguishes restoring from the tray, restoring from minimized, and the first show of the process. On subsequent tray restores, the UI follows the `trayPage` preference: by default it keeps the current page, and when set to `default` it switches to the page configured by `startPage`; open dialogs keep their context.

The first show follows the startup page selection, so restarting after an update still returns to the page shown before the update.

### Window Transitions

`window_motion.rs` fades the window in place when showing, hiding to the tray, minimizing, and restoring (180 ms in, 140 ms out), controlled by the standalone `motion.window` preference.

While enabled, DWM window transitions are suppressed only during a fade and while the window is minimized or hidden, so every restore path presents a fade-in. While the window is visible, DWM transitions stay enabled so maximizing, restoring from maximized, and snapping keep native system animations.

The title bar minimize button sends `SC_MINIMIZE`; when transitions are enabled, restoring from the taskbar or direct show requests from other programs also fade in. Requests from other threads are dispatched to the window thread.

When the preference is turned off, the host ends any active fade, removes its temporary layered opacity style, stops the timer, and releases DWM transition suppression and native minimize/restore interception.

### Window Placement

`src-gpui/src/window_state.rs` saves the normal window rectangle and maximized flag from `WINDOWPLACEMENT`: it saves after moving or resizing ends and flushes again before closing or exiting. Window placement is stored in the same file as UI preferences; see [UI Preferences](#ui-preferences).

When started hidden, restoring the maximized state is deferred until the first show, and minimized state is never restored. Test instances do not restore window placement.

If the GPUI context is mid-update, the window coalesces and defers display-change notifications to avoid native callback re-entrancy crashes at startup: restoring a cross-monitor placement can synchronously trigger display-change callbacks inside `SetWindowPlacement`. Once the window borrow is released, it reads the latest display and refresh interval; when the context is idle, notifications are handled immediately.

## File Drag and Drop

File drag and drop is handled jointly by frontend OLE drop targets and native Windows file-drop messages. An administrator window uses the native file-drop channel to accept drops from standard-permission programs; decoding caps file count, single-path length, and total length before forwarding to the existing file-lock query.

When the window is destroyed, the message subclass is removed and the host reference is released. See [DragAcceptFiles](https://learn.microsoft.com/en-us/windows/win32/api/shellapi/nf-shellapi-dragacceptfiles) and [ChangeWindowMessageFilterEx](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-changewindowmessagefilterex).

## System Tray

`shell.rs` centralizes shell state in a static `ShellRuntime`, splitting window procedures, foreground tracking, GDI icon drawing, and flyout behavior across `shell/{gdi_icon,foreground,main_wndproc,flyout}.rs`. Tray creation, tooltip updates, and icon updates run on a dedicated thread in `shell/tray.rs` calling Windows Shell, while the sampling thread and UI only submit the latest state. Stale tooltips never queue up if Explorer stalls—the latest state is applied once it recovers—and `TaskbarCreated` plus subsequent updates rebuild the tray icon.

On exit, icon removal is given at most 100 ms so tray failures never block window shutdown.

### Tray GUID

The tray GUID is stably derived from the application identifier and normalized executable path; creation, modification, Explorer rebuilds, and removal all pass the same `guidItem` and `NIF_GUID`.

Version, tooltip text, language, and update badges do not affect the GUID. In-place upgrades at the same path keep the existing identity, while development/test identifiers and different executable locations stay isolated. Windows binds tray GUIDs to the executable path; see [NOTIFYICONDATA Troubleshooting](https://learn.microsoft.com/en-us/windows/win32/api/shellapi/ns-shellapi-notifyicondataw#troubleshooting).

### Live Tray Icon

The live tray icon (`shell/tray_icon.rs`) is rasterized on the tray thread at `SM_CXSMICON` dimensions:

- Trend and share dot matrices have integer-pixel layouts for 16, 20, 24, and 32 px; other sizes pick the layout that scales by an integer factor with the least leftover margin and center it so dots always land on whole pixels.
- The tray thread keeps the latest 6 readings to display columns in Trend mode.
- Digits in Number mode extract coverage from GDI grayscale antialiased text in `shell/gdi_icon.rs`, reusing a single GDI DC, DIB, and font handle while Number style is active and releasing them immediately when switching styles or destroying the tray icon.
- Glyph color reads `SystemUsesLightTheme` and updates on `WM_SETTINGCHANGE`.

Before submitting an update, the quantized visual key (`VisualKey`) and tooltip sync state are compared; if the visible state is unchanged, waking the background thread, canvas rasterization, and `Shell_NotifyIconW` are all skipped.

### Tray Callbacks

After adding the icon, it is switched to `NOTIFYICON_VERSION_4`, changing callbacks to:

- Low word of the callback parameter carries the event, and `wParam` carries anchor coordinates.
- Right-clicks arrive as `WM_CONTEXTMENU`.
- Hover arrives as `NIN_POPUPOPEN` / `NIN_POPUPCLOSE`.

When the hover card is enabled, `NIF_SHOWTIP` is omitted so the system tooltip yields to the card while keeping the tooltip string available to screen readers.

## Tray Flyout Window

The hover card, quick panel, and taskbar monitor panel (`frontend/tray.rs`) share a single GPUI popup window (`WindowKind::PopUp`), created on demand and hidden between uses.

### Pre-Creation

Creating a new window initializes a renderer, swap chain, and glyph atlas, and in development builds also compiles shaders on the fly. On an i5-13500HX, creating the window takes ~30 ms in a release build and ~0.6 s in a development build, whereas showing an existing window up to the start of its fade-in takes ~10–20 ms.

When the tray icon or taskbar monitor receives pointer movement (`WM_MOUSEMOVE`), the popup window is pre-created on demand and lays out the quick panel once off-screen at full transparency, completing text layout and glyph rasterization ahead of time and recording its height. Hiding to the tray or starting in background mode does not pre-create the popup window, avoiding a second GPUI window, swap chain, and glyph atlas while unused.

Once the flyout closes, cached curves, process lists, and taskbar preview textures are released immediately and render caches are flushed. When the main window is hidden or minimized, `memory_pressure.rs` compacts only the process-lifetime `GetProcessHeap` default heap (avoiding private heaps destroyed concurrently by worker threads) and releases unused segments and LFH caches via `HeapOptimizeResources`. After the **Free memory when hidden** timeout elapses, the host destroys the hidden popup window, clears DirectWrite preview state and remaining icon decode buffers, and trims the working set.

### Positioning and Fade-In

The host computes the anchor from `Shell_NotifyIconGetRect` and the monitor's work area (`tray_anchor.rs`). The popup displays in this sequence:

1. Show fully transparent at the previous height and complete layout.
2. If the height changed, reposition next to the tray icon, 12 px from the taskbar, using content height and client area (excluding invisible borders).
3. Fade in using layered window opacity.

The flyout is exempt from the inactive-window frame rate cap, so fade-in and fade-out render at the display's refresh rate.

### Activation and Right-Click

Outside test instances, the panel takes foreground activation and closes when deactivated; the hover card does not take activation.

Whether a right-click closes or opens the panel is decided at the moment the right mouse button is pressed. Pressing right-click on the tray icon first activates the taskbar, closing the panel before the subsequent right-click event arrives. The host records the button-down timestamp from `WM_RBUTTONDOWN` in the version 4 callback or from the taskbar monitor's matching message.

If the panel was visible at button-down, or began closing within 100 ms before button-down, that right-click counts as a close; otherwise the panel opens immediately regardless of how recently it closed.

### Hover Card

After Shell reports `NIN_POPUPOPEN`, a native timer (`SetTimer`) on the main window waits 400 ms before opening the hover card; `NIN_POPUPCLOSE` or a click cancels it. The GPUI executor's timer can be delayed by hundreds of milliseconds when the UI thread is busy, so it is not used here.

### Hidden Icons Overflow

When the icon sits in the hidden icons overflow flyout, the anchor switches to the overflow window's rectangle, placing the card or panel above it. The overflow is identified as a top-level window at `WindowFromPoint` belonging to the taskbar process that is not the taskbar itself (`TopLevelWindowForOverflowXamlIsland` on Windows 11).

Because that overflow closes as soon as it loses activation, the panel does not take foreground focus. The popup window's subclass answers `WM_MOUSEACTIVATE` with `MA_NOACTIVATE` (GPUI otherwise activates on click) and installs an `EVENT_SYSTEM_FOREGROUND` WinEvent hook to close the panel when another window takes the foreground.

## Desktop Monitor

The desktop monitor (`frontend/monitors.rs`) is another GPUI popup window, created when enabled and removed when turned off.

### Rendering Readings

The UI draws only the readings, implemented in `frontend/monitors/desk.rs`: the **Panel** (**List**, **Curves**, and **Gauges**) and **Strip** layouts share the same grouping and value formatting, and style previews on the Components page call the same function. Curves pull from the main window's timeline, and paired disk or network rates normalize to a shared scale.

High and critical severity levels are evaluated against the configured thresholds (`heat` in `argus-view-logic`). `monitor_projection::gauges` computes each reading's value and instantaneous level, and `Heat` in `frontend/monitors.rs` settles them across samples using the hold duration; the desktop monitor and taskbar monitor share the settled results. The tray icon's CPU level is settled separately by the host in `shell::set_tray_reading`, with thresholds synced at tray creation and whenever thresholds change.

`frontend/monitors.rs` uses visual-equivalence checks and a bounded glyph-width cache to filter subpixel floating-point jitter, avoiding redundant full layouts and unnecessary `SWP_FRAMECHANGED` calls when styles have not changed. Closing the monitor or changing displays cleans up subclass hooks, preview atlas textures, and idle heap pages.

### Window Behavior

The host's subclass procedure in `shell/desk.rs` handles system-side window behavior:

- Replies `MA_NOACTIVATE` to `WM_MOUSEACTIVATE`.
- Captures the pointer on left-button down, moves the window by screen pointer delta clamped to the work area of the pointer's display, and treats motion as a drag only after crossing the system drag threshold.
- Emits `HostEvent::DesktopMonitor` on release to save the physical coordinates of the client area's top-left corner.
- Double-clicking shows the main window.
- Right-clicking runs a native menu inside the subclass procedure—just like the tray menu—without nesting a message loop inside GPUI event handling.

Always-on-top toggles `HWND_TOPMOST` / `HWND_NOTOPMOST`, while opacity and click-through use layered window `LWA_ALPHA` and `WS_EX_TRANSPARENT`.

### Position and Size

The window first shows off-screen to finish layout, then moves to the saved position using its content width, content height, and client area (excluding invisible borders). Strip width uses the rightmost extent laid out across groups, wrapping at the work-area width minus 24 px on each side. If the saved position does not fall on any display, the window is placed at the top-right corner of the primary display's work area.

When the size changes, the window keeps its right edge if its center lies in the right half of the display, or its left edge otherwise, then clamps back into the work area. Moving to a display with a different scale factor repositions the window for the new scale.

### Reading Cards

During painting, each group records its bounds (`desk::Spots`, keyed by the group's first reading), converts them to client physical coordinates, and passes them to the host (`shell::desk::set_spots`). The subclass requests `TME_HOVER` and `TME_LEAVE` on pointer movement (`shell/desk/hover.rs`). Once the pointer rests over a group for the system hover duration, it emits `DesktopMonitorEvent::Rest` to request that device group's reading card. Moving to another group after resting requests the new card immediately, while gaps between groups leave the card unchanged; the card slides to the new group just like the taskbar monitor's card (see [Switching and Closing Cards](#switching-and-closing-cards)).

The card is the same reading card (`Kind::Detail`) used by the taskbar monitor, opened via `Desktop::desk_card`. The anchor carries the monitor window's client rect (`Anchor::aside`), positioning the card beside the window rather than beside the taskbar:

- When the window is less than twice as wide as it is tall (a panel): opens to the right of the window, or to the left if it does not fit, aligned with the top of the group.
- Otherwise (a strip, or a short panel with few readings): opens below the window, or above if it does not fit, centered on the group.

`WM_MOUSELEAVE` is forwarded to GPUI as usual and does not close the card. The UI polls pointer position and closes the card 350 ms after the pointer leaves both the monitor window and the card (`Desktop::watch_monitor_card`). Left- or right-button press emits `DesktopMonitorEvent::Press` to close immediately. In click-through mode the window receives no pointer messages and opens no cards.

## Taskbar Monitor

The taskbar monitor (`shell/taskbar.rs`) is a layered child window of the chosen display's taskbar, running on its own message-loop thread `argus-taskbar`. Cross-thread parent/child windows share an input queue, so isolating it on a dedicated thread keeps a busy UI thread from blocking the taskbar and limits any Explorer stall to that thread. The window uses `WS_EX_NOPARENTNOTIFY` so creation and destruction do not notify Explorer.

### Multiple Displays

On the Components page, **Display** defaults to **Main display** and always follows the system's primary monitor, or a specific display can be chosen and remembered by device path (falling back to GDI name when Windows omits the path). For user-facing behavior, see [Display](../guide/resident-mode.md#display). The monitor attaches to the taskbar matching the chosen display:

- **Main display selected**: `Shell_TrayWnd`.
- **Another display selected**: the `Shell_SecondaryTrayWnd` located on that display (`MonitorFromWindow`).

If the chosen display is disconnected or has no taskbar, the monitor temporarily attaches to the primary display's taskbar and searches again every 2 s, or immediately on `WM_DISPLAYCHANGE` or `WM_SETTINGCHANGE`. Once the chosen display's taskbar is found, the monitor detaches from the fallback taskbar and reattaches to it.

Explorer maintains a single `Shell_TrayWnd` and moves it when the primary display changes. On `WM_DISPLAYCHANGE`, the monitor checks whether the chosen display is still present and whether its primary status changed; if it differs from when it attached, it re-searches. For example, switching projection modes with Win+P can temporarily make a secondary display the sole display so the monitor attaches to `Shell_TrayWnd` on it; restoring Extended mode moves `Shell_TrayWnd` back to the original primary display and reattaches the monitor to the chosen display's `Shell_SecondaryTrayWnd`.

Secondary taskbars lack a tray area and widgets button, so readings are placed before the trailing clock: available space reserves 160 px at the end of the taskbar for the clock (72 px on a vertical taskbar, both DPI-scaled). On classic taskbars, the monitor likewise shrinks the taskbar's button band; see [Position on Windows 11 and Windows 10](#position-on-windows-11-and-windows-10).

### Text Rendering

Taskbar monitor text is configured via DirectWrite to match the main UI. On every sample, the UI submits each reading's label, value, and maximum width (`taskbar_layout` in `argus-view-logic`, rendered by `shell/taskbar_draw.rs`), and the taskbar thread lays them out at the taskbar's DPI:

- Defaults to Segoe UI Variable Text like the main UI, or uses the configured taskbar monitor font (`TaskbarMonitor::font`); if that font is missing, a symbol font, or lacks Latin characters, it falls back to the default font. Tabular digits are enabled and font fallback follows the UI language. Changing the font rebuilds the painter and discards widths reserved under the previous font.
- Labels use Regular and values use Medium, targeting weight 500 precisely on the weight axis; Semibold strokes bleed together at taskbar font sizes.
- Glyphs sample coverage at three subpixels per pixel, combine into a single value, and apply the system text rendering parameters' gamma and contrast correction.
- Pixels are tinted as premultiplied BGRA and presented via `UpdateLayeredWindow`.

Earlier GDI grayscale antialiasing offered only a few coverage levels, snapped curves to coarse steps, and skipped gamma correction, making light text on dark taskbars look blurry and jagged.

### Styles and Sizing

Style dimensions are authored for the 48 px Windows 11 taskbar and scale between 0.85× and 1.25× with actual taskbar height (`taskbar_layout::size_scale`), filling most of the taskbar height. The four styles are:

- **Labels**: 15 px text on a 48 px taskbar with ~4 px padding above and below two rows; 13 px (the UI base font size) on a 40 px Windows 10 taskbar, still in two rows.
- **Curves**: a rounded tile per reading with label and value on top and a sparkline below. The UI submits the latest 40 samples from the timeline normalized to 0–1 on each reading's scale, and the thread draws the area fill and stroke in the device's color.
- **Capsules**: a 30 px tall rounded capsule per reading with a device-colored dot, label, and value on a single line.
- **Large figures**: a 12 px device-colored label beside a left-aligned 20 px figure with a smaller, dimmer unit.

All four styles are laid out by the same function (`taskbar_layout::lay_out`), caching text formats by font size.

In **Labels**, **Capsules**, and **Large figures**, reserved value width tracks the widest value actually seen in the last 60 seconds (`taskbar_layout::Reserve`, kept on the taskbar thread) rather than permanently reserving space for rare wide values. Changing number format or byte units recomputes reserved widths under the new formatting immediately. **Curves** and panel previews use fixed widths sized to the widest possible value.

### Vertical Taskbars

Vertical taskbars (taller than wide) switch to `taskbar_layout::lay_out_column`: readings stack top to bottom with the label above the value, scaled to taskbar width. If the value and unit do not fit together, the unit moves after the label; if it still does not fit, the unit wraps onto its own line. Fit is decided using each value's maximum possible width so row height never jumps as readings change.

### Placement

Measured on Windows 11 build 26300 at 2560×1440, 100% scale, a vertical taskbar behaves as follows:

- 48 px wide.
- The tray area `TrayNotifyWnd` sits at the bottom and matches the bounds of the tray buttons.
- The hidden `Start` window tracks the Start button's position.
- When buttons are centered, they are symmetric around the taskbar midpoint, shifting upward together when pushed by the tray.

Symmetry holds on horizontal taskbars as well: with the Start button at 796 on a 2560 px taskbar, buttons end at 1765.

From this, the thread computes available slots (`taskbar::rooms`), whose count depends on button alignment:

- **Native Windows 11 taskbar with centered buttons**: two slots exist on both horizontal and vertical taskbars—one from the taskbar start (or after the widgets button if shown) to before the Start button, and one after the buttons to before the tray (measuring the button trailing edge symmetrically from the Start button). The slot selected by **Position** is tried first, falling back to the other if no reading fits.
- **All other cases**: a single slot runs from after the Start button to before the tray (and any widgets button beside the tray). The monitor sits near the tray end, and classic taskbars also narrow their button band to make room.

Positions are computed solely from window rectangles without querying taskbar buttons via UI Automation, so left- or top-aligned layouts only know the Start button's position. If the `Start` window cannot be read, available space starts from the taskbar edge.

All pixels keep at least 1/255 opacity so the entire region receives pointer input. Identical frames skip redrawing.

### Overflowing Readings

The monitor lays out only complete readings that fit, never splitting paired disk or network rates:

- `lay_out_within` records breakpoints after each label column or reading, skipping breakpoints that would split a reading. Scanning backward, it picks the first breakpoint that still leaves room for "+N" (`Layout::more`), or if "+N" does not fit anywhere, the last breakpoint that fits the readings alone.
- `lay_out_column` likewise truncates on whole readings and places "+N" underneath.

Omitted readings are recorded in `Layout::cut`. The thread updates `taskbar::cut` and notifies the main window on changes so cards and the panel can list hidden readings.

### Position on Windows 11 and Windows 10

On the native Windows 11 taskbar, buttons are rendered by XAML content, so the monitor overlays the empty space to the left of the tray or at the start of the taskbar. Placement consults `TaskbarAl`, `TaskbarDa`, the **Allow widgets** Group Policy (`AllowNewsAndInterests`), and whether the widgets package is present. When that policy is disabled, the taskbar hides the widgets button even though `TaskbarDa` keeps its value.

On classic taskbars, the monitor narrows the button band to make space. Primary-display buttons live in `MSTaskSwWClass` inside `ReBarWindow32`, and secondary-display buttons live in `MSTaskListWClass` inside `WorkerW`. On Windows 11, if the taskbar has no native XAML container and exposes a classic button band (such as StartAllBack), this layout is used as well. Vertical taskbars shorten vertically. Whenever Explorer relays out the button band, the monitor reclaims space against the new bounds.

The monitor lays out complete readings within the width or height the button band can yield while leaving space for the tray or clock. If Explorer enforces a minimum size on the button band, the monitor relays out against the actual bounds read back. If not even one reading fits, the monitor returns the space and hides temporarily. Subsequent refreshes reuse the known minimum size and re-evaluate when the button band relays out or system settings change.

The monitor records the button band's size and origin before and after narrowing relative to the parent client area. On shutdown, it restores the original dimensions if the band still matches the layout set by the monitor; translating the whole taskbar still restores cleanly, while a band resized by Explorer itself keeps its new layout.

### Tracking the Taskbar

Every 500 ms the thread checks the position, DPI, and Z-order of the taskbar and tray area (`TrayNotifyWnd`), repositioning and raising itself back to the top of its child Z-order when needed. When readings, geometry, and reserved widths are unchanged, layout and drawing are skipped and the layered window's `LayeredSurface` (GDI DC, DIB, and pixel buffer) is reused.

After an Explorer restart, the monitor reattaches via `TaskbarCreated` or invalid taskbar handle detection; while the taskbar is missing—or while the primary taskbar is standing in for a chosen display—it polls every 2 s. Turning off the taskbar monitor releases timers, unregisters the window class, removes the main window's preview texture (borrowing `&mut Window` directly inside the callback), and frees the DirectWrite painter and idle heap pages.

### Clicks and Panel

Left-clicks, right-clicks, and pointer arrival are forwarded to the main window:

- Left-click shows or hides the main window through the same path as the tray icon.
- Pointer arrival pre-creates the popup window.
- Right-click opens or closes the monitor panel (`frontend/tray/monitor.rs`) anchored to the monitor's rectangle. Like the quick panel, it takes foreground focus and closes on deactivation.
- Resting the pointer for the system hover time (`TrackMouseEvent` with `TME_HOVER`) while no other flyout is open displays the card for the hovered section, described below.

Hovering over a reading opens that device's reading card (`frontend/tray/detail.rs`, `Kind::Detail`); hovering over "+N" opens the card listing hidden readings (`Kind::Cut`). Both open through `Desktop::taskbar_card` in `frontend/tray.rs`, sharing the tray hover card's popup window without taking foreground focus.

Panel options are generated by the UI from the Components page's reading options, with selected-but-omitted readings outlined in dashed borders. Toggling readings or switching styles updates settings while keeping the panel open and refreshed.

### Hover Highlight and Reading Cards

During layout, each visible reading and "+N" records its hit region (`Layout::spots`), extending halfway into the gap with its neighbors so regions tile the entire monitor. Two-row labels split their column vertically, while paired rates occupy one column together.

Adjacent readings in display order that open the same card merge into one block—same device (same unit within a device class, matched by device tone and device key consistent with `reading_card::Device`), such as CPU utilization, temperature, and power. A block is represented by its first reading (`Spot::target`); non-adjacent readings of the same device form separate blocks, and battery, up time, and "+N" each stand alone. The thread maps the pointer position to its block and records the union bounding box in screen coordinates (`shell::taskbar_hovered`), centering the card on the block. Moving within the same block changes neither the highlight nor the card.

A hovered block lights up if it has a card, leaving the rest unchanged to show which readings share that card. Layout also records each reading's highlight bounds (`Layout::lit`), lighting all items in the block together:

- **Labels**: the row height, 4 px wider than the column; paired rates combine into one highlight, spanning two columns in single-row mode.
- **Large figures**: the full reading height, 4 px wider than the reading.
- **Capsules**, **Curves** tiles, and "+N": each item brightens its own fill individually across the block.

In **Labels** and **Large figures**, gaps between adjacent items in the same block are filled as well (`Glow::rects`) and painted as one unified polygon: convex corners use a 4 px radius, and concave corners (such as an L-shape where CPU fills one column and only the top row of the next) use matching arcs capped at half the edge length. The highlight uses the taskbar button hover fill, painted beneath the readings with a 2 px margin from the taskbar edges across the taskbar axis. Battery and up time have no card and do not highlight on hover. The thread repaints only when the hovered block changes.

The hidden-readings card uses the same values submitted to the taskbar monitor and updates on each sample; it closes automatically if all readings fit again.

Reading card contents are computed from the snapshot by `argus_view_logic::reading_card`: the device's primary reading and three summary stats, plus the top 5 applications aggregated by application (`model::application_key`) and the remainder total. The sparkline uses the latest 60 samples from the UI timeline. The card updates on each sample while freezing the list if a row's context menu is open.

GPU cards count only engines belonging to that GPU (matched by adapter LUID). Each application and the remainder sum usage per physical engine and take the busiest engine (`gpu_usage::aggregate`) rather than summing percentages across different engines. Per-process disk and network rates are totals across all disks or adapters, which device-specific cards note explicitly. When per-process network counters are unavailable, the card states that data is unavailable rather than showing zero usage. When a chosen network adapter is absent from the snapshot, the card keeps its name, notes it is not connected, and does not switch to another adapter.

### Switching and Closing Cards

After resting, moving the pointer to another block switches the card to that block. When both window transitions and Windows Animation effects are enabled, the card slides from its old position to the new one over 200 ms on the Fluent move curve (`theme::ease_move`), moving the window each frame without resizing (`shell::flyout::move_to`); when switching to a different device's card, new content also fades in over 150 ms. When animations are off, the card swaps in place immediately. Resting on battery or up time closes the card.

If the new content has a different height, the window resizes immediately after measurement and continues sliding with start and end positions recalculated for the new size. Switching blocks mid-slide starts from the card's current position.

Leaving the monitor (`WM_MOUSELEAVE`) does not close the card so the pointer can move onto it. The UI polls pointer position every 100 ms (`Desktop::watch_monitor_card`) and closes the card 350 ms after the pointer leaves both the monitor and the card. Left-click, right-click, or hiding the monitor closes it immediately: hiding or removing the taskbar monitor emits a leave event that closes only taskbar monitor cards, and polling also closes the card if its owning monitor is no longer visible even when the pointer is over the card.

### Style Previews

Style card previews in the panel are rendered by the host using the taskbar monitor's own layout and painter (`shell::taskbar_preview`): laid out for a 48 px taskbar, cropped by 4 px top and bottom, and composited as an opaque image over the taskbar background color. Previews redraw only when the first two readings, taskbar light/dark theme, or scale factor change, not on every sample.

Style cards on the Components page reuse the same preview, scaling down proportionally to fit without upscaling. Separate copies are kept if the panel and main window sit on displays with different scale factors; previews no longer displayed by the main window are evicted from its atlas.

### Stand-In Taskbar for Test Instances

Test instances (`--test`) never touch Explorer and instead attach to a self-created stand-in taskbar (`ArgusTestTaskbar`, containing a child `TrayNotifyWnd`), placed at the bottom of the Z-order without activation.

Test control `taskbarEdge` places the stand-in on any edge of the primary display (vertical stand-ins also include a hidden `Start` window); `taskbarLength` resizes it to test overflow layout. `taskbarDisplays` creates one stand-in per virtual display; when displays change, the primary stand-in stays and moves to the new primary display (matching Explorer's `Shell_TrayWnd`), while the remaining stand-ins are rebuilt.

## Settings and UI Preferences

`crates/argus-app/src/settings.rs` and `settings/{store,monitors,graphics}.rs` manage `settings.json`. Only values differing from defaults are saved—including inside nested groups such as desktop monitor, taskbar monitor, and history content. Unsaved settings take the reading version's defaults, so changing defaults requires no migration.

The UI thread never writes, flushes, or replaces `settings.json`. Settings commands executed in the background (tray, monitors, history, etc.) save through `SettingsStore::update`: the file is written to disk first, and readers see the new value only after the write succeeds; on failure, settings stay unchanged.

Commands for theme, display language, and global shortcuts run on the UI thread, mutating in-memory settings immediately via `SettingsStore::change` and persisting asynchronously on the background executor via `SettingsStore::save`. Each write snapshots all current in-memory settings and writes are serialized, so regardless of start order the file ends up with the latest state; when `update` writes from an older copy, it reapplies any subsequent in-memory changes so they are never clobbered.

- Theme and language commands reply immediately. If saving fails, the error is still surfaced as a notice while the change stays active for the current session and is written on the next save.
- Global shortcuts register the new combination first and reply only after saving finishes: on success the old combination is unregistered; on failure the new combination is unregistered, in-memory settings are restored, and Settings reports the save failure.

Before exiting (in the app quit handler, after `run` returns, and in `exit_now` before launching an update), `SettingsStore::flush` waits for in-flight saves and writes any unsaved changes. Reading settings never blocks on an in-flight save, keeping the window procedure and UI thread unaffected by disk flushes.

Host-requested exits (tray menu, window close, Exit button on About, etc.) first wait for in-flight UI settings commands to reply so queued settings commands (see [Settings Command Ordering](#settings-command-ordering)) can flush in order before entering app shutdown. This wait is capped at 2 seconds (`QUIT_WAIT` in `src-gpui/src/frontend/backend/settings_edit.rs`); on timeout, exit proceeds normally without saving unsent edits, and the diagnostic log records whether a settings command was in flight, how many were queued, and whether taskbar monitor edits were pending. `exit_now` before update installation and Windows session shutdown bypass this wait.

Full files written by v0.5.0 and earlier are pruned on the next save; on first launch of a new version, recording `seenVersion` triggers one save.

### Unreadable Settings File at Startup

If `settings.json` does not exist at startup, defaults are used; if its contents fail to parse, it is renamed to `settings.json.bad` and defaults are used. If the file exists but cannot be read (for example, held open exclusively by another program), startup retries every 100 ms and proceeds normally as soon as a read succeeds. Retry duration depends on launch mode (`SettingsStore::read_patience`): up to ~30 seconds for `--hidden` launches (typically sign-in autostart, where transient exclusive scans are common and no user is waiting for a window) and up to ~3 seconds for windowed launches.

If it still cannot be read, the session runs with defaults and never writes `settings.json` so the original file remains intact for the next startup. All save entry points on `SettingsStore` (`update`, `save`, and `flush` on exit) immediately return the startup read error without touching the file, and the UI reports a save failure. Once diagnostic logging initializes, the read failure is logged; when the main window first shows, a notice explains that changes will not be saved and that closing the locking program and restarting restores the original settings.

History recording and process observation are paused, along with opening, creating, moving, or clearing the history folder. Global shortcut registration and editing are paused. Settings explains the pause on the History and Keyboard shortcuts cards. Automatic and manual update checks, resuming downloaded updates, onboarding, and what's-new dialogs are also paused until the next normal startup.

### Settings Command Ordering

Every settings command replies with the complete settings object, stored in the UI under the same cache key (`Answer::Settings`). When a previous settings command is still in flight, `src-gpui/src/frontend/backend/admission.rs` decides how to handle the next one so user edits are never dropped:

- UI-thread commands (theme, language, global shortcut) run immediately. Their replies read settings on the UI thread and are never older than an in-flight reply.
- Other settings commands (toggles, tray, monitors, process rules, history, etc.) queue and run sequentially in issue order once the in-flight command replies. Because they read settings on a background thread, running two concurrently could let the earlier read arrive last and overwrite the UI with stale settings.
- Update settings (check, channel, route, proxy), background refresh intervals, and process rules each save as a group via a single command (`src-gpui/src/frontend/backend/settings_edit.rs`). These commands assemble their payload from the latest held settings only when dispatched, modifying only the chosen field: later queued edits include earlier results, and if an earlier edit fails, the later edit saves only its own change. Settings, onboarding, and the process context menu all go through this path.
- Checks such as whether a proxy matches the saved one or whether a program already has a rule are likewise evaluated against held settings at assembly time: immediately if no settings command is in flight, or after queuing otherwise (displaying the existing rule if found). Confirmation before creating a rule for a shared executable name (such as `node.exe`) from the process list is also shown only after confirming no rule exists yet.
- Taskbar monitor custom reading names and paired-rate order save one item at a time; each command carries only the changed item so a failed earlier edit is not written along with a later one.

Requests under other cache keys are page reads; duplicates while an earlier read for the same key is in flight are dropped because the in-flight reply already satisfies them.

### UI Preferences

`FilePreferenceStore` in `crates/argus-app/src/preferences.rs` implements the `PreferenceStore` port. UI preferences and window placement are atomically saved to `preferences.json` in the config directory, shared across launch entry points using that config directory. UI preferences are written only when changed by the user.

Preferences are stored under `values` and window placement under `window`, preserving other keys on update; see [Upgrading from Older Versions and Data](../guide/settings/updates.md#upgrading-from-older-versions-and-data).

### Preference Migrations

When previously saved values must also change on upgrade, `MIGRATIONS` in `crates/argus-view-logic/src/prefs.rs` runs sequentially by step number, once per profile. Preference changes and the completed step count are written in the same atomic file replacement, recording the step count in `migrations` inside `preferences.json`.

If a batch of preference writes fails (for example, disk full), it is retained and prepended ahead of the next write for that profile. Migrations run based on the step count stored in the file at write time rather than what was read at startup. If saving a migration fails, pending steps are saved alongside the next preference write while preserving choices made after the migration. If the file could not be read at startup (for example, locked by another program), already-recorded steps in the file are not re-executed; if all steps are recorded and no other changes exist, no write occurs.

Step 1 removes the History page's saved time range: v0.5.0 and earlier saved clicked ranges even though opening History always defaulted to the last 1 hour.

## Data Directories and Identifiers

The configuration directory stores `settings.json` and `preferences.json`; the local data directory stores update files, diagnostic logs, and the disk-details read marker.

Release identifiers come from `resources/app.json`. Development builds append `.devbuild` and a stable workspace fingerprint so separate workspaces isolate their settings and single-instance locks; tests can also pass an explicit isolated identifier.

## History

All builds default to storing history under `history` in the application's local data directory. `StorageController` in `crates/argus-app/src/sampler.rs` coordinates history and process-observation storage actions (`pause_history`, `resume_history`, and `clear_history`) on the sampling thread.

`WatchRecorder` registers the active directory in an `ArcSwap` table and publishes chunk-shared observation snapshots so `WatchRecorder::query_series` can serve read-only queries without blocking the sampling thread. When executing a process-observation command, `commands::watch_process` holds the history-directory read lock until the sampling thread confirms. The sampling thread's `WatchSlot` tracks the active history directory and pause state, rejecting requests while paused or targeting a superseded directory; test instances without automatic background recording still sync the observation directory without starting background history writes.

### Changing the History Directory

Moving the history directory follows this sequence:

1. The host validates the path and performs a write test.
2. Through the sampler, recording pauses, observation files close, and background maintenance finishes.
3. All copies are staged on the target volume, verified by file length, and flushed to disk.
4. The staging directory is renamed to begin publishing.
5. Once all target files are in place, the new setting is saved, source files are cleaned up, and sampling resumes.

If the process exits mid-migration, the next use of the target directory either discards incomplete staging files or finishes an already-started publish.

### History Event Queries

`history_events` runs on a background command thread while holding the current directory read lock throughout. Parameters `from` and `to` are UTC milliseconds forming a half-open `[from, to)` range up to 400 days. The response contains `events` and `truncated`, returning up to 500 items sorted by start time descending.

Resource events provide `kind`, `from`, `to`, `peak`, `peakAt`, and `top`. When attributable process usage exists, `top` includes the name, share of all recorded process usage, and average over the recorded duration; otherwise it is `null`. Gap events provide `kind: "gap"`, start/end times, and `reason`.

## AI Access

While `aiAccess` is enabled, `src-gpui/src/automation.rs` runs a read-only named-pipe server on a background thread; `argus.exe --mcp` launched by an AI client acts as a stdio bridge translating MCP tool calls into pipe requests. Query types, responses, and the MCP protocol live in `argus_app::automation`, and the pipe transport lives in `argus_service::user_pipe`. For user instructions, see [AI Access](../guide/settings/ai-access.md).

### Pipe and Identity Verification

The pipe name is `\\.\pipe\Argus.Automation.<AppID>.<Session>.<User SID>`, created exclusively with `FILE_FLAG_FIRST_PIPE_INSTANCE`, limited to a single instance, and rejecting remote connections. Its DACL grants read/write access only to the current user, with a Medium integrity label so Low-integrity processes cannot write to it.

The server verifies the client token: same user, not inside an AppContainer, and at least Medium integrity. The bridge verifies the server token under the same rules; when Argus runs as administrator, a Medium-integrity bridge can still read its token, refusing the connection if it cannot.

Each connection handles a single request. Framing is a 4-byte little-endian length prefix followed by JSON, capped at 64 KiB for requests and 1 MiB for responses. Requests carry a protocol version (`PROTOCOL = 1`); mismatched versions are rejected before reading the query payload.

### Response Data Sources

Responses read the latest sample from `Host::latest()` and the current history directory while holding the directory read lock; they never trigger sampling or read disk details. Services and startup items reuse reads from `argus_app::commands`.

Numeric units are encoded in field names (`MiB`, `KiBps`, `Percent`) and rounded to one decimal place; timestamps are local ISO 8601 with UTC offset. `%LOCALAPPDATA%`, `%APPDATA%`, and `%USERPROFILE%` in paths are replaced with environment variable names.

### Bridge Process

`--mcp` branches before elevation and single-instance checks: the bridge neither elevates nor registers as an app instance. Standard output carries only MCP messages, and errors go to standard error.

Each tool call opens a fresh pipe connection. If the pipe does not exist, the presence of `<AppID>-sic` or `<AppID>-siw` windows distinguishes "Argus is not running" from "AI access is turned off". The last-access client shown in Settings is taken from the bridge's parent process, skipping launchers such as `cmd` and PowerShell.

The pipe server reads the bridge process's creation time during the connection. The host looks up the client-name cache by that connection's PID and creation time; on a cache miss, it verifies both against the latest snapshot before resolving and caching the client name. If creation time cannot be obtained or process identity cannot be confirmed, Settings shows a generic client name.

## Disk Details

`disk_details` reads identity, PCIe link info, and available health fields by physical disk index. NVMe and generic storage properties are read locally, while extended ATA/SAT/SCSI identity and health queries are supplemented by a running privileged service.

Details are fetched once per request; periodic sampling updates only regular disk metrics. For response fields and units, see [Disk Details Return Fields](core/disk-details.md#return-fields).

## Disk-Read Marker

The host brackets every disk-details read with a marker file (`disk_reads.rs`, mechanism in `crates/argus-app/src/read_marker.rs`): if the previous session ended abnormally during a read or its retention window, the next startup pauses automatic reads.

Because disk-details queries are answered by storage drivers, buggy drivers can trigger a blue screen after replying or hang indefinitely (see [Storage Driver Restrictions](core/hardware.md#storage-driver-restrictions)). Since the Details page can be restored on startup and reads on open, such a machine would otherwise crash on every launch.

Marker creation, retention, and evaluation work as follows:

- **Write**: Before issuing the query, the worker thread writes `disk-details-read.pending` to the local data directory and flushes it to disk (`FlushFileBuffers`), without involving the UI thread.
- **Retention**: After the read returns, the marker stays for 120 seconds before a background thread deletes it; any subsequent read resets the timer from its completion. In issue #133, blue screens occurred 8–35 seconds after the query returned, so the retention window is more than three times the longest observed delay.
- **Normal exit**: Deletes the marker, including on Windows session shutdown and before in-app updates. If a read is still in flight at exit, the host waits up to 300 ms and leaves the marker in place if it has not returned.
- **Marker present at startup**: Indicates the previous session ended abnormally during a read or retention window. The diagnostic log records one line containing only the disk index being read; opening the Details page skips reading and shows an explanation with a **Read anyway** button.
- **Resuming automatic reads**: User-requested reads proceed normally; once a read returns and survives the retention window, the marker is deleted and automatic reads resume. Until then, the marker remains—even across normal exits—so the problem does not recur automatically on later launches.
- **Detection and failures**: Abnormal exit detection checks only file existence; file contents are used solely to log which disk was read. Write, flush, or delete failures are logged without blocking reads; if deletion fails, the file is overwritten to indicate no pending read so the next startup treats it as absent.

A normal exit within 120 seconds of a read followed by a system crash falls outside the marker's coverage because Argus is no longer running and cannot tell whether the system remained healthy afterward.

## Diagnostic Log Rate Limiting

When the same failure persists, diagnostic logging backs off repeated reports across 1, 2, 4, 8, and 15 minutes, then reports at most once every 15 minutes; `suppressed_repeats` records how many duplicates were coalesced in between.

Each failure is rate-limited independently: new errors report immediately, and 1 minute of silence resets a failure's backoff. Queries and sensor statuses when the service is not running are coalesced, and code 1077 (never started) on a freshly registered service is treated as normally stopped.

## Restarting Windows Explorer

`crates/argus-app/src/explorer.rs` prepares a replacement Explorer before closing the old desktop.

### Verification and Preparation

`explorer.rs` verifies Explorer by desktop window, system image path, session, PID, and creation time. Before shutting it down, a replacement Explorer is created with its main thread suspended, parented to the old desktop process to inherit the original account's token, and checked to ensure account, session, elevation state, and integrity level match.

Both standard-permission and elevated desktops are recreated at their original privilege level. An elevated desktop requires Argus to be running as administrator and also supports administrator accounts without a split token.

Process and thread object DACLs and integrity labels are copied from the desktop token as well, preventing administrator-created objects from blocking the standard account from managing Explorer afterward. If preparation fails, the original desktop stays untouched and the unstarted replacement process is cleaned up.

### Replacing the Desktop

Once the replacement process is ready, the desktop is replaced in order:

1. Request the taskbar to exit and wait up to 5 seconds.
2. If the old desktop is still running, terminate that instance via the handle opened earlier and wait up to 5 seconds for exit.
3. If Windows already recovered the desktop, use that instance; otherwise resume the prepared Explorer.
4. Report completion once the new desktop and taskbar respond to messages continuously for 1 second.

Process termination entry points recognize the current desktop Explorer, and the file-lock dialog offers a **Restart** button for it as well.

## Launching Programs with Standard Permissions

`crates/argus-app/src/tasks.rs` and its submodules `tasks/{command_line,credentials,options,tokens,uac_pipe}.rs` handle **Run new task** and post-install launches. Worker threads hold the `RUNNING` atomic lock and RAII guard only for exclusive user-initiated launches so post-install and post-update automatic restarts are never blocked.

### Launching via the Desktop Shell

When an administrator process launches a program with standard permissions, the helper `argus.exe --argus-run-task` is created as a child of the desktop shell process, inheriting the shell's token—the account's original standard token in the interactive logon session, with the same drive mappings and device namespace as the desktop.

Because a parent-spoofed child inherits its creator's environment variables, the helper rebuilds its environment block for its own account before starting the target.

### Filtered Token Fallback

When no usable shell process exists or the helper cannot be created, Argus falls back to a standard token filtered from its own token. That token still belongs to the elevated logon session, so it cannot read the interactive session's DOS device directory and sees different mapped network drives.

For **Run new task**, once the helper process is created, fallback is used only if the helper explicitly reports that it did not start the target (shell was elevated or environment could not be rebuilt). Any other exit code—including crashes—is reported as the launch result so the target is never launched twice.

Post-install launches still fall back to a filtered token if the helper fails or crashes, because a duplicate Argus launch simply hands off to the running instance.

### Shell Selection

**Run new task** uses only an unelevated shell belonging to the same account as Argus; otherwise it uses a filtered token so the task stays under Argus's account.

**Launch Argus** on the installer finish page and post-update restarts (`argus.exe --argus-launch-installed`) delegate to the desktop account's shell. Even when UAC used another administrator's credentials, Argus still runs as the desktop account with the same token and logon session as launching from a shortcut later. When the shell itself is elevated (UAC disabled or built-in Administrator), Argus launches directly, matching every other launch in that environment.

### Multi-Identity Launches and One-Shot Elevation Helper

`tasks/tokens.rs`, `tasks/credentials.rs`, and `tasks/uac_pipe.rs` implement **Run new task**'s multi-identity options and **Enable all privileges**:

- **Other user (standard)**: Launched directly on the interactive desktop via `CreateProcessWithLogonW` with the working directory fixed to the system directory; password buffers are zeroized on drop by `WideSecret`.
  When opening documents or links, the worker thread reads the target user's environment under the validated target identity, reverts to the caller's identity, and launches the associated program. For environment differences when the target profile has not been loaded yet, see [Known Issues](../known-issues.md).
- **SYSTEM and TrustedInstaller**: On an administrator worker thread, duplicates the SYSTEM token from `winlogon.exe` and manages temporary impersonation with an `ImpersonationScope` RAII guard (calling `RevertToSelf` automatically on drop). For TrustedInstaller, starts the service on demand, verifies its fixed service SID, duplicates the primary token, and sets the interactive session ID and corresponding environment block.
- **Other user (administrator) and Enable all privileges**: Obtains the elevated token via `LogonUserW` and `TokenLinkedToken`, letting Secondary Logon configure window station and desktop access. When **Enable all privileges** is checked, `AdjustTokenPrivileges` enables every privilege present in the target primary token.
- **One-shot UAC helper**: The persistent privileged service `ArgusPrivileged` does not expose arbitrary program execution. When administrator rights are needed from a standard-permission session, the host creates a single-instance local named pipe, launches `argus.exe --argus-run-task-elevated` via `runas`, and verifies the child PID. Neither command lines nor diagnostic logs record commands, user names, or passwords; `tasks/command_line.rs` handles environment expansion and command-line construction.

### Opening Documents and Links Under Target Identity

`tasks/command_line.rs` dispatches management consoles (`.msc`) to `mmc.exe`, Control Panel items (`.cpl`) to `control.exe`, and folders to `explorer.exe`. On launch paths that must resolve file associations under the target identity, documents and links are opened via `start` in a hidden `cmd.exe` running under that identity.

The target and arguments are passed via process environment variables `ARGUS_OPEN_TARGET` and `ARGUS_OPEN_ARGS` (only the former is set when there are no arguments). `cmd.exe` expands the variables after parsing the command, and the launched program inherits them. If the content passed to `start` exceeds 8191 UTF-16 code units, the host reports an invalid argument error before launching. After launch, the host waits up to 10 seconds for `cmd.exe` and reports failure on a non-zero exit code.

## Open File Location

`crates/argus-app/src/reveal.rs` implements **Open file location**, selecting the file in whichever file manager handles opening folders. Invoking `explorer.exe /select,` always launches Windows Explorer because replacements such as Directory Opus intercept shell folder-open verbs rather than process creation.

### Detecting the File Manager

Argus inspects the program and `DelegateExecute` handler for the default verb of `Directory` and then `Folder`, using whichever class resolves first. `DelegateExecute` takes precedence over the command string, matching shell verb execution. On a fresh Windows installation, `Directory` defines no default verb, so `Folder`'s `open` resolves to Explorer.

- Windows Explorer: runs `explorer.exe /select,`.
- Another program: invokes `SHOpenFolderAndSelectItems` from a helper process.
- Registered program missing or neither class readable: falls back to Explorer and logs the error code.

### Helper Process

`SHOpenFolderAndSelectItems` opens the folder using its default verb (matching double-clicking a folder) and then selects the file in the window registered with the shell. If the file manager does not register its window with the shell, it opens the folder and the shell returns `E_ABORT` after waiting ~20 seconds. If the registered program is missing, the shell displays an error dialog and blocks until it is dismissed.

Accordingly, the call runs inside a helper process `argus.exe --argus-reveal` that Argus does not wait on and that exits after at most 60 seconds. If the call fails with any error other than `E_ABORT` or cancellation, the helper falls back to Explorer. The path is passed as hex-encoded UTF-8 to avoid command-line quoting and environment variable expansion.

Because calling this API from an elevated process launches the file manager elevated as well, an administrator Argus launches the helper with standard permissions via the desktop shell (see [Launching Programs with Standard Permissions](#launching-programs-with-standard-permissions)), falling back to Explorer if that launch fails.

## Updates

The updater handles downloading, cancellation, and pre-install re-verification. The client verifies installer and release-note signatures against the public key in `resources/app.json` and checks that the signed version matches.

The installer exits running UI copies, updates existing administrator startup records, and refreshes the privileged service. Installed copies running via administrator startup or Task Manager replacement still support in-app updates, while portable builds provide a download link.

`--argus-updater-check` reports the installation type before UI startup for packaging verification.

## Update Notifications

Windows notifications for new versions are emitted from the tray icon (`NIF_INFO` via `Shell_NotifyIcon`, `shell::notify_update`). The UI decides when to send them (`update_notice` in `argus-view-logic`): once per version, switching to a bottom-right in-window notice when the window is in the foreground.

The tray thread keeps only the latest numbered notification and hands it to Shell on the next icon write, never repeating it once accepted. Notifications omit a body icon, show the app's own name and icon in the title bar, and set `NIIF_RESPECT_QUIET_TIME`.

Clicking the notification delivers `NIN_BALLOONUSERCLICK` to the tray callback, opening the update dialog before showing the main window so returning to the foreground does not prompt about the background refresh interval. Test instances neither create a tray icon nor send notifications.

WinRT toasts (vendored GPUI's `App::show_system_notification`) are not used. Measured on Windows 11 build 26300, when an AppUserModelID is registered only under `HKCU\Software\Classes\AppUserModelId`, Windows marks its notifications as delivered yet neither shows a popup nor adds them to Notification Center, and the app receives no `Activated` or other events. Only installed builds have a Start Menu shortcut carrying that AppUserModelID.
