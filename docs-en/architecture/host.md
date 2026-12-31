# Native Host

This page covers the native host's responsibilities for startup and sampling, windows and shortcuts, the tray and both monitors, settings and data, language plugins, disk read markers, Explorer restart, standard-permission launches and updates.

## Startup and Runtime

`src-gpui/src/lib.rs` orchestrates application startup: it first dispatches installer, task-launch, service, and Task Manager helper modes, then loads settings, diagnostic logging, single-instance IPC, the sampler, and the GPUI window. Before exiting or restarting for an update, `shutdown_all` tears down the sampler, shell threads, and single-instance IPC in order. After the update installer starts, `exit_now` performs the same cleanup as a normal exit (persisting window placement and UI preferences, clearing the disk-read marker, and calling `shutdown_all`) before terminating immediately.

### Process and Thread Priorities

At entry, the main process raises its priority to `HIGH_PRIORITY_CLASS`. The sampler, async runtime, system tray, startup diagnostic probes, and core collector worker threads run at `THREAD_PRIORITY_BELOW_NORMAL` so UI interactions take scheduling priority under heavy CPU load.

### Core Runtime and Ports

`admin.rs` handles administrator startup and privilege handoff before window creation. The Settings page applies switches immediately, while onboarding applies them upon completion; see [Administrator Startup](administrator-startup.md). Before installation or uninstallation, `argus.exe --argus-close-copies` terminates UI copies in the administrator startup and Task Manager replacement directories to release the single-instance lock and files pending replacement.

`native_runtime.rs` provides the statically typed `HostServices` (`Host`), a coalesced `HostEvent` queue, and main-thread scheduling without a dynamic service locator. State owned by `Host` is defined in modules that do not reference it: shortcut rules and state machines live in `hotkey.rs`, update state in `update_state.rs`, and tray anchor geometry in `tray_anchor.rs`.

`app_command.rs` defines strongly typed `AppCommand`, `AppReply`, and `HostActionError`, and `execute` in `commands/dispatch.rs` routes each command to its use case. Background commands are scheduled directly on `cx.background_executor`, and password credentials are passed by value as `SecretString`. Polling commands such as system debugger queries return optional text via `AppReply::OptionalText`; the UI uses `Heard<String>` to distinguish unanswered, answered empty, and populated text, deduplicating identical replies.

