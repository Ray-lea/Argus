# System Tray, Monitors, and Shortcuts

This page explains how Argus behaves while running in the system tray, along with the tray icon, hover card, quick panel, Desktop monitor, Taskbar monitor, and Components page settings.

## Running in the Background

By default, closing the Argus window keeps it running in the system tray. Tray-related settings are gathered on the [Components page](#components-page) (Ctrl+7).

### Showing and Hiding the Window

Click the tray icon or press Ctrl+Alt+Esc to show or hide the window; the shortcut can be changed or disabled in [Settings](settings/shortcuts.md#global-shortcut). When the tray icon has keyboard focus, pressing Enter or Space also toggles the window. Whether Argus hides depends on how it was triggered:

- Clicking the tray icon hides the window if it is not covered by another window.
- Pressing the shortcut hides the window only if it is currently the active foreground window.
- If the window is covered, minimized, or on another virtual desktop, Argus brings it to the front.

Launching Argus again while an instance is running shows the existing window. Enabling **Start when signing in to Windows** launches Argus with `--hidden` so it starts quietly in the tray.

When [Run as administrator](settings/permissions.md#run-as-administrator) is enabled, all of these entry points share that authorization and sign-in autostart still remains hidden; this authorization is independent of the privileged service.

### Background Sampling and Memory

While hidden in the tray, UI rendering pauses while sampling, history recording, and rules continue running. Tray and minimized states each have independent refresh intervals defaulting to 5 seconds; if an interval exceeds 5 seconds, history records at that interval. See [Refresh intervals](settings/data.md#refresh-intervals).

While the Desktop monitor or Taskbar monitor is visible, sampling follows **Refresh rate** even if the main window is minimized or hidden in the tray, so readings and history update at the foreground cadence; minimized and tray refresh intervals do not apply during that time.

When the window hides or minimizes, Argus immediately releases renderer caches and shrinks decoded icons; after 10 minutes by default, it also releases chart bitmaps, remaining decoded icons, component previews, and idle tray overlays, and returns unused memory to the OS, redrawing charts when the window reopens. This delay can be adjusted or disabled in [Data and history](settings/data.md#free-memory-when-hidden).

For how tray CPU, GPU, and memory overhead is measured, see [Performance measurement](../development/performance.md).

## Tray Icon

The tray icon defaults to **App icon** and can be switched from the **Tray icon** dropdown on the Components page:

- **Trend**: Each column of dots in the Argus emblem represents one sample, lighting from bottom to top according to CPU usage. The rightmost column is newest in the accent color, shifting left on each update.
- **Share**: Lights a proportionate number of dots for current CPU usage—25 dots (4% each) at 16–24 px, or 100 dots (1% each) at 32 px.
- **Number**: Displays the CPU usage percentage as digits.
- **Runner**: Cycles a 5-frame cat silhouette at a frame interval between 25 ms and 500 ms based on CPU usage, colored by memory usage (taskbar text color below 70%, amber from 70%, red from 90%).

Trend, Share, and Number follow the CPU utilization row in [Thresholds](#thresholds): by default, the newest column, lit dots, or digits turn amber at 80% CPU and red at the Critical threshold if one is set. The emblem and digits switch between white and black to match the taskbar's light or dark theme, matching system icons.

Trend, Share, and Number update at the active refresh interval (**Refresh rate** while visible, or **Refresh interval in the tray** while hidden). Runner animates independently of sampling, updating its pace and color from the latest reading; when no reading is available, it runs at minimum speed in the taskbar text color, and switching styles stops the animation loop.

When a new version is ready, an accent dot appears on the icon: right of the emblem's title bar for Trend, replacing the top-right dot for Share, at top-right for Number and Runner, and at bottom-right for App icon.

The tray icon uses a stable identifier per executable path so Windows remembers whether it belongs on the taskbar or in the overflow area.

## Hover Card and Quick Panel

While the hover card or quick panel is open, sampling switches to the foreground **Refresh rate** so readings and curves stay live, returning to the tray interval once closed. Both follow the app theme and fade in and out when **Window transition animations** and Windows animation effects are enabled.

### Hover Card

Resting the pointer over the tray icon opens the hover card (waiting 0.4 s after Windows registers hover so passing over the icon does not trigger it). It shows live CPU, memory, and GPU usage, network receive/send rates, and click / right-click hints.

Turning off **Hover card** falls back to the standard system tooltip showing CPU and memory usage.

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
- **Memory**: Percentage (default), In use (GB).
- **GPU**: Utilization (default), Temperature, Memory (VRAM %), Clock, Power, Fan.
- **Disk**: Read & write (default), Active time, Temperature.
- **Network**: Receive & send (default).
- **Model**: Inference speed.
- **Other**: Charge level (Battery), Up time.

When multiple GPUs, disks, or network adapters are detected, each device appears on its own row so you can pick readings per device:

- Disks show drive letters (or "Disk N" when unmounted), model, and capacity; network adapters show connection name and adapter model; GPUs show name and dedicated VRAM.
- The first row under Disk and Network is **Smart disk display** and **All network adapters**: rates are totals, while disk active time and temperature use the highest disk. With only one disk or network adapter, only this row appears.
- The first GPU row is the default GPU (the one with the most dedicated VRAM), used by unspecified GPU readings.
- Chosen devices are remembered by model and name across restarts and reconnects. Disconnected devices display a dash and keep a "Not connected" row in the table so you can deselect them.
- Per-device readings prefix the device name on the Desktop monitor (such as "C: Temperature" or "UHD Graphics 770 Utilization") and use the device name as the rate heading; on the Taskbar monitor, they use drive letter, connection name, or GPU1 / GPU2.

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

Percentages, temperatures, and battery charge include progress bars (rings in Gauges, mini vertical bars in Strip), while clocks, power, fan speed, and up time display numbers only. Unavailable readings show a dash.

Values and bars turn amber at the High threshold and red at the Critical threshold; see [Thresholds](#thresholds). By default, no Critical threshold is set, and amber triggers on:

- Percentages and CPU/GPU temperatures reaching 80% (80 °C).
- Disk temperature reaching the drive's reported warning temperature, or 70 °C if unreported.
- Battery on battery power at or below 20%.

Disk and network display read/write and receive (↓) / send (↑) rates, following the **Network rate unit** setting.

**Inference speed** reads how many tokens a second the local model servers generate. Servers started by LM Studio, llama.cpp, vLLM and Ollama are found by the ports they listen on, and the reading goes back to a dash once they stop or unload the model. A server that lists its tasks (`/slots` on llama.cpp) is shown live from the tokens each task counts as it generates them — llama.cpp's `/metrics` counters are often written only when a task ends, so the tasks take precedence; while a model is still reading its prompt, the tokens a second it processes the prompt at is shown instead. Without a task list, the token counters at `/metrics` are read (llama.cpp needs `--metrics`), measured against the generation time the server keeps where it keeps one, so even an answer shorter than a moment shows the speed it ran at. The number stands for about a second and a half after a task and then falls back to 0; with neither source, LM Studio's server log is read and the last request's average is shown until two minutes pass without a new one.

Default metric sources:

- Unspecified GPU readings use the GPU with the largest dedicated VRAM, falling back to "% TDP" when measured watts are unavailable.
- Disk active time uses the busiest disk; disk temperature uses the hottest disk.
- CPU power prefers package power and falls back to core power.

### Window Position and Controls

When first enabled, the Desktop monitor appears at the top-right corner of the primary display's work area. Drag anywhere on the window to move it (clamped inside the current display's work area); the position is remembered and resets to the primary display's top-right if that display disconnects.

When layout, style, or readings change, the window resizes while anchoring its right edge if positioned on the right half of the display (or its left edge otherwise), staying within the work area.

Clicking does not steal focus from the active window. Double-click to open Argus, or right-click to open its menu: **Open Argus**, **Layout** (List panel, Curves panel, Gauges panel, or Strip), **Always on top**, **Lock position**, **Component settings…**, and **Turn off desktop monitor**.

Hovering briefly over a device group opens that device's [Detail card](#detail-cards) beside the window—to the right of a panel (or left if space is tight) aligned with the group top, or below a strip or wide short panel (above if space is tight) centered on the group.

Once open, moving to another group switches the card immediately (Battery and Up time have no card). You can move the pointer onto the card to interact with it; moving off both the window and card closes it after a brief delay, and pressing a mouse button on the monitor closes it immediately.

Window options:

- **Always on top**: On by default; turning it off lets other windows cover it normally.
- **Lock position**: Prevents accidental dragging.
- **Click-through**: Passes clicks and drags to windows underneath, disabling hover and detail cards; can only be turned off again on the Components page.
- **Opacity**: 100% (default), 90%, 80%, 70%, or 60% across the whole window.

The Desktop monitor follows the app theme and language.

## Taskbar Monitor

The Taskbar monitor displays selected readings directly on the Windows taskbar. It is off by default and enabled on the [Components page](#components-page), defaulting to CPU, Memory, and Network with the same selectable metrics as the Desktop monitor.

Text color adapts to the taskbar's light or dark theme just like the tray icon. Values turn amber at High and red at Critical using the shared [Thresholds](#thresholds) (curves change color too, while labels and capsule device dots keep their device colors). Text scales with taskbar height, filling most of the height on Windows 11.

### Taskbar Styles

Under **Style** on the Components page, four cards preview your first two chosen readings as they will appear on the taskbar (wrapping into two rows in narrow windows):

- **Labels** (default): Device-colored name on the left and value on the right, arranged in two rows by default (or one row). Single-value readings pair into two-row columns while disk and network rates each occupy a column; in one-row mode, readings line up horizontally. A taskbar too short for two rows always uses one row.
- **Curves**: A tinted mini-tile per item with name and value above a 40-sample sparkline in the device color (CPU cyan, Memory purple, GPU pink, Disk amber, Network green), shifting to amber or red on threshold alerts.
- **Capsules**: Rounded pills in a single row showing a device-colored dot, name, and value; disk and network pair both rates in one capsule behind device-colored arrows.
- **Large figures**: One column per item with a small device-colored label above a large left-aligned figure and smaller dimmed unit; disk and network stack their two rates in two rows.

In Curves style, percentages and temperatures scale to 100; rates scale to the window peak (at least 1 MB/s so idle stays near the bottom); clocks, power, and fan speed scale between their window min and max so changes stand out.

Curves, Capsules, and Large figures require two-row height and fall back to Labels on a low taskbar.

Labels, Capsules, and Large figures reserve space per reading based on the widest value seen in the last minute—widening immediately when needed and shrinking only after a full minute—so items stay compact without jitter. Curves uses fixed maximum widths so tiles never shift.

Appearance options under **Taskbar monitor** apply immediately and update the style previews:

- **Rows**: **Two rows** (default) or **One row**, applying to Labels on a horizontal taskbar (low taskbars always use one row).
- **Value color**: **Plain** (default) or **Colored**, applying to Labels. Plain matches taskbar text while Colored uses device colors; High/Critical values still turn amber/red and label colors stay unchanged.
- **Text size**: **Small**, **Medium** (default), or **Large** (0.85×, 1.0×, or 1.1× on top of taskbar height scaling), across all four styles and vertical taskbars.
- **Font**: Defaults to Segoe UI Variable and can be set to any installed font independently of the [Interface font](settings/appearance.md#interface-font-and-monospaced-font), across all four styles; see [Taskbar monitor font](#taskbar-monitor-font).
- **Opacity**: 100% (default), 90%, 80%, 70%, or 60% for text, tiles, and capsules; the window draws no solid backdrop so the taskbar always shows through, and hover highlights stay crisp.

### Taskbar Monitor Font

Click the font name on the **Font** card to open the font picker, which shares the list, search, and keyboard controls of the [Interface font](settings/appearance.md#interface-font-and-monospaced-font) dialog. The right side previews the first two Taskbar monitor readings using your current style, text size, value color, and opacity, and warns if the font lacks characters for the current language or has proportional digits that cause jitter. Selecting **Default** at the top or clicking **Restore default** on the card resets to Segoe UI Variable.

Numbers render with tabular digits, and missing glyphs fall back to system fonts for the current display language. Changing the font recalculates reserved widths for all readings.

If a saved font is missing (uninstalled or synced from another PC), is a symbol font, or lacks Latin letters, the Taskbar monitor falls back to the default font and explains why in red on the card while keeping your saved setting so it resumes automatically once the font is installed and Argus restarts. Fonts are stored by English family name so switching display language does not affect them.

### Number Format

**Number format** on the Components page controls how percentages, temperatures, and rates are formatted across all four Taskbar monitor styles without affecting the Desktop monitor, hover card, tray icon, or clocks/power/fan/memory-in-use/up-time formatting. Three preview cards (rendered as two-row Labels with your current text size, value color, and opacity) switch presets on click:

- **Standard** (default): Matches the Desktop monitor, e.g., `74%`, `1.3 MB/s`, `86 KB/s`.
- **Compact**: Drops `B` and `/s` on rates to keep only the unit's first letter (starting at `K`), drops decimals at 10 and above, and promotes to the next unit at 1000, e.g., `1.3M`, `12M`, `86K`. Percentages and temperatures stay unchanged.
- **Steady**: Shows the average of the latest 3 samples using Standard formatting.

Click **Show options** to customize individual controls; any combination differing from the three presets selects **Custom** and summarizes non-default options:

- **Rate style**: Standard (default) or Brief (same as Compact).
- **Smallest rate unit**: **Auto** (default) or `MB/s` (`MiB/s` under IEC units), forcing rates below 1 MB/s to show in MB/s (e.g., `0.1 MB/s`), or at least `Mbps` when using [bits per second](metrics.md#network-rate-units).
- **Decimals**: **Auto** (default), **0**, or **1**, applying to percentages, temperatures, and rates. Auto matches the Desktop monitor (whole numbers for percentages, temperatures, and KB/s; 1 decimal for MB/s and bit rates; 2 decimals for GB/s; under Brief rates, 1 decimal below 10, 0 decimals at 10+, and 0 decimals for `K` byte rates).
- **Percent sign**: **Show** (default) or **Hide** (numbers only).
- **Smoothing**: **Off** (default), **Average of 2**, or **Average of 3**. Smoothing affects displayed digits only—threshold colors still evaluate the latest raw sample, and curves, history, and other components keep raw values.

### Reading Labels

Readings are labeled by device name such as `CPU`, `GPU1`, or `C:`. When consecutive readings belong to the same CPU or GPU, the first uses the device name and subsequent ones use the parameter name—for example, `CPU 74%` followed by `Temp 75 °C` and `Power 88 W`.

Curves, Capsules, and Large figures distinguish devices by color so parameter names always apply. Labels also uses device colors (except Up time, which uses muted text because it belongs to no device), and uses parameter names only when placed directly beneath (or in one-row mode, immediately right of) another reading from the same device.

Under **Readings shown** on the Components page, hovering over a selected Taskbar monitor reading reveals `⋯`. Click `⋯` to set a custom taskbar name up to 12 characters with a live taskbar-colored preview; press Enter or click outside to save, or Esc to cancel. Clearing the box or clicking **Restore default name** restores the localized default name. Renamed readings display their custom name in quotes on the Components page.

Custom names replace both device and parameter names across all four styles; disk and network rates keep their direction markers after the custom name (e.g., `Net↓`, `Net↑`). Custom names apply only to the Taskbar monitor and persist even if the reading is temporarily unchecked.

Disk rates default to Read on top and Write below, and network rates default to Receive (↓) on top and Send (↑) below. Hovering over a selected disk or network rate shows `⇅` before `⋯`: click to swap their top/bottom (or left/right in one-row mode) order. Swapped items keep `⇅` highlighted in the accent color; click again to restore. Swap state is saved per reading (independently per specific disk or adapter) and applies across all four styles, previews, rename preview, and the `+N` card, without affecting the Desktop monitor, detail cards, or tray icon.

### Vertical Taskbar

When the taskbar is docked on the left or right edge of the screen, readings stack vertically with each label above its value across all four styles:

- Labels stacks device-colored names over values.
- Large figures enlarges values, shrinking digits by up to 20% first if value + unit is too wide.
- Curves and Capsules span the full taskbar width, with Capsule dots placed before the name.

Disk and network rates stack beneath their device-colored arrows. If a value plus unit does not fit horizontally, the unit moves beside the label (e.g., `↓ MB/s` over `12.4`), or onto its own line below the value if needed—decided from maximum possible width so row height never jumps.

Text scales with taskbar width. Because vertical taskbars have limited free space, typically only the first few readings fit; see [Position](#position).

### Display

By default, the Taskbar monitor appears on the primary display's taskbar. On multi-monitor setups, switch to another display under **Display** on the Components page or from the taskbar monitor's right-click panel. Displays are remembered by hardware identity across restarts and same-port reconnects, while **Main display** always follows Windows' primary display setting.

If the chosen display disconnects or has no taskbar (when Windows' **Show my taskbar on all displays** is off), the monitor temporarily falls back to the main display and moves back within ~2 seconds once the chosen taskbar returns. The same applies when switching projection modes (Win+P): returning to Extend restores the monitor to your chosen display automatically.

Secondary taskbars have no notification area, so readings appear beside the clock at the right end.

### Position

By default, the Taskbar monitor sits **Next to tray**. On Windows 11 with centered taskbar buttons, you can switch to **Left side** (top on a vertical taskbar); when the Widgets button is visible, the monitor yields space to it (unless Widgets is disabled via Group Policy).

On the native Windows 11 taskbar, readings avoid overlapping the Start button and centered taskbar icons:

- Both positions compute available room relative to the Start button, taking symmetry of centered icons into account.
- If readings exceed available room, only the first items that fit are shown in order, with the overflow counted as `+N`; if not even one reading fits on the chosen side, it falls back to the other side.
- As windows open and close, the visible count adjusts automatically.

When taskbar buttons are left-aligned (or top-aligned vertically), readings sit next to the tray after the Start button and may overlap part of the taskbar button strip.

On Windows 10 or StartAllBack enhanced classic taskbars, the monitor uses the space yielded by the task button area, hides temporarily if not even one item fits, shifts as the tray grows or shrinks, and returns its space when turned off or when Argus exits.

Whenever space is tight, only complete readings are shown (both disk rates or both network rates show or hide together), followed by `+N` (below on vertical taskbars) for hidden readings, omitting `+N` too if it cannot fit. Hidden readings remain accessible from the card and panel; see [Clicking and panel](#clicking-and-panel).

If Windows Explorer restarts, the monitor reattaches automatically; moving the taskbar to another screen edge adapts the layout automatically.

### Clicking and Panel

Click the Taskbar monitor to show or hide the Argus window, just like clicking the tray icon. Hovering highlights the hovered reading (each row in two-row Labels, both rates together for disk/network, or the whole tile/capsule/`+N`; Battery and Up time have no card and do not highlight) and after a short pause opens that device's [Detail card](#detail-cards) above it. Hovering `+N` lists all hidden readings by full name in the taskbar's number format, capped to the display work area with scrolling if needed.

Adjacent readings belonging to the same device share one highlight block and open one combined card above the block (for example, adjacent CPU utilization, temperature, and power merge into a single highlight, and adjacent Capsules or Curves tiles brighten together).

Once a card is open, moving within the same block keeps the card steady; moving to another block glides the card over and cross-fades its contents (switching immediately when **Window transition animations** or Windows animation effects are off). You can move the pointer onto the card to interact; leaving both monitor and card closes it shortly, and clicking the monitor closes it immediately.

Right-clicking opens the Taskbar monitor panel above the monitor (beside it on vertical taskbars):

- **Style**: Four live preview cards of your first two readings; click to switch.
- **Display**: Lists Main display and all connected displays on multi-monitor setups; clicking moves the monitor and closes the panel.
- **Readings shown**: Rows for CPU, Memory, GPU, Disk, Network, and Other in Taskbar monitor order. Active readings highlight in their device color; readings hidden for lack of space show a dashed outline labeled "Not shown" with a count above the list.

Drag category names or readings inside the panel to reorder them just like on the Components page. Multiple GPUs or disks switch via tabs (a dot marks tabs with selected readings, and hovering shows the model); network adapters appear individually.

The bottom of the panel provides **Component settings…** and **Turn off taskbar monitor**. Switching styles or toggling readings keeps the panel open and saves immediately; click outside, press Esc, or right-click the monitor again to close.

### Detail Cards

Detail cards appear when hovering a reading on the Taskbar monitor or a device group on the [Desktop monitor](#window-position-and-controls), updating live with each sample:

- **Device**: Name and model ("All network adapters" when unspecified, busiest disk when unspecified, or "Not connected" with blank values for a disconnected specific adapter).
- **Primary reading**: Utilization for CPU/GPU, percentage for Memory, active time for Disk, receive/send rates for Network, beside a 60-sample curve.
- **Three stats**: Temperature, Clock, Power for CPU; In use, Available, Committed for Memory; Temperature, Memory, Power for GPU; Read, Write, Temperature for Disk; Connection, Type, Link speed for Network.
- **Busiest**: Top 5 apps summed across all their processes (with process count after each name) plus a combined row for remaining processes. GPU cards count only that GPU's engines and label each app's busiest engine. Disk and network app rates are totals across all disks or adapters (noted when viewing a specific device); when per-process disk requires the privileged service or per-process network is unavailable, the card explains why.

Click an app to locate it on the Processes page. Hovering reveals `⋯`; click `⋯` or right-click to **Go to process**, **Open file location**, or end the process (**End all N processes** for multi-process apps, confirmed in the main window).

Footer links **Open in Performance** (hidden for disconnected adapters) and **View history** jump to those pages. Hiding the Taskbar or Desktop monitor closes any open card.

## Components Page

The Components page centralizes settings for the System tray, Desktop monitor, Taskbar monitor, and Thresholds, plus a preview of the planned Crow's nest component. Its left sidebar lists five sections—System tray, Desktop monitor, Taskbar monitor, Thresholds, and More components—behaving like [Settings](settings.md): highlighting follows scroll, clicking jumps directly, content caps at 960 px wide, and the sidebar hides in narrow windows.

Opening Components from **Tray settings** in the quick panel or **Component settings…** in the Desktop or Taskbar monitor jumps straight to the matching section. The **Tray and components** card under **Settings → Startup and tray** also links here.

Settings in the System tray section:

| Setting | Options | Effect |
| --- | --- | --- |
| Tray icon | App icon (default), Trend, Share, Number, Runner | Visual style of the tray icon; see [Tray icon](#tray-icon) |
| Hover card | On (default), Off | Toggle rich hover card vs. system tooltip; see [Hover card and quick panel](#hover-card-and-quick-panel) |
| Right-clicking the tray icon | Quick panel (default), Menu | Action when right-clicking the tray icon |
| Keep in the system tray when closed | On (default), Off | When off, closing the window exits Argus |
| Reopen from tray | Keep current page (default), Open default page | Which page appears when reopening from the tray |
| Refresh interval in the tray | Every 0.5, 1, 2, 5 (default), 10, or 30 s | Sampling interval while hidden in the tray |

When **Keep in the system tray when closed** is on, Argus samples at **Refresh interval in the tray** while hidden, keeping history and rules active.

### Reopen From Tray

**Reopen from tray** applies only after the window was hidden to the tray—when reopened via the global shortcut, tray icon, quick panel, tray menu, or launching Argus again. Restoring from minimized or focusing an already-visible window always keeps the current page.

If an open dialog is pending, Argus keeps that page so you can finish your action. In-page filters and sort orders are also preserved.

### Refresh Interval in the Tray

**Refresh interval in the tray** governs sampling while hidden in the tray, including after sign-in autostart before the window is opened, and drives tray icon and tooltip updates. Longer intervals reduce background overhead, though rules apply to newly started apps up to one interval later, and intervals longer than 5 seconds make history frames sparser.

While the Desktop monitor or Taskbar monitor is visible, sampling uses **Refresh rate** instead. When either monitor is active and this interval differs from **Refresh rate**, the dropdown dims (still editable to take effect once monitors close) and a note underneath names the active monitor and actual sampling rate.

### Thresholds

The **Thresholds** section lists every threshold-capable reading in a table shared by the Desktop monitor, Taskbar monitor, and tray icon. The **Now** column shows the live value colored by the active thresholds:

- **High**: Turns amber when reached; leave blank to use the default.
- **Critical**: Off by default; check and enter a value to turn red when reached.
- **Hold**: **At once** (default), 3 s, 5 s, or 10 s.

Thresholds support tenths (one decimal place), and percentages, temperatures, and battery charge evaluate at the threshold's precision. When a row's thresholds are whole numbers, readings round to whole numbers before comparison to match default integer display (so `79.6%` displays as `80%` and triggers an `80%` High threshold). When any threshold on a row has a decimal, readings evaluate to tenths (for an `80.2%` threshold, `80.3%` triggers and `80.1%` does not). Network rates compare raw values.

When **Hold** is not **At once**, a reading must remain past the threshold for the full hold duration before changing color, and must drop back inside the threshold by more than 3 percentage points (3 °C for temperature, or 10% of the threshold for network rates) before resetting—preventing rapid flickering near the boundary.

Default High thresholds:

| Reading | Default High threshold | Notes |
| --- | --- | --- |
| CPU utilization, GPU utilization, Memory percentage, GPU memory, Disk active time | 80% | Memory in use follows Memory percentage |
| CPU temperature, GPU temperature | 80 °C | Standard fixed threshold |
| Disk temperature | Drive-reported warning temperature, or 70 °C if unreported | Shows "Auto" when left blank |
| Battery charge | 20% | Evaluated on battery power only; triggers at or below threshold |
| Network send & receive | None | Check to set; follows **Network rate unit** and highlights whichever direction exceeds it |

Modified rows display a reset button at the end of the row to restore defaults, and **Restore all defaults** below the table resets every row.

In narrow windows, thresholds, hold duration, and reset buttons wrap below each reading name (splitting onto extra lines if needed), and very long names truncate at minimum window widths.
