# System Tray, Monitors, and Shortcuts

This page explains how Argus behaves while running in the system tray, along with the tray icon, hover card, quick panel, Desktop monitor, Taskbar monitor, and Components page settings.

## Running in the Background

By default, closing the Argus window keeps it running in the system tray, with the Taskbar monitor, Desktop monitor, history recording, and rules running as usual. After turning off **Keep running in the background when closed** on the Components page, closing the window exits Argus and these features stop with it. Tray-related settings are gathered on the [Components page](#components-page) (Ctrl+7).

When that option is off and the Taskbar monitor or Desktop monitor is showing, closing the window first opens a confirmation dialog naming the monitors that will close with it:

- **Keep running**: Turns on **Keep running in the background when closed**; the window closes to the background and the monitors keep showing.
- **Exit anyway**: Exits Argus. Check **Don't ask again** before clicking to have closing the window exit directly from then on.
- **Cancel**: Returns to the window.

Closing a minimized window from the taskbar restores the window first and then asks. Exiting from the quick panel or tray menu does not ask.

### Showing and Hiding the Window

Click the tray icon or press Ctrl+Alt+Esc to show or hide the window; the shortcut can be changed or disabled in [Settings](settings/shortcuts.md#global-shortcut). When the tray icon has keyboard focus, pressing Enter or Space also toggles the window. Whether Argus hides depends on how it was triggered:

- Clicking the tray icon hides the window if it is not covered by another window.
- Pressing the shortcut hides the window only if it is currently the active foreground window.
- If the window is covered, minimized, or on another virtual desktop, Argus brings it to the front.

Launching Argus again while an instance is running shows the existing window. Enabling **Start when signing in to Windows** launches Argus with `--hidden` so it starts quietly in the tray. For startup and authorization rules under **Run as administrator**, see [Permissions](settings/permissions.md#run-as-administrator).

### Background Sampling and Memory

Once the window is closed to the background or hidden in the tray, UI rendering pauses while sampling, history recording, and rules continue at **Refresh rate in the tray** (5 seconds by default, configured on the [Components page](#components-page)). When the window is minimized to the taskbar, **Refresh rate while minimized** applies instead; that interval, overrides while the Desktop or Taskbar monitor is visible, and freeing memory after staying hidden are covered in [Data and history](settings/data.md#refresh-intervals).

For how tray CPU, GPU, and memory overhead is measured, see [Performance measurement](../development/performance.md).

## Tray Icon

The tray icon defaults to **App icon** and can be switched from the **Tray icon** dropdown on the Components page:

- **Trend**: Each column of dots in the Argus emblem represents one sample, lighting from bottom to top according to CPU usage. The rightmost column is newest in the accent color, shifting left on each update.
- **Share**: Lights a proportionate number of dots for current CPU usage—25 dots (4% each) at 16–24 px, or 100 dots (1% each) at 32 px.
- **Number**: Displays the CPU usage percentage as digits.
- **Runner**: Cycles a 5-frame cat silhouette at a frame interval between 25 ms and 500 ms based on CPU usage, colored by memory usage (taskbar text color below 70%, amber from 70%, red from 90%).

Trend, Share, and Number follow the CPU utilization row in [Thresholds](#thresholds): by default, the newest column, lit dots, or digits turn amber at 80% CPU and red at the Critical threshold if one is set. The emblem and digits switch between white and black to match the taskbar's light or dark theme, matching system icons.

Trend, Share, and Number update at the active refresh interval (**Refresh rate** while visible, or **Refresh rate in the tray** while hidden). Runner animates independently of sampling, updating its pace and color from the latest reading; when no reading is available, it runs at minimum speed in the taskbar text color, and switching styles stops the animation loop.

When a new version is ready, an accent dot appears on the icon: right of the emblem's title bar for Trend, replacing the top-right dot for Share, at top-right for Number and Runner, and at bottom-right for App icon.

The tray icon uses a stable identifier per executable path so Windows remembers whether it belongs on the taskbar or in the overflow area.

## Hiding the Tray Icon

Turn off **Show tray icon** on the Components page to hide the tray icon while Argus keeps running as usual, with sampling, history recording, and rules unaffected. Whether Argus stays in the background after the window closes is still decided by **Keep running in the background when closed**: when that option is off, closing the window exits Argus, and the description of **Show tray icon** notes this. While hidden:

- Unavailable: Clicking the icon to toggle the window, the hover card (if enabled), the quick panel or tray menu, and Windows notifications for new versions (if enabled).
- Still opens the window: The [global shortcut](settings/shortcuts.md#global-shortcut) (when enabled and registered), clicking the [Taskbar monitor](#taskbar-monitor), double-clicking the [Desktop monitor](#desktop-monitor), or launching Argus again.

When at least one of the global shortcut, Taskbar monitor, or Desktop monitor is available, the icon hides immediately with a confirmation toast in the bottom-right corner. When all three are off, closing the window leaves relaunching Argus as the only way to reopen it: Argus asks for confirmation before hiding and shows an amber note on the Components page afterward.

While the icon is hidden, icon-dependent settings in the System tray section (**Tray icon**, **Hover card**, **Hover card hints**, **Right-clicking the tray icon**) collapse and expand again once shown. New versions are announced inside the window when opened instead; see [Updates](settings/updates.md).

Turning **Show tray icon** back on takes effect immediately without confirmation using the current style and live reading; notifications skipped while hidden are not replayed.

## Hover Card and Quick Panel

While the hover card or quick panel is open, sampling switches to the foreground **Refresh rate** so readings and curves stay live, returning to the tray interval once closed. Both follow the app theme and fade in and out when **Window transitions** and Windows animation effects are enabled.

### Hover Card

Resting the pointer over the tray icon opens the hover card (waiting 0.4 s after Windows registers hover so passing over the icon does not trigger it). It shows live CPU, memory, and GPU usage, network receive/send rates, and click / right-click hints.

Turning off **Hover card hints** hides the click and right-click hints at the bottom of the card while keeping its readings; it is on by default. Turning off **Hover card** falls back to the standard system tooltip showing CPU and memory usage.

### Quick Panel

Right-clicking the tray icon (or pressing the Menu key while it has focus) opens the quick panel by default above the taskbar next to the tray icon:

- Version number at the top; when an update is ready, an **Update** button opens the update dialog.
- Four live cards for CPU, memory, GPU, and network, each with a 60-sample curve; click any card to jump to that device on the Performance page.
- The three busiest processes by CPU; click any process to locate it on the Processes page.
- Footer actions for **Open Argus**, Pause/Resume updates, **Tray settings** (opens Components), and **Exit Argus**.

<picture>
<source media="(prefers-color-scheme: dark)" srcset="../../docs/images/guide/tray-panel-en-dark.png">
<img src="../../docs/images/guide/tray-panel-en-light.png" alt="Quick panel: Argus title and version at the top, four live cards with curves for CPU, memory, GPU, and network in the middle, the top three CPU-consuming processes below, and Open Argus, Pause updates, Tray settings, and Exit Argus buttons at the bottom">
</picture>

Click outside the panel, press Esc, or right-click the tray icon again to dismiss it. You can right-click immediately to reopen it without waiting.

When the tray icon is inside the **Show hidden icons** overflow flyout, the hover card and quick panel open above the flyout without covering it. Opening the panel, hovering it, or clicking buttons inside keeps the overflow flyout open; clicking outside or pressing Esc closes both together.

### Tray Menu

**Right-clicking the tray icon** on the Components page can be switched to **Menu**, which lists only **Open Argus**, **Update to x.y.z** (when an update is ready), and **Exit Argus**.

## Desktop Monitor

The Desktop monitor shows selected readings in a compact window on the desktop. It is off by default and enabled on the [Components page](#components-page).

<picture>
<source media="(prefers-color-scheme: dark)" srcset="../../docs/images/guide/desktop-monitor-en-dark.png">
<img src="../../docs/images/guide/desktop-monitor-en-light.png" alt="Desktop monitor in List layout: CPU, Memory, and GPU each show a utilization bar and percentage, Disk shows read and write rates, and Network shows receive and send rates">
</picture>

### Readings Shown

**Readings shown** on the Components page is laid out like a table grouped by device category, with the device and identifying details on the left and its selectable readings on the right. Both the Desktop monitor and Taskbar monitor follow this table's order; the default order and available readings are:

- **CPU**: Utilization (default), Temperature, Clock, Power.
- **Memory**: Percentage (default), In use (GB), Temperature.
- **GPU**: Utilization (default), Temperature, Hotspot, VRAM temperature, Memory (VRAM %), Clock, Power, Fan.
- **Disk**: Read & write (default), Active time, Temperature.
- **Network**: Receive & send (default).
- **Motherboard**: Fan.
- **Other**: Charge level (Battery), Battery power, Up time.

Hotspot, VRAM temperature, Memory temperature, and Motherboard fan appear only when provided on this PC, while already-selected items stay visible. Memory temperature and Motherboard fan require [Kernel sensors](settings/kernel-sensors.md). When a GPU is powered down and reports no telemetry, its Hotspot and VRAM temperature options remain selectable.

When multiple GPUs, disks, network adapters, or motherboard fans are detected, each device appears on its own row so you can pick readings per device:

- Disks show drive letters (or "Disk N" when unmounted), model, and capacity; network adapters show connection name and adapter model; GPUs show name and dedicated VRAM.
- The first row under Disk and Network is **Smart disk display** and **All network adapters**: rates are totals, while disk active time and temperature use the highest disk. With only one disk or network adapter, only this row appears.
- The first row under Motherboard is **All motherboard fans** (taking the highest speed), followed by individual hardware channel numbers matching the **Performance** page. Stopped fans report no reading.
- The first GPU row is the default GPU (the one with the most dedicated VRAM), used by unspecified GPU readings.
- Chosen devices are remembered by model and name across restarts and reconnects. Disconnected devices display a dash and keep a "Not connected" row in the table so you can deselect them. When only one device of that kind remains after a disconnect, readings assigned to it show as selected on that row and can be deselected directly.
- Per-device readings prefix the device name on the Desktop monitor (such as "C: Temperature" or "UHD Graphics 770 Utilization") and use the device name as the rate heading; on the Taskbar monitor, they use drive letter, connection name, or GPU index. Multi-GPU numbering matches the **Performance** page, starting at `GPU0`.

Reading order is configured independently for each monitor and saves immediately on drop:

- Drag a category handle or device name up or down to reorder categories (for example, placing Disk ahead of CPU). The dragged category follows the pointer while leaving a tinted placeholder and shifting other categories aside.
- Drag a reading to reorder it within its category (shared across devices in that category); clicking still toggles selection. The first reading in each group is displayed as the primary large figure on the Desktop monitor (and as the curve in Curves style)—for example, moving Power before Utilization makes Power the CPU group's lead metric.
- Device order within a category stays fixed: the default device first, followed by remaining devices in OS-reported order.

### Layout and Styles

Consecutive readings from the same device combine into one group with a single heading, labeling additional readings by their option name (Temperature, Clock, Power, In use, and so on).

Choose **Layout** on the Components page:

- **Panel** (default): Stacks device groups vertically with List, Curves, and Gauges styles.
- **Strip**: Lines all readings horizontally for placement along a screen edge, separated by vertical dividers and wrapping between groups if wider than the monitor's work area.

Panel styles preview your chosen readings as clickable cards under **Style**:

- **List** (default): Each group's first row shows the group name, progress bar, and value. Additional bounded readings (percentages, temperatures, memory in use) each get an aligned progress bar row, while unbounded readings (clocks, power, and so on) arrange below in three columns.
- **Curves**: Group name and value on the left, with a 1-minute curve for the group's first reading filling the full group height on the right (0 at bottom, max at top; dual lines for disk and network).
- **Gauges**: Two-column tiles per group; bounded lead readings render as a ring gauge beside the name and value with extra readings below, and a lone tile on the last row spans full width.

In List and Curves styles, **Grouping** sets how groups separate from each other: **Cards** (default), **Color strips**, or **Dividers**.

### Progress Bars and Colors

Percentages, temperatures, and battery charge include progress bars (rings in Gauges, mini vertical bars in Strip), while clocks, power, fan speed, and up time display numbers only. Unavailable readings show a dash; readings provided exclusively by kernel sensors instead state the reason (such as "Off"); see [Hints when readings are missing](settings/kernel-sensors.md#hints-when-readings-are-missing).

**Battery power** shows net charge/discharge power summed across all batteries: negative while discharging, positive while charging, and absolute value on curves. When running solely on battery, the magnitude of discharge power reflects whole-system DC power draw. If any battery lacks a power reading, the total shows a dash.

Values and bars turn amber at the High threshold and red at the Critical threshold; see [Thresholds](#thresholds). By default, no Critical threshold is set, and amber triggers on:

- Percentages and CPU, GPU, or Memory temperatures reaching 80% (80 °C).
- GPU hotspot or VRAM temperature reaching 95 °C.
- Disk temperature reaching the drive's reported warning temperature, or 70 °C if unreported.
- Battery on battery power at or below 20%.

Disk and network display read/write and receive (↓) / send (↑) rates, following the **Network speed unit** setting.

Default metric sources:

- Unspecified GPU readings use the GPU with the largest dedicated VRAM, falling back to "% TDP" when measured watts are unavailable.
- Disk active time uses the busiest disk, disk temperature uses the hottest disk, and memory temperature uses the hottest module.
- CPU power prefers package power and falls back to core power.

### Window Position and Controls

When first enabled—or if its previous display is disconnected when enabled—the Desktop monitor appears at the top-right corner of the primary display's work area. Drag anywhere on the window to move it (clamped inside the pointer's display work area) and release to save. If its display disconnects while running, the window moves temporarily to the nearest display while preserving its saved position, returning automatically when the display reconnects (unless dragged elsewhere in the meantime).

When layout, style, or readings change, the window resizes while anchoring its right edge if positioned on the right half of the display (or its left edge otherwise), staying within the work area.

Clicking does not steal focus from the active window. Double-click to open Argus, or right-click to open its menu: **Open Argus**, **Layout** (List panel, Curves panel, Gauges panel, or Strip), **Always on top**, **Lock position**, **Component settings…** (opens Components), and **Turn off desktop monitor**.

Hovering briefly over a device group opens that device's [Detail card](#detail-cards) beside the window—to the right of a panel (or left if space is tight) aligned with the group top, or below a strip or wide short panel (above if space is tight) centered on the group.

Once open, moving to another group switches the card immediately (Battery and Up time have no card). You can move the pointer onto the card to interact with it; moving off both the window and card closes it after a brief delay, and pressing a mouse button on the monitor closes it immediately.

Window options:

- **Always on top**: On by default; turning it off lets other windows cover it normally.
- **Lock position**: Prevents dragging.
- **Click-through**: Passes clicks and drags to windows underneath, disabling hover and detail cards; can only be turned off again on the Components page.
- **Opacity**: 100% (default), 90%, 80%, 70%, or 60% across the whole window.

The Desktop monitor follows the app theme and language.

## Taskbar Monitor

The Taskbar monitor displays selected readings directly on the Windows taskbar. It is off by default and enabled on the [Components page](#components-page), defaulting to CPU, Memory, and Network with the same selectable metrics as the Desktop monitor.

Monochrome text adapts to the taskbar's light or dark theme. Values turn amber at High and red at Critical using the shared [Thresholds](#thresholds) (curves in the Curves and Two-row curves styles change color too, while capsule dots keep their device colors). Text scales with taskbar height, filling most of the height on Windows 11.

### Taskbar Styles

Under **Style** on the Components page, five cards preview your first two chosen readings as they will appear on the taskbar, always arranged in two rows (two cards above, three below):

- **Labels** (default): Device-colored name on the left and value on the right, arranged in two rows by default (or one row). Single-value readings pair into two-row columns while disk and network rates each occupy a column; in one-row mode, readings line up horizontally. A taskbar too short for two rows always uses one row.
- **Two-row curves**: The same two rows of names and values as Labels, with each reading that has history drawing its last 40 samples as a curve behind the text (uptime has no trend and draws no curve). Curves use the device color as in the Curves style, but at about 60% of its opacity, so the text always stands out more than the curve; disk and network draw one curve each for their two rates, above and below. On a low taskbar it shows as Labels.
- **Curves**: A tinted mini-tile per item with name and value above a 40-sample sparkline in the device color (CPU cyan, Memory purple, GPU pink, Disk amber, Network green), shifting to amber or red on threshold alerts.
- **Capsules**: Rounded pills in a single row showing a device-colored dot, name, and value; disk and network pair both rates in one capsule behind device-colored arrows.
- **Large figures**: One column per item with a small device-colored label above a large left-aligned figure and smaller dimmed unit; disk and network stack their two rates in two rows.

In the Curves and Two-row curves styles, percentages and temperatures scale to 100; rates scale to the window peak (at least 1 MB/s so idle stays near the bottom); clocks, power, and fan speed scale between their window min and max so changes stand out.

Two-row curves, Curves, Capsules, and Large figures require two-row height and fall back to Labels on a low taskbar; every style reserves stable value widths to minimize horizontal jitter as readings change.

Appearance options under **Taskbar monitor** apply immediately and update the style previews:

- **Rows**: **Two rows** (default) or **One row**, applying only to Labels on a horizontal taskbar (low taskbars always use one row).
- **Label color**: **Monochrome** uses black on a light taskbar and white on a dark taskbar, **Colored** (default) colors labels by device, and **Custom** lets you pick from a palette or enter a hex code.
- **Value color**: **Monochrome** (default), **Colored**, or **Custom**; values still turn amber or red when reaching High or Critical thresholds. The Desktop monitor also lets you set a normal **Value color** independently.
- **Text size**: **Small**, **Medium** (default), or **Large** (0.85×, 1.0×, or 1.1× on top of taskbar height scaling), across all five styles and vertical taskbars.
- **Font**: Defaults to Segoe UI Variable and can be set to any installed font independently of the [Interface font](settings/appearance.md#interface-font-and-monospaced-font), across all five styles; see [Taskbar monitor font](#taskbar-monitor-font).
- **Font weight**: **Standard** uses regular (400) labels and medium (500) values; **Bold** uses bold (700) for both across all five styles, falling back to the closest weight if a font lacks it.
- **Opacity**: 100% (default), 90%, 80%, 70%, or 60% for text, tiles, and capsules; the window draws no solid backdrop so the taskbar always shows through, and hover highlights remain unchanged.

### Taskbar Monitor Font

Click the font name on the **Font** card to open the font picker, which shares the list, search, and keyboard controls of the [Interface font](settings/appearance.md#interface-font-and-monospaced-font) dialog. The right side previews the first two Taskbar monitor readings using your current style, text size, font weight, value color, and opacity, and warns if the font lacks characters for the current language or has proportional digits that cause jitter. Selecting **Default** at the top or clicking **Reset** on the card resets to Segoe UI Variable.

Numbers render with tabular digits, and fallback rules for missing fonts and saving by English family name match [Interface font and monospaced font](settings/appearance.md#interface-font-and-monospaced-font).

### Number Format

**Number format** on the Components page controls how percentages, temperatures, and rates are formatted across all five Taskbar monitor styles without affecting the Desktop monitor, hover card, tray icon, or clocks/power/fan/memory-in-use/up-time formatting. Three preview cards (rendered as two-row Labels with your current text size, value color, and opacity) switch presets on click:

- **Standard** (default): Matches the Desktop monitor, e.g., `74%`, `1.3 MB/s`, `86 KB/s`.
- **Compact**: Drops `B` and `/s` on rates to keep only the unit's first letter (starting at `K`), drops decimals at 10 and above, and promotes to the next unit at 1000, e.g., `1.3M`, `12M`, `86K`. Percentages and temperatures stay unchanged.
- **Steady**: Shows the average of the latest 3 samples using Standard formatting.

Click **Show options** to customize individual controls; any combination differing from the three presets selects **Custom** and summarizes non-default options:

- **Rate style**: Standard (default) or Brief (same as Compact).
- **Smallest rate unit**: **Auto** (default) or `MB/s` (`MiB/s` under IEC units), forcing rates below 1 MB/s to show in MB/s (e.g., `0.1 MB/s`), or at least `Mbps` when using [bits per second](metrics.md#network-rate-units).
- **Decimals**: **Auto** (default), **0**, or **1**, applying to percentages, temperatures, and rates. Auto matches the Desktop monitor (whole numbers for percentages, temperatures, and KB/s; 1 decimal for MB/s and bit rates; 2 decimals for GB/s; under Brief rates, 1 decimal below 10, 0 decimals at 10+, and 0 decimals for `K` byte rates).
- **Percent sign**: **Show** (default) or **Hide** (numbers only).
- **Smoothing**: **Off** (default), **Average of 2**, or **Average of 3**. Smoothing affects displayed digits only—threshold colors still evaluate the latest raw sample, and curves in the Curves and Two-row curves styles, history, and other components keep raw values.

### Reading Labels

Readings are labeled by device name by default, switching subsequent adjacent readings of the same CPU or GPU to parameter names (such as `CPU 74%` followed by `Temp 75 °C`).

Under **Readings shown** on the Components page, hover over a selected Taskbar monitor reading and click `⋯` to set a custom taskbar name (up to 12 characters; leave empty to restore default), or click `⇅` on a selected disk or network rate to swap the top/bottom (or left/right) order of the two rates. Custom names and swapped rate order apply only to the Taskbar monitor. Two-row curves takes default names by position like Labels and is always arranged in two rows regardless of the **Rows** setting.

### Vertical Taskbar

When the taskbar is docked on the left or right edge of the screen, readings stack vertically from top to bottom, adapting text size and unit placement to the taskbar width; Two-row curves shows as Curves cards on a vertical taskbar. Because vertical taskbars have limited free space, typically only the first few readings fit; see [Position](#position).

### Display

By default, the Taskbar monitor appears on the primary display's taskbar. On multi-monitor setups, switch to another display under **Display** on the Components page or from the taskbar monitor's right-click panel. Displays are remembered by hardware identity across restarts and same-port reconnects, while **Main display** always follows Windows' primary display setting.

If the chosen display disconnects or has no taskbar (when Windows' **Show my taskbar on all displays** is off), the monitor temporarily falls back to the main display and moves back within ~2 seconds once the chosen taskbar returns. The same applies when switching projection modes (Win+P): returning to Extend restores the monitor to your chosen display automatically.

Secondary taskbars have no notification area, so readings appear beside the clock at the right end.

### Position

By default, the Taskbar monitor sits **Next to tray**, and can be switched to **Left side** (top on a vertical taskbar). On the native Windows 11 taskbar, **Left side** requires centered taskbar buttons (when buttons are left-aligned, the monitor stays next to the tray); when the Widgets button is visible on the primary or secondary taskbar, the monitor yields space inward for it (unless Widgets is disabled via Group Policy).

Whenever space cannot fit every reading, all styles display only complete readings (showing or omitting both disk rates or both network rates together), followed by `+N` (below on vertical taskbars) for hidden items, omitting `+N` too if it cannot fit. Hidden readings remain viewable in the card and panel; see [Clicking and panel](#clicking-and-panel).

If Windows Explorer restarts, the monitor reattaches automatically; moving the taskbar to another screen edge adapts the orientation automatically. Changing taskbar button alignment or the Widgets toggle in Windows taskbar settings updates the monitor position immediately without restarting Argus—even when running as administrator. When the taskbar is set to auto-hide, moving the pointer to the screen edge occupied by the monitor unhides the taskbar normally.

#### Native Windows 11 Taskbar

On the native Windows 11 taskbar, readings avoid overlapping the Start button, app buttons, and Widgets button:

- Both positions compute available room from the actual bounds of these buttons, including when taskbar buttons show labels.
- When readings exceed available room, only the first items that fit are shown in order, counting the rest as `+N`; if not even one reading fits on the chosen side, it falls back to the other side.
- Opening or closing windows or widening button labels adjusts the visible readings within about 1 second.

When taskbar buttons are left-aligned (or top-aligned vertically), readings sit next to the tray after the last task button. When tools such as Windhawk pin the Start button to the left end of the taskbar while task buttons stay centered, **Next to tray** readings sit after the last task button; **Left side** readings sit between the Start button (and any buttons the tool also pins to the left end) and the centered task buttons, moving next to the tray when there are so many task buttons that they sit right next to the Start button.

#### Windows 10 and Classic Taskbars

On Windows 10 and classic taskbars (StartIsBack, StartAllBack, and similar), the monitor automatically narrows the task button strip to make room and supports both **Next to tray** and **Left side**. When a classic taskbar centers the Start button as well, **Left side** prefers free space left of the Start button; the monitor also coexists side by side with tools such as TrafficMonitor that narrow the taskbar, and both keep their positions when the monitor is toggled repeatedly. If space cannot fit even one reading, it hides temporarily, and turning off the monitor or exiting Argus restores the original taskbar space.

### Offset

**Offset** below **Position** sets the gap (in pixels at 100% scale, defaulting to 0 and saved separately for **Next to tray** and **Left side**) between the monitor and the tray (or the taskbar's left/top edge) to leave room for other taskbar widgets. You can also right-click the Taskbar monitor and choose **Adjust position** to drag it directly along the taskbar or nudge it with the arrow keys (hold Shift for 10 px steps), pressing Enter to save or Esc to cancel.

### Clicking and Panel

Click the Taskbar monitor to show or hide the Argus window, just like clicking the tray icon. Resting the pointer on a reading opens that device's [Detail card](#detail-cards) (adjacent readings of the same device share one card, while VRAM readings open a separate card sorted by dedicated GPU memory; Motherboard fan, Battery, and Up time have no card); resting on `+N` lists readings hidden for lack of space. Moving the pointer away briefly or clicking the monitor closes the card.

Right-clicking opens the Taskbar monitor panel above the monitor (beside it on vertical taskbars):

- **Style**: Five live preview cards of your first two readings; click to switch.
- **Display**: Lists Main display and all connected displays on multi-monitor setups; clicking moves the monitor and closes the panel.
- **Readings shown**: Rows for CPU, Memory, GPU, Disk, Network, Motherboard, and Other in Taskbar monitor order, matching the Components page. Selected readings highlight in their taskbar color; readings hidden for lack of space show a dashed outline labeled "Not shown" with a count above the list.

Drag category names or readings inside the panel to reorder them just like on the Components page. Multiple GPUs or disks switch via tabs (a dot marks tabs with selected readings, and hovering shows the model); network adapters appear individually.

The bottom of the panel provides **Component settings…**, **Adjust position**, and **Turn off taskbar monitor**. When the screen cannot fit the entire panel, the style and readings area scrolls while keeping the footer buttons visible. Switching styles or toggling readings keeps the panel open and saves immediately; click outside, press Esc, or right-click the monitor again to close.

### Detail Cards

Detail cards appear when hovering a reading on the Taskbar monitor or a device group on the [Desktop monitor](#window-position-and-controls), updating live with each sample:

- **Device**: Name and model ("All network adapters" when unspecified, busiest disk when unspecified, or "Not connected" with blank values for a disconnected specific adapter).
- **Primary reading**: Utilization for CPU/GPU, percentage for Memory, active time for Disk, receive/send rates for Network, beside a 60-sample curve.
- **Three stats**: Temperature, Clock, Power for CPU; In use, Available, Committed for Memory; Temperature, Memory, Power for GPU; Read, Write, Temperature for Disk; Connection, Type, Link speed for Network.
- **Busiest**: Top 5 apps summed across all their processes (matching **Apps** rows on the Processes page, with process count after each name) plus a combined row for remaining processes. GPU cards count only that GPU's engines and label each app's busiest engine. Disk and network app rates are totals across all disks or adapters (noted when viewing a specific device); when per-process disk requires the privileged service or per-process network is unavailable, the card explains why.
- **GPU memory reading**: Cards opened from a GPU memory reading rank busiest apps by dedicated GPU memory instead, summed across all GPUs.

Click an app to locate it on the Processes page. Hovering reveals `⋯`; click `⋯` or right-click to **Go to process**, **Open file location**, or end the process (**End all N processes** for multi-process apps, confirmed in the main window, or executed immediately when [**Confirm before ending a task**](settings/appearance.md) is off).

Footer links **Open in Performance** (hidden for disconnected adapters) and **View history** jump to those pages. Hiding the Taskbar or Desktop monitor closes any open card.

## Components Page

The Components page centralizes settings for the System tray, Desktop monitor, Taskbar monitor, and Thresholds, plus a preview of the planned Crow's nest component. A search box at the top of the left sidebar filters settings on the page in real time (press Ctrl+F to focus, Esc to clear). The sidebar lists five sections—System tray, Desktop monitor, Taskbar monitor, Thresholds, and More components—behaving like [Settings](settings.md): highlighting follows scroll, clicking jumps directly, content caps at 960 px wide, and the sidebar hides in narrow windows.

Opening Components from **Tray settings** in the quick panel or **Component settings…** in the Desktop or Taskbar monitor jumps straight to the matching section. The **Tray and components** card under **Settings → Startup and tray** also links here.

When the Desktop monitor or Taskbar monitor is off, its section shows only the toggle and collapses the remaining settings, expanding them once turned on. **Rows** under Taskbar monitor applies only to Labels style and collapses under other styles, while **Label color** and **Value color** apply across all five styles. Collapsing and search behavior match [Settings](settings.md).

Selecting **Custom** on a color option lets you click the color swatch to open the color picker, where you can choose from the palette or type a 6-digit hex color (saved on Enter or blur, and closed automatically on page switch).

Settings in the System tray section:

| Setting | Options | Effect |
| --- | --- | --- |
| Show tray icon | On (default), Off | When off, only the icon is hidden and Argus keeps running; see [Hiding the tray icon](#hiding-the-tray-icon) |
| Tray icon | App icon (default), Trend, Share, Number, Runner | Visual style of the tray icon; see [Tray icon](#tray-icon) |
| Hover card | On (default), Off | See [Hover card and quick panel](#hover-card-and-quick-panel) |
| Hover card hints | On (default), Off | Whether the click and right-click hints show at the bottom of the hover card; collapses when Hover card is off |
| Right-clicking the tray icon | Quick panel (default), Menu | Action when right-clicking the tray icon |
| Keep running in the background when closed | On (default), Off | When off, closing the window exits Argus |
| Reopen from tray | Keep current page (default), Open default page | Which page appears when reopening from the tray |
| Refresh rate in the tray | Every 0.5, 1, 2, 5 (default), 10, or 30 s | Sampling interval while the window is closed to the background or hidden in the tray |

### Closing the Window and Background Refresh Rate

**Keep running in the background when closed** decides what happens when you click the window's close button, and its description changes with the toggle:

- **On**: The window hides to the tray, and the Taskbar monitor, Desktop monitor, history recording, and rules keep running.
- **Off**: Argus exits and these features stop. The description of **Show tray icon** also notes that closing the window exits Argus.

**Refresh rate in the tray** applies once the window is hidden to the tray: after closing the window while staying in the background; after hiding the window by clicking the tray icon, clicking the Taskbar monitor, or pressing the shortcut; and when starting in the tray on signing in to Windows. When the window is minimized to the taskbar, [Refresh rate while minimized](settings/data.md#refresh-intervals) applies instead.

When **Keep running in the background when closed** is off, **Refresh rate in the tray** still applies to windows hidden in other ways, so it is not dimmed.

### Reopen From Tray

**Reopen from tray** applies only after the window was hidden to the tray—when reopened via the global shortcut, tray icon, quick panel, tray menu, or launching Argus again. Restoring from minimized or focusing an already-visible window always keeps the current page.

If an open dialog is pending, Argus keeps that page so you can finish your action. In-page filters and sort orders are also preserved.

### Thresholds

The **Thresholds** section lists every threshold-capable reading in a table shared by the Desktop monitor and Taskbar monitor; the tray icon follows the CPU utilization row, except Runner whose color always reflects memory usage (see [Tray icon](#tray-icon)). The **Now** column shows the live value colored by the active thresholds:

- **High**: Turns amber when reached; leave blank to use the default.
- **Critical**: Off by default; check and enter a value to turn red when reached.
- **Hold**: **At once** (default), 3 s, 5 s, or 10 s.

Thresholds support tenths (one decimal place), and utilization, percentages, temperatures, and battery charge evaluate at the threshold's precision. When a row's thresholds are whole numbers, readings round to whole numbers before comparison to match default integer display (so `79.6%` displays as `80%` and triggers an `80%` High threshold). When any threshold on a row has a decimal, readings evaluate to tenths (for an `80.2%` threshold, `80.3%` triggers and `80.1%` does not). Clocks, power, fan speeds, and transfer rates compare raw values.

When **Hold** is not **At once**, a reading must remain past the threshold for the full hold duration before changing color, and must drop back inside the threshold by more than 3 percentage points (3 °C for temperature, or 10% of the threshold for clocks, power, fan speeds, and transfer rates) before resetting—preventing rapid flickering near the boundary.

Default High thresholds:

| Reading | Default High threshold | Notes |
| --- | --- | --- |
| CPU utilization, GPU utilization, Memory percentage, GPU memory, Disk active time | 80% | Memory in use follows Memory percentage |
| CPU temperature, GPU temperature, Memory temperature | 80 °C | Memory temperature is listed only when provided on this PC |
| GPU hotspot temperature, VRAM temperature | 95 °C | Listed only when reported by the driver |
| Disk temperature | Drive-reported warning temperature, or 70 °C if unreported | Shows "Auto" when left blank |
| Battery charge | 20% | Evaluated on battery power only; triggers at or below threshold |
| CPU and GPU clocks | None | Configured in GHz |
| CPU power and GPU power | None | Configured in watts; when a GPU reports only % TDP, Argus converts using a known hardware power limit and skips watt comparison if no limit is known |
| GPU fan and Motherboard fan speeds | None | Configured in RPM; Motherboard fan is listed only when provided on this PC |
| Disk read & write rates | None | Configured in bytes/s; highlights whichever direction exceeds it |
| Network send & receive rates | None | Check to set; follows **Network speed unit** and highlights whichever direction exceeds it |

Unchecked thresholds keep their entered values, shown in gray in the input box, and checking them again restores them. Modified rows display a reset button at the end of the row that restores the row's defaults and clears any kept values, and **Restore all defaults** below the table clears all custom thresholds. For data backup notes before downgrading to an older version, see [Upgrading from older versions and data](settings/updates.md#upgrading-from-older-versions-and-data).

In narrow windows, thresholds, hold duration, and reset buttons wrap below each reading name (splitting onto extra lines if needed), and very long names truncate at minimum window widths.