`commands.rs` and `commands/` (`dispatch`, `history`, `process`, `services`, `settings`, `updates`) connect application use cases through port adapters. `errors.rs` translates structured errors into localized UI copy at the host-UI boundary, and `autostart.rs` manages the sign-in startup entry. For platform responsibilities, see [GPUI Development](../development/gpui.md#platform-boundaries).

`crates/argus-app` serves as the UI-independent application layer, defining the `PrivilegeRouter`, `ShellPort`, `GraphicsPort`, and `DialogPromptPort` ports in `ports.rs`. `commands.rs` returns `AppActionError`, the settings module is split into `settings/{store,monitors,graphics,transfer}.rs`, and UI preferences are persisted by `FilePreferenceStore` in `preferences.rs`.

`crates/argus-service` uses [protocol version 15](privileged-service.md#protocol-version-and-limits) with `Reply::ProtocolMismatch`. `VerifiedService` caches the verified service PID and synchronization handle for 5 seconds. `HostSnapshotPoller<T>` provides nonblocking workers and double-buffered caches for network, disk and sensor clients. The local account lookup thread requests missing [process user names](privileged-service.md#process-user-names) as needed.

Service and driver maintenance is handled by `ServiceState`, `ManageServiceAction`, `install/{scm,health,tx,uac}.rs`, `driver/{probe,plan}.rs`, `pe_version.rs`, and `uac.rs`. They return structured `ServiceIssue`, `DriverError`, `AdminError`, and `HandleFailure` values to the host.

## Sampling Scheduling

Once the collector finishes its baseline setup, the sampler produces the first snapshot at the end of the shortest sampling interval (250 ms). Foreground, background, and pause settings loaded during startup preserve this initial deadline; subsequent snapshots are scheduled from the first sample timestamp at the chosen interval.

### First Snapshot and Startup Checks

Task Manager replacement begins its [readiness handshake](task-manager.md#readiness-handshake-and-single-instance-handoff) once the first snapshot enters the UI, verifying the launcher's identity in the background and waiting for display permission. Show requests display the window on the UI thread and confirm after a repaint, while self-test requests reply directly. A process started solely for the self-test that holds the single-instance lock defers creating the tray icon and taskbar monitor, exiting cleanly once its reply succeeds.

If a show request or a sign-in hidden-start request arrives during the self-test, the process stays running and restores both features; once taken over by a normal or hidden start, the process remains alive and logs the failure even if the self-test times out. Once a self-test process decides to exit, it closes its receiver window immediately and releases the instance lock after cleanup finishes. If a sender encounters an explicit rejection or an invalid window handle, it retries acquiring the instance lock or forwarding the request.

When **Hardware acceleration** is enabled, before entering the graphics event loop, the host creates an empty versioned marker file `graphics-start-<version>.pending` in the application's local data directory. The host clears the marker once the first snapshot reaches the UI and is painted, or on a clean exit. If the process terminates abnormally and leaves the marker behind, the next launch consumes it and temporarily requests the Windows software renderer without modifying saved settings.

When starting hidden to the tray or minimized, the main window presents no frames and the system requests none for it, so the host clears the marker as soon as the first snapshot reaches the UI. Otherwise the marker would remain until the window is first shown, and a system freeze or power loss in the meantime would be misread as an interrupted graphics startup. From then until any window completes a round of painting, the host recreates the marker while creating the tray flyout or desktop monitor window, and for each window (including the main window on first show) from the start of its first frame to the start of the next, so a genuine crash during graphics startup still makes the next launch use software rendering.

When registering the GPU adapter filter, the host checks the previous launch's marker first, then uses a normal-priority background thread to look up the preferred GPU and read NVIDIA driver configuration. When [NVIDIA Smooth Motion](core/hardware.md#gpus) is detected as active, the host launches its internal `--probe-hwnd-presentation <LUID>` mode in parallel with collector initialization. The child process creates only a hidden window, submits three frames at each of two sizes using the same Direct3D 11 renderer, checks device status, and exits—without reading user settings, contesting the single-instance lock, or starting the collector.

The child process is placed in a host-owned Job object at creation so the OS terminates it on probe timeout or host exit. Adapter selection waits only for the time remaining in that probe's 3-second deadline, probing the actual candidate LUID if it differs from the pre-queried one. If the child exits abnormally, times out, or another device is chosen, the main process skips that GPU. Once the probe passes, the main process enables the [HWND swap chain](../design/window.md#graphics-device-and-hardware-acceleration) for that LUID only, reusing the result for the current process lifetime. Probing is skipped when hardware acceleration is off or when recovering from an interrupted startup.

### Background Sampling and Standby

When the window is minimized or hidden, charts pause rendering while sampling continues at the corresponding background interval, calling `Collector::set_background` to reuse cached priority and efficiency-mode properties for running instances. Periodic sampling also triggers idle reclamation of daily history indices and stale service configuration caches. When the window is restored, a fresh snapshot is requested so the elapsed interval is shown using actual sample timestamps.

While the tray flyout is open, or while the desktop monitor or taskbar monitor is visible, the sampler's window probe calculates the interval as if the window were visible so readings update at the foreground refresh rate.

When the system suspends, or the display turns off on a device that supports Modern Standby, the main window marks a pause through `argus_core::standby` and notifies the sampler, tray, and taskbar monitor threads. The sampler stops kernel-sensor polling, waits for control messages, and keeps responding to storage operations and exit. Snapshots spanning the pause are discarded. The tray thread keeps the latest state, and the taskbar monitor stops its layout timer and UI Automation reads.

Display power refers to the local console monitor. It is often off during a Remote Desktop connection, so only system suspend pauses sampling during that session. Connecting or disconnecting can leave the console display off without a power notification. The host rechecks on session notifications and returns to the console display state after disconnection. At startup on a Modern Standby device with the screen off, the host queries the session state before notifications arrive.

When a session locks or the display turns off, the main window, tray flyout and desktop monitor [stop rendering](../design/window.md#frame-clock-and-rendering). Outside the standby conditions above, sampling, history and rules continue at their existing intervals. Session notifications track locking. The same display rule keeps rendering active in Remote Desktop. If the main window activates while marked locked, the host rechecks lock state in case it missed an unlock notification. Test instances use `desktopUnseen` to simulate both states independently of the actual desktop.

Once the system resumes and the display-off pause condition clears, the sampler schedules the next frame at the shortest sampling interval, keeping the user's paused-refresh setting. The tray rewrites its icon, and the taskbar monitor rechecks its layout. The diagnostic log records the cumulative sample count at pause and resume.

## Startup and Stall Diagnostics

The startup line in `argus.log` records the `hidden` flag (including hidden restarts after updating from the tray) and the process `entry`: `show` for display requests, `probe` for the enable-time replacement self-test, `invalid` for malformed Task Manager entry arguments, and `none` for all other launches. A standard-permission instance exiting after handing off to an administrator copy logs `handed over to an administrator start`, while processes that merely forward a request exit before initializing logging.

A Task Manager launch process holding the single-instance lock writes a `startup timeline` line. All timestamps are cumulative milliseconds since process entry (with parallel stages ordered by timestamp value and `-` marking skipped or incomplete steps). Self-test reply timeouts and window repaint timeouts are reported separately, with `last` naming the final completed stage.

| Field | Recorded moment |
| --- | --- |
| `log_ready` | Host logging initialized |
| `presentation_probe`, `presentation_result` | Presentation probe outcome obtained during adapter selection (probe logs also record `elapsed_ms`) |
| `device_ready`, `window_created` | First successful device creation (including fallback devices) and first native window creation |
| `collector_built`, `network_ready` | Collector construction completed and per-process network initialization returned |
| `first_snapshot_sent`, `first_snapshot_accepted` | First snapshot sent by the sampler and accepted by the UI |
| `ready_set`, `commit_received` | Readiness signaled to the launcher and display permission received from the launcher |
| `shown`, `done` | Window show requested and completion confirmed (pure self-tests skip display) |

When the launcher succeeds but total elapsed time exceeds 2 seconds, it writes a `slow activation` line to `taskmgr.log`, where `ready_ms` and `done_ms` measure from when the launcher started handling the request through readiness and final confirmation (including process creation and handoff).

A low-priority watchdog thread checks in-flight message handling or frame painting once per second—including before the window is shown. If a single operation reaches 2 seconds, it logs `ui thread stalled` once and logs total duration via `ui thread recovered` once responsive again. `stage` identifies message dispatch, frame painting, presentation, composition commit, device creation or recovery, handshake result handling, or synchronous shell calls, while `ready_worker` indicates whether launcher verification is running in the background.

System sleep, hibernation, and idle message waits are excluded from stall timing. During window move, resize, and menu loops, each inner dispatch is timed individually and the outer timer resets once the modal loop exits. When a regular dispatch runs for at least 500 ms, the watchdog inspects the UI thread's wait reason from a process hard-fault snapshot and resets the timer if the thread is simply waiting for user messages, while named stages continue timing so blocking synchronous shell calls are still caught.

`sample_ms` is the counter observation window, `cycles_ms` is the UI thread's average CPU cycles consumed per millisecond, `cpu_ms` is that thread's CPU time delta, `page_faults` and `hard_faults` are process-wide total and hard page-fault deltas, and `available_mb` is available system physical memory (`-` when unavailable).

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

`HostEvent::Restored` (traced as `argus-restored`) distinguishes tray restoration, minimization and a process's first show. On subsequent tray restores the UI follows `trayPage`. The default keeps the current page. A value of `default` opens `startPage` without a page transition. Open dialogs retain their context.

The quick panel, reading cards and monitor menus call `shell::show_main_at_page` for a specific destination. Because the restore event runs after the page opens, the host sets `page_asked` on the event to preserve that destination.

The first show follows the startup page selection, so restarting after an update still returns to the page shown before the update.

### Closing the Window

The title bar close button, Alt+F4, and the taskbar's "Close window" all go through `WM_CLOSE` in the main window procedure, and the host handles it according to the current settings (`Settings::closing_takes`):

- With **Keep running in the background when closed** on, the window hides to the tray.
- With that option off and the taskbar monitor or desktop monitor showing, the host sends `HostEvent::CloseQuits` (traced as `argus-close-quits`), and the UI asks.
- Otherwise Argus exits directly.

If the window is minimized or hidden, the UI first restores it, then shows the confirmation above any existing dialogs (`frontend/dialogs/close_quit.rs`). "Keep running" sends `set_close_to_tray` and hides the window only after saving succeeds. When the user exits with "Don't ask again" checked, the UI preference `notice.closeQuit` records the choice, and later events exit directly. Exiting from the tray menu or the quick panel does not go through `WM_CLOSE` and does not ask.

### Window Transitions

`window_motion.rs` fades the window in place when showing, hiding to the tray, minimizing, and restoring (180 ms in, 140 ms out), controlled by the standalone `motion.window` preference.

While enabled, DWM window transitions are suppressed only during a fade and while the window is minimized or hidden, so every restore path presents a fade-in. While the window is visible, DWM transitions stay enabled so maximizing, restoring from maximized, and snapping keep native system animations.

The title bar minimize button sends `SC_MINIMIZE`; when transitions are enabled, restoring from the taskbar or direct show requests from other programs also fade in. Requests from other threads are dispatched to the window thread.

Task Manager entry points by default use `show_immediately` to show the window opaque at once. When the `motion.taskManager` preference is on, they use `show_guarded` instead: the window fades in as usual, and a 500 ms timer is set on the window (`WM_TIMER` is generated by the window thread itself and does not depend on the fade clock thread); if the fade-in has not finished by then, it ends directly, while a fade-out in progress is unaffected.

When the preference is turned off, the host ends any active fade, removes its temporary layered opacity style, stops the timer, and releases DWM transition suppression and native minimize/restore interception.

### Window Placement

`src-gpui/src/window_state.rs` saves the normal window rectangle and maximized flag from `WINDOWPLACEMENT`: it saves after moving or resizing ends and flushes again before closing or exiting. Window placement is stored in the same file as UI preferences; see [UI Preferences](#ui-preferences).

When started hidden, restoring the maximized state is deferred until the first show, and minimized state is never restored. Test instances do not restore window placement.

If the GPUI context is mid-update, the window coalesces and defers display-change notifications to avoid native callback re-entrancy crashes at startup: restoring a cross-monitor placement can synchronously trigger display-change callbacks inside `SetWindowPlacement`. Once the window borrow is released, it reads the latest display and refresh interval; when the context is idle, notifications are handled immediately.

## File Picker

CSV export, configuration import and export, and choosing the history location share a single file-picker entry point, allowing at most one active request at a time. File dialogs open on a dedicated thread, and the dialog for choosing a file to check or run determines its owner the same way (`platform::file_picker::show`). Under standard permissions, the main window owns the dialog. Under administrator permissions, a hidden topmost window on the dialog thread owns the dialog so the main window is not disabled while choosing a file; after the menu that opened the dialog closes and the main window is reactivated, the dialog still stays above the main window and is not covered even when the main window is maximized.

Diagnostic logs record dialog start, waits exceeding 10 seconds, dialog return, and CSV write results, logging only the operation kind, window state, elapsed time, and outcome without file paths or contents.

## File Drag and Drop

File drag and drop is handled jointly by frontend OLE drop targets and native Windows file-drop messages. An administrator window uses the native file-drop channel to accept drops from standard-permission programs; decoding caps file count, single-path length, and total length before forwarding to the existing file-lock query.

When the window is destroyed, the message subclass is removed and the host reference is released. See [DragAcceptFiles](https://learn.microsoft.com/en-us/windows/win32/api/shellapi/nf-shellapi-dragacceptfiles) and [ChangeWindowMessageFilterEx](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-changewindowmessagefilterex).

## System Tray

`shell.rs` centralizes shell state in a static `ShellRuntime`, splitting window procedures, foreground tracking, GDI icon drawing, and flyout behavior across `shell/{gdi_icon,foreground,main_wndproc,flyout}.rs`. Tray creation, tooltip updates, and icon updates run on a dedicated thread in `shell/tray.rs` calling Windows Shell, while the sampling thread and UI only submit the latest state. Stale tooltips never queue up if Explorer stalls—the latest state is applied once it recovers—and `TaskbarCreated` plus subsequent updates rebuild the tray icon.

When **Show tray icon** is turned off, the tray thread remains alive, removes the icon via `NIM_DELETE`, and frees icon handles; subsequent readings update state without waking the thread, and re-enabling calls `NIM_ADD` with the latest state.

On exit, icon removal is given at most 100 ms so tray failures never block window shutdown.

### Tray GUID

The tray GUID is stably derived from the application identifier and normalized executable path; creation, modification, Explorer rebuilds, and removal all pass the same `guidItem` and `NIF_GUID`.

Version, tooltip text, language, and update badges do not affect the GUID. In-place upgrades at the same path keep the existing identity, while development/test identifiers and different executable locations stay isolated. Windows binds tray GUIDs to the executable path; see [NOTIFYICONDATA Troubleshooting](https://learn.microsoft.com/en-us/windows/win32/api/shellapi/ns-shellapi-notifyicondataw#troubleshooting).

### Live Tray Icon

The live tray icon (`shell/tray_icon.rs`) is rasterized on the tray thread at `SM_CXSMICON` dimensions:

- Trend and share dot matrices have integer-pixel layouts for 16, 20, 24, and 32 px; other sizes pick the layout that scales by an integer factor with the least leftover margin and center it so dots always land on whole pixels.
- The tray thread stores six recent readings of the selected metric as columns for Trend. Changing the metric clears old columns and reads the new metric from the latest sample.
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

Creating a new window initializes a renderer, swap chain, and glyph atlas; shaders are compiled at build time (`build.rs` in `gpui_renderer_d3d11`), so development builds no longer compile them on the fly. On an i5-13500HX, creating a window takes ~30 ms in a release build and ~35–40 ms in a development build, whereas showing an existing window up to the start of its fade-in takes ~10–20 ms.

When the tray icon or taskbar monitor receives pointer movement (`WM_MOUSEMOVE`), the popup window is pre-created on demand and lays out the quick panel once off-screen at full transparency, completing text layout and glyph rasterization ahead of time and recording its height. Hiding to the tray or starting in background mode does not pre-create the popup window, avoiding a second GPUI window, swap chain, and glyph atlas while unused.

GPUI creates windows in a task. A card or panel requested during creation is recorded first and shown once the window is ready; a card does not replace a requested panel, and right-clicking again before the panel appears cancels it.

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

`frontend/monitors/desk.rs` draws only the readings. The **Panel** layouts (**List**, **Curves** and **Gauges**) and classic strip share grouping and number layout. Editor previews and cards on the Components page call the same function. Curves use the main window timeline. Paired disk and network rates each share a scale.

For tiles and matrices, `desk_blocks` in `argus-view-logic` creates one `Block` per device, with a title, primary reading or pair, other readings, graphics and curves. It handles tradeoffs between names, graphics and width, wrapping tiles and snapping after an edge drag, independently of the UI. `monitors/desk/tiles.rs` and `matrix.rs` use measured text widths to determine whether labeled columns fit a tile or row. Reserving each value's widest format keeps widths stable as readings change.

Curves and bars have 512 quantized length levels (`STEPS`). Changes below one step skip repainting.

`heat` in `argus-view-logic` evaluates high and critical levels using the configured thresholds. `monitor_projection::gauges` computes each value and instantaneous level. `Heat` in `frontend/monitors.rs` applies the hold duration across samples. Desktop and taskbar monitors share those results.

`shell/tray/reading.rs` evaluates the tray icon's selected metric separately. Thresholds synchronize at tray creation and whenever they change. A metric change or missing reading resets the elapsed time above threshold.

`frontend/monitors.rs` uses visual-equivalence checks and a bounded glyph-width cache to filter subpixel floating-point jitter, avoiding redundant full layouts and unnecessary `SWP_FRAMECHANGED` calls when styles have not changed. Closing the monitor or changing displays cleans up subclass hooks, preview atlas textures, and idle heap pages.

### Window Behavior

The host's subclass procedure in `shell/desk.rs` handles system-side window behavior:

- Replies `MA_NOACTIVATE` to `WM_MOUSEACTIVATE`.
- Captures the pointer on left-button down, moves the window by screen pointer delta clamped to the work area of the pointer's display, and treats motion as a drag only after crossing the system drag threshold.
- Emits `HostEvent::DesktopMonitor` on release to save the physical coordinates of the client area's top-left corner.
- On unlocked tile and matrix panels, dragging within 6 px of either side resizes the panel. `DesktopMonitorEvent::Stretch` sends the requested width and fixed side to the UI. It lays out the panel before moving the window, then snaps and saves the width on release.
- Double-clicking shows the main window.
- Right-clicking runs a native menu inside the subclass procedure—just like the tray menu—without nesting a message loop inside GPUI event handling.

Always-on-top toggles `HWND_TOPMOST` / `HWND_NOTOPMOST`, while opacity and click-through use layered window `LWA_ALPHA` and `WS_EX_TRANSPARENT`.

Below 100% background opacity, the window uses `WindowBackgroundAppearance::Transparent`. The UI fades only the base color, tiles and border. `shell::desk::set_framed` removes the system corners, border, shadow and caption style so they leave no outline outside the content. The UI draws the corners and border without moving the content on screen. Text uses grayscale antialiasing. Below 60% opacity, `desk::haloed` draws an offset copy of the text in a contrasting color behind it and excludes the copy from the accessibility tree.

`Window::set_content_zoom` multiplies the window scale through the same path as display scaling.

### Position and Size

The window first shows off-screen to finish layout, then moves to the saved position using its content width, content height, and client area (excluding invisible borders). Strip width uses the rightmost extent laid out across groups, wrapping at the work-area width minus 24 px on each side. If the saved position does not fall on any display, the window is placed at the top-right corner of the primary display's work area.

When the size changes, the window keeps its right edge if its center lies in the right half of the display, or its left edge otherwise, then clamps back into the work area. Moving to a display with a different scale factor repositions the window for the new scale.

A resolution or scaling change can leave the window sized for a different scale and clip its contents. Each paint checks the actual client area with `shell::desk::lost_size` and restores the requested size on mismatch. A limit of one correction per 2 seconds avoids competing with other programs that repeatedly resize the window.

### Reading Cards

During painting, each group records its bounds (`desk::Spots`, keyed by the group's first reading), converts them to client physical coordinates, and passes them to the host (`shell::desk::set_spots`). The subclass requests `TME_HOVER` and `TME_LEAVE` on pointer movement (`shell/desk/hover.rs`). Once the pointer rests over a group for the system hover duration, it emits `DesktopMonitorEvent::Rest` to request that device group's reading card. Moving to another group after resting requests the new card immediately, while gaps between groups leave the card unchanged; the card slides to the new group just like the taskbar monitor's card (see [Switching and Closing Cards](#switching-and-closing-cards)).

The card is the same reading card (`Kind::Detail`) used by the taskbar monitor, opened via `Desktop::desk_card`. The anchor carries the monitor window's client rect (`Anchor::aside`), positioning the card beside the window rather than beside the taskbar:

- When the window is less than twice as wide as it is tall (a panel): opens to the right of the window, or to the left if it does not fit, aligned with the top of the group.
- Otherwise (a strip, or a short panel with few readings): opens below the window, or above if it does not fit, centered on the group.

`WM_MOUSELEAVE` is forwarded to GPUI as usual and does not close the card. The UI polls pointer position and closes the card 350 ms after the pointer leaves both the monitor window and the card (`Desktop::watch_monitor_card`). Left- or right-button press emits `DesktopMonitorEvent::Press` to close immediately. In click-through mode the window receives no pointer messages and opens no cards.

`DesktopMonitor::card` and `TaskbarMonitor::card` independently control hover cards and default to on. The host still reports hover. `Desktop::open_monitor_card` checks the setting for the requesting monitor. Turning cards off treats readings as having no card and closes any open card.

## Taskbar Monitor

The taskbar monitor (`shell/taskbar.rs`) is a layered child window of the chosen display's taskbar, running on its own message-loop thread `argus-taskbar`. Isolating it on a dedicated thread keeps a busy UI thread from blocking the taskbar and limits any Explorer stall to that thread. The window uses `WS_EX_NOPARENTNOTIFY` so creation and destruction do not notify Explorer.

Creating a child window of another thread's window attaches the two threads' input states (equivalent to `AttachThreadInput`). When Argus runs as administrator, that attachment causes the taskbar to stop accepting `SendInput` events from standard-permission programs (dropped by UIPI), breaking right-clicks and clicks replayed by mouse-gesture or key-remapping utilities (#398). The monitor thread detaches input state immediately after creating the window (`taskbar/input.rs`) while continuing to receive pointer messages on the monitor itself.

### Multiple Displays

In the editor, **Display** defaults to **Main display**, following the system's primary monitor. Choosing a specific display stores its device path or its GDI name if Windows supplies no path. See [Display](../guide/resident-mode.md#display). The monitor attaches to the taskbar for the selected display.

- **Main display selected**: `Shell_TrayWnd`.
- **Another display selected**: the `Shell_SecondaryTrayWnd` located on that display (`MonitorFromWindow`).

If the chosen display is disconnected or has no taskbar, the monitor temporarily attaches to the primary display's taskbar and searches again every 2 s, or immediately on `WM_DISPLAYCHANGE` or `WM_SETTINGCHANGE`. Once the chosen display's taskbar is found, the monitor detaches from the fallback taskbar and reattaches to it.

Explorer maintains a single `Shell_TrayWnd` and moves it when the primary display changes. On `WM_DISPLAYCHANGE`, the monitor checks whether the chosen display is still present and whether its primary status changed; if it differs from when it attached, it re-searches. For example, switching projection modes with Win+P can temporarily make a secondary display the sole display so the monitor attaches to `Shell_TrayWnd` on it; restoring Extended mode moves `Shell_TrayWnd` back to the original primary display and reattaches the monitor to the chosen display's `Shell_SecondaryTrayWnd`.

Secondary taskbars lack a tray-area window, placing readings before the trailing clock. On the native Windows 11 taskbar, the clock's bounds are read via UI Automation (see [Reading Native Taskbar Buttons](#reading-native-taskbar-buttons)); on the Windows 10 classic taskbar, the clock is the taskbar's child window `ClockButton`, and when it is shown in its own style its start serves as the boundary (#672). When neither can be read (for example, when the clock is hidden), 160 px is reserved at the end of the taskbar for the clock (72 px on a vertical taskbar, both DPI-scaled).

On build 26300, secondary taskbars also display the widgets button. On classic taskbars, the monitor likewise shrinks the taskbar's button band; see [Position on Windows 11 and Windows 10](#position-on-windows-11-and-windows-10).

### Text Rendering

Taskbar monitor text is configured via DirectWrite to match the main UI. On every sample, the UI submits each reading's label, value, and maximum width (`taskbar_layout` in `argus-view-logic`, rendered by `shell/taskbar_draw.rs`), and the taskbar thread lays them out at the taskbar's DPI:

- Defaults to Segoe UI Variable Text like the main UI, or uses the configured taskbar monitor font (`TaskbarMonitor::font`); if that font is missing, a symbol font, or lacks Latin characters, it falls back to the default font. Tabular digits are enabled and font fallback follows the UI language. Changing the font rebuilds the painter and discards widths reserved under the previous font.
- Labels use Regular and values use Medium, targeting weight 500 precisely on the weight axis; Semibold strokes bleed together at taskbar font sizes.
- Glyphs sample coverage at three subpixels per pixel, combine into a single value, and apply the system text rendering parameters' gamma and contrast correction.
- Pixels are tinted as premultiplied BGRA and presented via `UpdateLayeredWindow`.

Earlier GDI grayscale antialiasing offered only a few coverage levels, snapped curves to coarse steps, and skipped gamma correction, making light text on dark taskbars look blurry and jagged.

### Styles and Sizing

`argus-view-logic::taskbar_layout` scales dimensions adaptively with taskbar height (0.85–1.25×) across the five styles (**Labels**, **Two-row curves**, **Curves**, **Capsules**, and **Large figures**), switching to vertical stacking on vertical taskbars; **Two-row curves** displays as **Curves** on vertical taskbars.

In **Two-row curves**, each reading with history draws its own recent curve beneath its name and value, with the area and line rendered translucent at about 60% of the **Curves** style's opacity so the text remains clearest; uptime has no trend and draws no curve. A pair of rates (receive and send, read and write) draws one curve each, above and below.

For Labels, Two-row curves, Capsules and Large figures, `Reserve` tracks the widest reading of each metric in the last 60 seconds. Slots expand immediately and shrink as wider samples expire. Values and units align together at the right edge, shared by both rows in a column. A format or font size change resets the measurement. Previews, Curves and vertical Two-row curves use the larger of `Cell::widest` and the current width.

Only complete readings fit into the layout. Disk and network rate pairs stay together. Overflowing readings collapse into “+N” and are recorded in `Layout::cut` for cards and the panel.

### Placement

The taskbar thread reads the layout and available room via `Geometry` and `rooms` in `taskbar/geometry.rs`. A native Windows 11 taskbar with centered buttons has space on both sides of Start. The monitor tries the selected end first, then the other if nothing fits. Other taskbars use the space between Start and the tray or widgets, narrowing the button band on classic taskbars.

### Reading Native Taskbar Buttons

Buttons, widgets, and the clock on the native Windows 11 taskbar are drawn by XAML without individual `HWND`s. The `argus-taskbar-parts` thread (`taskbar/parts.rs`) queries the bounding rectangles of `TaskbarFrameRepeater` and the first notification icon in `InputSite` through the UI Automation raw view (`RawViewCondition`). Once cached, element positions are read once per second and re-queried every 30 seconds or on settings changes, reading only coordinates and Explorer button identifiers (never task-button names containing window titles or paths) and falling back to Start-button symmetry when unavailable.

Newer builds (confirmed on 26300.10253 and 29728) also place the notification icons and the clock inside `TaskbarFrameRepeater`, whose bounds then reach the end of the taskbar. Each reading then fetches the class names and rectangles of all its children at once: children whose class name starts with `SystemTray.` are merged into the tray's span, and the others (except the widgets button) into the task buttons' span.

The Start button's position likewise comes from the `StartButton` read through UI Automation, falling back to the `Start` window only when it cannot be read. The `Start` window does not always lie over the Start button; when it stays at the taskbar's start, neither room computed from it on a centered taskbar fits the readings. When there is no room, the layout log also records the taskbar's length, the Start button from both sources, the task buttons, the tray edge and the span of each room.

When the Start button is read, the room on the tray side starts from the end of the task buttons that were read, rather than being derived by symmetry from the Start button. Tools such as Windhawk's "Start button always on the left" move the Start button to the left end of the taskbar while the task buttons stay centered; the symmetric starting point then fell beyond the tray, and the monitor disappeared (#656). With only the `Start` window, symmetry is still used, and when the task buttons are also read, the farther of the two is taken.

When the widgets button that was read lies before the task buttons, the "Left side" room starts after it; when it lies after the task buttons, the tray-side room ends before it; when it falls within the task buttons' span, no extra limit applies. The tools above also pin the widgets button next to the Start button, where it falls within the task buttons' span when no pinned group is separated out; treating it as tray-side would end that room at the left end of the taskbar, and neither side would fit the readings.

On a centered taskbar, when the Start button that was read is less than one button length from the taskbar's left end (the top on a vertical taskbar), each reading also fetches the rectangles of all children of `TaskbarFrameRepeater` (except tray children) and merges adjacent children onward from the Start button, stopping at a gap wider than half the Start button. The merged result is the group pinned at the left end (`Parts::kept`; tools may also pin the Search, Task view, and widgets buttons next to the Start button), and the remaining children are the centered task buttons. "Left side" is placed between these two groups; when there are so many task buttons that they sit right next to the Start button and no gap is found, the monitor moves next to the tray as before.

When the Start button is not at the left end, children are not read and reading cost is unchanged; reading children adds about 12 ms per reading (on a separate thread, once per second). When there is no room, the layout log also records `kept_read`.

### Offsets and Adjusting Position

Configured offsets (`TaskbarOffsets`, in 100%-scale pixels) apply from the monitor's end; when an offset exceeds available room, `taskbar/offset.rs` bisects back to the largest offset that still fits the readings and "+N" without altering the saved value. The `Reach` bounds needed by the offset row are computed only within 5 seconds of a UI query.

**Adjust position** in the panel (`taskbar/adjust.rs`) expands the monitor window across the entire available slot for dragging, endpoint snapping, and arrow-key nudging while pausing click, right-click, and hover interactions. Because pressing the monitor activates the taskbar in Explorer, the floating bar (`Kind::Adjust`) does not close on losing foreground focus; instead, `EVENT_SYSTEM_FOREGROUND` commits and closes it once a window outside both the floating bar and the monitor's taskbar activates.

### Pointer Input and Auto-Hide

All pixels retain at least 1/255 opacity to receive pointer input, skipping updates when the frame is unchanged. When an auto-hidden taskbar slides off the display edge (`taskbar::tucked_away`), the monitor window adds `WS_EX_TRANSPARENT` so pointer input passes through to wake the taskbar (cross-thread `HTTRANSPARENT` has no effect on Explorer), syncing state every 500 ms.

### Position on Windows 11 and Windows 10

`TaskbarMonitor::place` remains unset until the user chooses a position. `TaskbarPlace::usual` selects the left end on a native Windows 11 taskbar with centered buttons, and beside the tray elsewhere. The monitor thread uses `Geometry::place` with the observed layout. The UI queries `shell::taskbar_place` to display this choice even while the monitor is off.

Native Windows 11 taskbar placement consults `TaskbarAl`, `TaskbarDa`, the `AllowNewsAndInterests` Group Policy, and widgets package presence, watching for changes via `RegNotifyChangeKeyValue` and `WM_SETTINGCHANGE`.

Classic taskbars (Windows 10, StartAllBack, and other taskbars without a XAML container) narrow the button band (`MSTaskSwWClass` / `MSTaskListWClass`) to make room while avoiding the Windows 10 News and interests child window (`DynamicContent2`). Other toolbars placed after the buttons in the button band's rebar are also avoided, such as the language bar docked in the taskbar (`CiceroUIWndFrame`).

When the language bar appears or widens after the monitor narrows the buttons, the end of the buttons rearranged by Explorer may land close to where the monitor previously narrowed them, and the monitor would treat it as its own narrowing and keep the old original bounds; the end of the monitor's room is therefore also limited by the start of these toolbars (#655).

The monitor records its pre- and post-narrowing bounds so it preserves narrowing applied by third-party tools such as TrafficMonitor when coexisting (#176). On close, if the button band still matches Argus's narrowing, it restores the original bounds and also returns the part most recently seen narrowed by the other tool (limited to the rebar and the toolbars after it). TrafficMonitor subtracts its own width from the current length whenever the button band's length changes, while the original bounds no longer include its part; restoring only to the original bounds would make it subtract again, so each time the monitor was toggled, the button band and the monitor shifted left (#708).

The native Windows 11 taskbar also keeps the classic taskbar's button band windows: the rebar (`ReBarWindow32`) sits in the middle of the taskbar and is marked visible, while `MSTaskListWClass`, which draws the buttons, is hidden. On Windows 11, the taskbar is therefore treated as classic only when `MSTaskListWClass` is visible; when no XAML container is found and it is hidden (as on build 28000), the taskbar is treated as native and positioned by the `Start` and `TrayNotifyWnd` windows.

Otherwise the monitor would sit at the end of the middle rebar, leaving a large gap before the tray, and could not be adjusted toward the tray (#673). When no XAML container is found on Windows 11, the layout log also records `content=none` and the class names of the taskbar's child windows.

### Tracking the Taskbar

Every 500 ms the thread checks the position, DPI, and child-window hierarchy of the taskbar and `TrayNotifyWnd`, combining 1-second UIA readings to refine bounds on the native Windows 11 taskbar; when readings, geometry, and reserved widths are unchanged, it skips redrawing and reuses `LayeredSurface`. Elevated instances allow `TaskbarCreated` broadcasts through `ChangeWindowMessageFilterEx` to reattach after Explorer restarts, logging rate-limited diagnostics when placement mode or boundary deltas change. Turning off the monitor releases timers, preview textures, and the DirectWrite painter.

### Clicks, Panel, and Reading Cards

Left-clicking shows or hides the main window through the same path as the tray icon, and pointer arrival pre-creates the popup window. Right-clicking toggles the monitor panel (`frontend/tray/monitor.rs`), while pointer hover opens either a device reading card (`Kind::Detail`) or the hidden-readings card (`Kind::Cut`), sharing the tray hover card's popup window without taking foreground focus.

#### Hover and Reading Cards

Adjacent readings for one device share a hover block (`Spot::target`). The block highlights together and centers the card. Battery and uptime have no cards. Highlights indicate an available card, so disabling **Reading card on hover** (`Look::card`) also disables highlighting. `argus_view_logic::reading_card` computes the primary reading, three metrics, a 60-point timeline and the top five apps by aggregated usage. GPU cards use the adapter's busiest engine. Disk and network cards indicate system-wide scope or disconnection.

#### Switching and Closing Cards

Moving the pointer to another block on the monitor slides the card smoothly over 200 ms when system and window animations are enabled (fading in new content over 150 ms when switching devices), or swaps in place when animations are off. Leaving the monitor (`WM_MOUSELEAVE`) does not close the card immediately; instead, the UI polls pointer position every 100 ms and closes the card 350 ms after the pointer leaves both the monitor and the card, or immediately on left-click, right-click, or hiding the monitor.

### Style Previews and Stand-In Taskbar

Panel style cards, the editor preview and Components cards share `shell::taskbar_preview`. It lays out a 48 px taskbar and repaints only when the displayed readings, appearance, theme or scale change. Test instances (`--test`) attach to a nonactivating stand-in taskbar at the bottom of the Z order (`ArgusTestTaskbar`), leaving Explorer untouched. See [Test controls](../development/gpui/test-controls.md) for `taskbarEdge`, `taskbarLength` and `taskbarDisplays`.

## Settings and UI Preferences

`crates/argus-app/src/settings.rs` and `settings/{store,monitors,graphics,transfer}.rs` manage `settings.json`. Only values differing from defaults are saved—including inside nested groups such as desktop monitor, taskbar monitor, and history content. Unsaved settings take the reading version's defaults, so changing defaults requires no migration.

The UI thread never writes, flushes, or replaces `settings.json`. Settings commands executed in the background (tray, monitors, history, etc.) save through `SettingsStore::update`: the file is written to disk first, and readers see the new value only after the write succeeds; on failure, settings stay unchanged.

Commands for theme, display language, and global shortcuts run on the UI thread, mutating in-memory settings immediately via `SettingsStore::change` and persisting asynchronously on the background executor via `SettingsStore::save`. Each write snapshots all current in-memory settings and writes are serialized, so regardless of start order the file ends up with the latest state; when `update` writes from an older copy, it reapplies any subsequent in-memory changes so they are never clobbered.

- Theme and language commands reply immediately. If saving fails, the error is still surfaced as a notice while the change stays active for the current session and is written on the next save.
- Global shortcuts register the new combination first and reply only after saving finishes: on success the old combination is unregistered; on failure the new combination is unregistered, in-memory settings are restored, and Settings reports the save failure.

Before exiting (in the app quit handler, after `run` returns, and in `exit_now` before launching an update), `SettingsStore::flush` waits for in-flight saves and writes any unsaved changes. Reading settings never blocks on an in-flight save, keeping the window procedure and UI thread unaffected by disk flushes.

Host-requested exits (tray menu, window close, Exit button on About, etc.) first wait for in-flight UI settings commands to reply so queued settings commands (see [Settings Command Ordering](#settings-command-ordering)) can flush in order before entering app shutdown. This wait is capped at 2 seconds (`QUIT_WAIT` in `src-gpui/src/frontend/backend/settings_edit.rs`); on timeout, exit proceeds normally without saving unsent edits, and the diagnostic log records whether a settings command was in flight, how many were queued, and whether taskbar monitor edits were pending. `exit_now` before update installation and Windows session shutdown bypass this wait.

The next save removes settings that match their defaults. Recording `seenVersion` triggers a save the first time a new version starts.

### Files in use while saving

The `staging` module of `argus-app` writes settings, UI preferences, exported configurations and language plugins to a temporary file in the destination folder before replacing the original. If antivirus, backup, sync or another program holds either file, replacement retries every 20 ms for about half a second. A persistent failure reports a save error and leaves the original intact. Read-only files skip retries.

Configuration and language plugin exports use short temporary names and clean up only files created by that export. Automatic removal of stale temporary files applies only to Argus's own settings and preferences directories.

### Unreadable Settings File at Startup

If `settings.json` does not exist at startup, defaults are used; if its contents fail to parse, it is renamed to `settings.json.bad` and defaults are used. If the file exists but cannot be read (for example, held open exclusively by another program), startup retries every 100 ms and proceeds normally as soon as a read succeeds. Retry duration depends on launch mode (`SettingsStore::read_patience`): up to ~30 seconds for `--hidden` launches (typically sign-in autostart, where transient exclusive scans are common and no user is waiting for a window) and up to ~3 seconds for windowed launches.

If the file still cannot be read after the wait, or if its contents fail to parse and renaming it as a backup fails, the session runs with defaults. It never writes `settings.json`, so the file remains intact for the next startup. All save entry points on `SettingsStore` (`update`, `save`, and `flush` on exit) immediately return the read or rename error from startup without touching the file, and the UI reports a save failure. Once diagnostic logging initializes, the failure is logged. When the main window first shows, a notice explains that changes will not be saved. Closing the locking program and restarting Argus reads the settings again.

History recording and process observation are paused, along with opening, creating, moving, or clearing the history folder. Global shortcut registration and editing are paused. Settings explains the pause on the History and Keyboard shortcuts cards. Automatic and manual update checks, resuming downloaded updates, onboarding, and what's-new dialogs are also paused until the next normal startup.

### Settings Command Ordering

Every settings command replies with the complete settings object, stored in the UI under the same cache key (`Answer::Settings`). When a previous settings command is still in flight, `src-gpui/src/frontend/backend/admission.rs` decides how to handle the next one so user edits are never dropped:

- UI-thread commands (theme, language, global shortcut) run immediately. Their replies read settings on the UI thread and are never older than an in-flight reply.
- Other settings commands (toggles, tray, monitors, process rules, history, etc.) queue and run sequentially in issue order once the in-flight command replies. Because they read settings on a background thread, running two concurrently could let the earlier read arrive last and overwrite the UI with stale settings.
- Update settings (check, channel, route and proxy), background sampling intervals and process rules each save as one group per command (`src-gpui/src/frontend/backend/settings_edit.rs`). At dispatch, each command builds the payload from current settings and changes only the selected field. Later edits include previous successful changes. When a previous edit fails, the next command saves only its own change. Settings, onboarding, the rules window and the process context menu all use this path.
- Checks such as whether a proxy matches the saved one or whether a program already has a rule are likewise evaluated against held settings at assembly time: immediately if no settings command is in flight, or after queuing otherwise (displaying the existing rule if found). Confirmation before creating a rule for a shared executable name (such as `node.exe`) from the process list is also shown only after confirming no rule exists yet.
- Taskbar monitor custom reading names and paired-rate order save one item at a time; each command carries only the changed item so a failed earlier edit is not written along with a later one.

Requests under other cache keys are page reads; duplicates while an earlier read for the same key is in flight are dropped because the in-flight reply already satisfies them.

### UI Preferences

`FilePreferenceStore` in `crates/argus-app/src/preferences.rs` implements the `PreferenceStore` port. UI preferences and window placement are atomically saved to `preferences.json` in the config directory, shared across launch entry points using that config directory. UI preferences are written only when changed by the user.

Preferences are stored under `values` and window placement under `window`, preserving other keys on update; see [Upgrading from Older Versions and Data](../guide/settings/updates.md#upgrading-from-older-versions-and-data).

Both `preferences.json` and `settings.json` are first written to a temporary file in the same folder, flushed to disk, and then replace the original file whole. Each write uses a temporary file of its own (`crates/argus-app/src/staging.rs`: the name carries the process ID and a counter, and the file is created only if it does not exist), so writes that overlap in time do not overwrite each other. Temporary files left by a power loss or crash during a write are removed by later writes: a temporary file of the same file still present after 10 minutes is deleted. Earlier versions shared one fixed temporary file name; when two processes saved at once, the shorter content could keep the end of the longer one after it, leaving a file that could not be parsed.

When `preferences.json` cannot be parsed as a whole, it is read from the complete JSON object at the start of the file, so a file with such a leftover end keeps all preferences; when the start is not a complete object, defaults are used. Before the next write, the original file is copied to `preferences.json.bad`, and then the repaired file is written from the object read (or an empty configuration); if the copy fails, nothing is written and the original file stays unchanged.

### Preference Migrations

When previously saved values must also change on upgrade, `MIGRATIONS` in `crates/argus-view-logic/src/prefs.rs` runs sequentially by step number, once per profile. Preference changes and the completed step count are written in the same atomic file replacement, recording the step count in `migrations` inside `preferences.json`.

If a batch of preference writes fails (for example, disk full), it is retained and prepended ahead of the next write for that profile. Migrations run based on the step count stored in the file at write time rather than what was read at startup. If saving a migration fails, pending steps are saved alongside the next preference write while preserving choices made after the migration. If the file could not be read at startup (for example, locked by another program), already-recorded steps in the file are not re-executed; if all steps are recorded and no other changes exist, no write occurs.

Step 1 is inactive. Its position stays reserved so existing migration counts still identify the correct next step.

### Configuration Import and Export

`crates/argus-app/src/settings/transfer.rs` handles writing, validating, and merging configuration files. Exported files are indented UTF-8 JSON containing format version `argusConfig` (currently `1`), application version `appVersion`, timezone-offset timestamp `exportedAt`, and two sections:

- `settings`: identical to `settings.json`, containing only values differing from defaults taken from `SettingsStore`'s current in-memory state (including unsaved edits).
- `preferences`: all preferences currently held in frontend `Prefs`, including the `migrations` step count, while omitting `window` placement.

Machine-, installation-, and security-specific settings are excluded from export and retain their local values on import, governed jointly by `keep_local`:

- Onboarding and version state: `onboarding`, `seenVersion`
- The local `languagePlugin` reference and the plugin file itself
- Local paths and graphics adapter: `historyDir`, `hardwareAcceleration`, `graphicsAdapter`
- Driver and privacy switches requiring explicit opt-in: `kernelSensors`, `aiAccess`
- Screen coordinates: `desktopMonitor.position`

Import reads the file on a background thread, rejecting files larger than 4 MiB, missing `argusConfig`, or carrying a version newer than supported. Settings omitted from the file revert to defaults, and preference keys are filtered through `FilePreferenceStore::valid_key`.

Once confirmed, the host writes the merged settings via `SettingsStore::update` (still rejecting saves in `unread` mode) and replaces preferences in `preferences.json` via `Prefs::replace`; if writing preferences fails, settings roll back to their pre-import snapshot. After restarting, `Prefs::migrate` runs any migration steps missing from older files.

After writing the files, `src-gpui/src/restart.rs` restarts Argus to apply the configuration. The old process launches its own executable, saves data through normal shutdown and exits. It passes only identity arguments (`--test`, `--identifier`), `--hidden` if the window was hidden and `--after-exit <old PID> <old process creation time>`. Other one-time options are omitted.

The new process inherits the old privilege level directly. It skips scheduled tasks, the privileged service and the administrator startup handoff. Before acquiring the single-instance lock, it waits up to 20 seconds for the process named by `--after-exit` to exit. This keeps activation requests away from the exiting instance. A mismatched creation time indicates PID reuse and ends the wait. Older versions pass only the PID, in which case the wait uses that PID alone.

## Language plugins

Four components handle language plugins.

- `crates/argus-plugin` defines and validates the format.
- `crates/argus-app/src/plugins.rs` saves and reads files.
- `src-gpui/src/language_plugins.rs` handles startup and switching.
- `src-gpui/src/frontend/pages/settings/plugins.rs` draws the settings card.

See [Language plugin security](../development/security.md#language-plugins) for the trust boundary.

`languagePlugin` stores the active plugin ID and leaves `language` intact. When the plugin is unavailable, Argus displays the language specified in `language`. Choosing a built-in language clears `languagePlugin`.

### Loading at startup

Startup overlaps validation with other work.

1. After reading settings, Argus writes `language-plugin-start.pending` in the local data directory and starts a background thread to read and validate the plugin.
2. Preparation of the sampler, history directory and window proceeds in parallel.
3. After creating the window and before the UI first requests strings, Argus retrieves the result and enables the translations. This avoids briefly displaying another language.
4. After the main window receives its first snapshot and draws, Argus removes the marker. Hidden startup skips waiting for the draw.

Step 3 waits up to 250 ms. On timeout Argus first displays the built-in language, then switches when reading completes unless the user changed languages meanwhile.

A leftover marker indicates that startup with a plugin failed to finish. Argus skips the plugin for one start, removes the marker and retries at the following launch. If it cannot write the marker, startup proceeds without this protection.

### Switching and previewing

A newly enabled plugin appears immediately. Confirmation within 15 seconds saves the selection. Otherwise Argus restores the previous language. Live preview checks the selected file once per second and updates only on valid content, without saving a copy or changing settings.

Switching changes `i18n::revision()`. This invalidates cached column widths, text images and sorting results keyed by the revision.

### Storing and reading plugin files

The local data directory holds up to 64 copies under `plugins\language`. File names use the first 32 hexadecimal digits of the plugin ID's SHA-256 hash. Starting at the user's local data directory, `plugins/folder.rs` opens each level relative to the open parent directory handle and rejects junctions and symbolic links.

Listing, reading, writing and deletion all use the open directory handle. An empty directory can become a junction after opening, so a new path lookup could reach its target. Writes create a temporary file and rename it. Deletion operates on one file at a time.

Argus reads the selected source file once and saves the exact bytes that passed validation.

## Data Directories and Identifiers

The configuration directory holds `settings.json` and `preferences.json`. The local data directory holds update files, diagnostic logs, language plugins and the disk details read marker.

Release identifiers come from `resources/app.json`. Development builds append `.devbuild` and a stable workspace fingerprint so separate workspaces isolate their settings and single-instance locks; tests can also pass an explicit isolated identifier.

## History

All builds default to storing history under `history` in the application's local data directory. `StorageController` in `crates/argus-app/src/sampler.rs` coordinates history and process-observation storage actions (`pause_history`, `resume_history`, and `clear_history`) on the sampling thread.

For the read-only snapshot mechanism of process observation, see [Process observation](core/history.md#process-observation). When executing a process-observation command, `commands::watch_process` holds the history-directory read lock until the sampling thread confirms; `WatchSlot` rejects requests while paused or targeting a superseded directory, and test instances without automatic recording sync the directory without writing.

### Changing the History Directory

Moving the history directory follows this sequence:

1. The host validates the path and performs a write test. When running as administrator with a split token, it also fetches the account's standard token (`TokenLinkedToken` at Identification level) and runs `AccessCheck` to verify that standard permissions can list and create files and subfolders in the target directory and read, write, and delete the test file (`history::standard_access`). Because the history folder is shared across privilege modes, missing access returns `StandardRights`; if the check call itself fails, it logs a diagnostic without rejecting the folder.
2. Through the sampler, recording pauses, observation files close, and background maintenance finishes.
3. All copies are staged on the target volume, verified by file length, and flushed to disk.
4. The staging directory is renamed to begin publishing.
5. Once all target files are in place, the new setting is saved, source files are cleaned up, and sampling resumes. Any source files that could not be deleted are reported in `historyLeftBehind` (count and previous directory) so the UI can notify the user.

If the process exits mid-migration, the next use of the target directory either discards incomplete staging files or finishes an already-started publish.

### Write Failures

When the recorder fails to open or write daily files twice in a row (retrying 5 seconds after the first failure), it records the failure category for that directory in `history::health` (access denied or read-only, disk full, or other), clearing it once writes succeed, history is cleared, or the recorder stops. In its sampling callback, the host compares `write_failures_begun` and emits `HistoryNotSaved` once for each new failure episode so the UI shows a notice.

The storage location row in Settings displays the cause from `notSaved` in `history_usage`. Whenever a failure clears or changes category, `write_failures_changed` increments and the host emits `HistorySavingChanged` so the UI refreshes.

### History Event Queries

`history_events` runs on a background command thread while holding the current directory read lock throughout. Parameters `from` and `to` are UTC milliseconds forming a half-open `[from, to)` range up to 400 days. The response contains `events` and `truncated`, returning up to 500 items sorted by start time descending.

Resource events provide `kind`, `from`, `to`, `peak`, `peakAt`, and `top`. When attributable process usage exists, `top` includes the name, share of all recorded process usage, and average over the recorded duration; otherwise it is `null`. Gap events provide `kind: "gap"`, start/end times, and `reason`.

## AI Access

While `aiAccess` is enabled, `src-gpui/src/automation.rs` runs a read-only named-pipe server on a background thread; `argus.exe --mcp` launched by an AI client acts as a stdio bridge translating MCP tool calls into pipe requests. Query types, responses, and the MCP protocol live in `argus_app::automation`, and the pipe transport lives in `argus_service::user_pipe`. For user instructions, see [AI Access](../guide/settings/ai-access.md).

### Pipe and Identity Verification

The pipe name is `\\.\pipe\Argus.Automation.<AppID>.<Session>.<User SID>`, created exclusively with `FILE_FLAG_FIRST_PIPE_INSTANCE`, limited to a single instance, and rejecting remote connections. Its DACL grants read/write access only to the current user, with a Medium integrity label so Low-integrity processes cannot write to it.

The server verifies the client token: same user, not inside an AppContainer, and at least Medium integrity. The bridge verifies the server token under the same rules; when Argus runs as administrator, a Medium-integrity bridge can still read its token, refusing the connection if it cannot.

Each connection handles a single request. Framing is a 4-byte little-endian length prefix followed by JSON, capped at 64 KiB for requests and 1 MiB for responses. Requests carry a protocol version (`PROTOCOL = 3`). Mismatched versions are rejected before reading the query payload.

### Response Data Sources

Responses read the latest sample from `Host::latest()` and the current history directory while holding the directory read lock; they never trigger sampling or read disk details. Services and startup items reuse reads from `argus_app::commands`.

Numeric units are encoded in field names (`MiB`, `KiBps`, `Percent`) and rounded to one decimal place; timestamps are local ISO 8601 with UTC offset. `%LOCALAPPDATA%`, `%APPDATA%`, and `%USERPROFILE%` in paths are replaced with environment variable names.

Unknown or unmeasured readings use `null`. A newly discovered process awaiting its first counter read (`counters_pending`) has only identifying data such as name and PID. CPU, memory, GPU, thread count, session and priority remain `null`. Per-program aggregation sums measured members only. Missing readings sort after zero values. Network traffic uses PID and creation time independently and stays `null` when creation time is unknown.

### Bridge Process

`--mcp` branches before elevation and single-instance checks: the bridge neither elevates nor registers as an app instance. Standard output carries only MCP messages, and errors go to standard error.

Before ending Argus processes that hold the program files, the installer's copy helper creates a named mutex per target file (`argus_app::installing`, named from an FNV-1a hash of the canonical path, consistent across versions) and holds it until the helper exits. If the bridge process finds at startup that the mutex for its own program file exists (a mutex created by an administrator installer that is denied when opened with standard permissions also counts as existing), it exits immediately: an AI client that reconnects automatically therefore no longer starts a bridge process from the file being replaced and makes the replacement fail.

Each tool call opens a fresh pipe connection. If the pipe does not exist, the presence of `<AppID>-sic` or `<AppID>-siw` windows distinguishes "Argus is not running" from "AI access is turned off". The last-access client shown in Settings is taken from the bridge's parent process, skipping launchers such as `cmd` and PowerShell.

The pipe server reads the bridge process's creation time during the connection. The host looks up the client-name cache by that connection's PID and creation time; on a cache miss, it verifies both against the latest snapshot before resolving and caching the client name. If creation time cannot be obtained or process identity cannot be confirmed, Settings shows a generic client name.

## Disk Details

`commands::disk_details` executes a one-shot read-only query by physical disk index under the protection of the disk-read marker; for call flow and returned structures, see [Disk details API](core/disk-details.md).

## Disk-Read Marker

The host brackets every disk-details read with a marker file (`disk_reads.rs`, mechanism in `crates/argus-app/src/read_marker.rs`): if the previous session ended abnormally during a read or its retention window, the next startup pauses automatic reads.

Because disk-details queries are answered by storage drivers, buggy drivers can trigger a blue screen after replying or hang indefinitely (see [Storage Driver Restrictions](core/hardware.md#storage-driver-restrictions)). Since the Details page can be restored on startup and reads on open, such a machine would otherwise crash on every launch.

Marker creation, retention, and evaluation work as follows:

- **Write**: Before issuing the query, the worker thread writes `disk-details-read.pending` to the local data directory and flushes it to disk (`FlushFileBuffers`), without involving the UI thread.
- **Retention**: After the read returns, the marker stays for 120 seconds before a background thread deletes it; any subsequent read resets the timer from its completion. In issue #133, blue screens occurred 8–35 seconds after the query returned, so the retention window is more than three times the longest observed delay.
- Normal exit, including Windows session end and exit before in-app updates, deletes the marker. The host waits up to 300 ms for an outstanding read and keeps the marker if it remains pending. After removal, reads started during shutdown leave the marker absent.
- **Marker present at startup**: Indicates the previous session ended abnormally during a read or retention window. The diagnostic log records one line containing only the disk index being read; opening the Details page skips reading and shows an explanation with a **Read anyway** button.
- **Resuming automatic reads**: User-requested reads proceed normally; once a read returns and survives the retention window, the marker is deleted and automatic reads resume. Until then, the marker remains—even across normal exits—so the problem does not recur automatically on later launches.
- **Detection and failures**: Abnormal exit detection checks only file existence; file contents are used solely to log which disk was read. Write, flush, or delete failures are logged without blocking reads; if deletion fails, the file is overwritten to indicate no pending read so the next startup treats it as absent.

## Argus Memory Logging

`argus.log` uses single-line short records to mark state transitions and three-line full records to track memory changes over time. Both formats carry the trigger `reason` and elapsed seconds `uptime_s`, reporting memory sizes in MiB.

### When Records Are Written

Main-window show, hide, minimize, and restore events, session lock and unlock, console and remote connect or disconnect, display off, on, and dim transitions, sleep and wake, and display configuration changes all trigger a `memory: event` short record. Session and display notifications are registered when creating the main window and are received even when starting hidden to the tray.

Graphics device loss logs `device_lost` and recovery logs `device_rebuilt`. Normal device replacement or adapter switching logs `device_switched` without incrementing the `losses` counter.

Notifications arriving within roughly 2 seconds of the first event coalesce into a single line, deduplicating reasons in order of first appearance joined with `+` (such as `reason=unlock+screen_on+show`). Each coalescing window is logged independently so re-locking shortly afterward appears on the next line, capturing state as of write time.

A background thread checks once per minute, writing a full `baseline` record ~1 minute after startup, `exit` on clean exit, and `growth` whenever private commit grows by at least 64 MiB and 25% over the previous full record (spaced at least 5 minutes apart).

After each full record, an hourly check decides whether to write a full `hourly` record: if both private commit and live Rust bytes changed by less than 4 MiB since the previous full record, only a single-line `reason=hourly` heartbeat is written, with at least one full record written every 6 hours. Short records preserve the hourly schedule and growth baseline.

Including heartbeats, at most 60 short lines are written in any rolling 1-hour window (counted after coalescing); excess lines are reported via `suppressed_events` on the next short line or the `process` line of the next full record.

### Readings and Interpretation

Short records report private commit, private working set, live Rust bytes, their gap, handle count, and current state. `draws`, `presents`, and `occluded` are cumulative counts since startup; subtracting lock and unlock rows reveals rendering activity while locked for comparison against changes in `gap`.

The `process`, `activity`, and `app` lines of a full record share the same `reason` and `uptime_s`. Comparing readings before and after growth within a run narrows down investigation targets as follows:

| Reading | Meaning and investigation target |
| --- | --- |
| `private_ws`, `ws`, `commit` | Private working set, total working set, and private commit (private working set is omitted when unavailable from the OS) |
| `rust`, `blocks`, `rust_peak` | Live Rust heap bytes, allocation count, and observed peak; when live bytes grow, inspect collections growing in tandem on the `app` line |
| `gap`, `heap_commit`, `heap_alloc` | Private commit minus live Rust bytes; when widening, compare against default-heap commit and allocation to check heap reservation, native libraries, or drivers |
| `private`, `mapped`, `image` | Committed sizes of private, mapped, and image address-space regions (shared pages can count here, so their sum differs from private commit) |
| `local`, `nonlocal` | Usage and budget for the UI adapter's local and non-local memory segments (integrated GPUs may back local segments with system memory) |
| `handles`, `threads`, `gdi`, `user` | When climbing steadily, check handle, thread, or GDI/USER object cleanup |

Both `activity` and short records include active page, window, lock, session, display, and power state (`console`, `remote`, `disconnected`, or `n/a` after `session=`), while `activity` also records display and monitor states. Sample, draw, present, non-zero present result, occlusion, and device-loss counts are deltas since the previous full record.

Atlases and collections on the `app` line are logged as `entries/estimated_size` (shared data may be counted in multiple places, so compare trends). `ui_age_s` is the age in seconds of UI cache stats, `n/a` indicates no reading yet, and `unavailable` indicates the counting allocator is not registered.

## Diagnostic Log Rate Limiting and Disk Fault Tolerance

When the same failure persists, diagnostic logging backs off repeated reports across 1, 2, 4, 8, and 15 minutes, then reports at most once every 15 minutes; `suppressed_repeats` records how many duplicates were coalesced in between.

Each failure is rate-limited independently: new errors report immediately, and 1 minute of silence resets a failure's backoff. Queries and sensor statuses when the service is not running are coalesced, and code 1077 (never started) on a freshly registered service is treated as normally stopped.

When free disk space reaches zero, `src-gpui/src/logging.rs` allows normal startup to continue in fileless mode while retrying log-file creation every 60 seconds so window startup is never blocked; log rotation renames files in place without requiring double free space.

## Restarting Windows Explorer

`crates/argus-app/src/explorer.rs` prepares a replacement Explorer before closing the old desktop.

### Verification and Preparation

`explorer.rs` verifies Explorer by desktop window, system image path, session, PID, and creation time. Before shutting it down, a replacement Explorer is created with its main thread suspended, parented to the old desktop process to inherit the original account's token, and checked to ensure account, session, elevation state, and integrity level match.

Both standard-permission and elevated desktops are recreated at their original privilege level. An elevated desktop requires Argus to be running as administrator and also supports administrator accounts without a split token.

Process and thread object DACLs and integrity labels are copied from the desktop token as well, preventing administrator-created objects from blocking the standard account from managing Explorer afterward. If preparation fails, the original desktop stays untouched and the unstarted replacement process is cleaned up.

### Replacing the Desktop

Before asking the old desktop to exit, Argus creates a temporary hidden window to receive the Windows `TaskbarCreated` broadcast. Even when elevated, the window accepts this message from standard-permission Explorer. Once the replacement process is ready, Argus replaces the desktop in the following order.

1. If both the desktop window and current taskbar respond to messages, request the taskbar to exit and wait up to 5 seconds; if unresponsive or the taskbar is missing, skip waiting and terminate the old instance directly.
2. If the old desktop is still running, terminate that instance via the handle opened earlier and wait up to 30 seconds to confirm exit.
3. If Windows already recovered the desktop, use that instance; otherwise resume the prepared Explorer.
4. Report completion after a creation broadcast matching the new Explorer instance and taskbar window, with both responsive to messages for one continuous second. Both checks run in parallel. The new taskbar may already respond during Start menu initialization. The readiness timeout is 40 seconds, after which Argus reports recovery failure.

Even if the existing Explorer is hung or lacks a taskbar, the preparation phase still verifies and inherits its account token through a kernel handle—avoiding a deadlock where a hung desktop prevents restarting the desktop—while rejecting the action outright if the taskbar belongs to a third-party shell process. Process termination entry points recognize the current desktop Explorer, and the file-lock dialog offers a **Restart** button for it as well.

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

The updater handles downloads, cancellation and verification before installation. It checks both Minisign and ML-DSA-65 signatures and their bound version numbers against the public keys in `resources/app.json`. The whole installer must pass both checks on download completion, cache restoration at startup and before installation. Release notes have a separate signature check and remain hidden if it fails.

Automatic mode records successful routes separately for manifests and installers. If the preferred manifest request remains pending after 2 seconds, Argus also queries the other source. The first valid response ends the check. A route change cancels the current request and starts a fresh check. Changing channels also revokes the previous channel's installation option.

The resume header stores a digest of the version, architecture, channel and both signatures, a source URL digest, the known total length and a strong ETag. Requests to the same URL with a strong ETag use `If-Range`. When switching sources or without a strong ETag, Argus rereads up to 16 KiB to verify the saved tail. A 206 response must match the expected start, end, total length and actual bytes read. A 200 response rewrites from the beginning. A 416 response or range conflict discards the partial file and retries once.

Partial files remain separate from verified installers. After download, the updater verifies the entire result. A failed signature check on reassembled content discards the fragments and triggers a full download and verification. Only an installer that passes complete verification can receive an installation record in `pending.json`.

The installer exits running UI copies, updates existing administrator startup records, and refreshes the privileged service. Installed copies running via administrator startup or Task Manager replacement still support in-app updates, while portable builds provide a download link.

The updater identifies an installed copy by the `argus.exe` registered in the uninstall entry: when the running program is that file, or is an administrator startup copy whose source is that file, it updates as an installed copy. Portable builds can also enable Task Manager replacement, so the replacement's UI copy is treated as installed only when an installed copy exists on this computer; otherwise the copy comes from a portable build and likewise offers only a download link. Without this, the installer would install another copy under Program Files while the portable build's program files and the shortcuts pointing to them stayed at the old version.

`--argus-updater-check` reports the installation type before UI startup for packaging verification.

## Update Notifications

Windows notifications for new versions are emitted from the tray icon (`NIF_INFO` via `Shell_NotifyIcon`, `shell::notify_update`). The UI decides when to send them (`update_notice` in `argus-view-logic`): once per version, switching to a bottom-right in-window notice when the window is in the foreground. When the tray icon is hidden, the UI suppresses system notifications in favor of the bottom-right in-window notice; the tray thread likewise discards notifications received while hidden and does not replay them when the icon is shown again.

The tray thread keeps only the latest numbered notification and hands it to Shell on the next icon write, never repeating it once accepted. Notifications omit a body icon, show the app's own name and icon in the title bar, and set `NIIF_RESPECT_QUIET_TIME`.

Clicking the notification delivers `NIN_BALLOONUSERCLICK` to the tray callback, opening the update dialog before showing the main window so returning to the foreground does not prompt about the background refresh interval. Test instances neither create a tray icon nor send notifications.

WinRT toasts (vendored GPUI's `App::show_system_notification`) are not used. Measured on Windows 11 build 26300, when an AppUserModelID is registered only under `HKCU\Software\Classes\AppUserModelId`, Windows marks its notifications as delivered yet neither shows a popup nor adds them to Notification Center, and the app receives no `Activated` or other events. Only installed builds have a Start Menu shortcut carrying that AppUserModelID.
