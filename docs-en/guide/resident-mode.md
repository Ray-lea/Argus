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

The tray defaults to the static **App icon**. In the welcome guide or **Components → System tray**, use **Metric to show** below **Tray icon** to select CPU (default), memory, GPU, GPU memory, disk active time, or NPU. NPU appears when detected and uses the busiest device. GPU and GPU memory use the card with the largest dedicated memory. Disk active time uses the busiest disk.

Dynamic styles show the selected metric in real time. Switching metrics starts with the latest sample of the new metric.

- **Trend** lights a column of dots from bottom to top for each percentage sample. The newest column uses the accent color at the right and shifts left on the next update.
- **Share** lights a proportionate number of dots. At 16–24 px each of 25 dots represents 4%. At 32 px each of 100 dots represents 1%.
- **Number** displays the current percentage.
- **Runner** loops a five-frame cat silhouette. Higher values speed up the animation, with 25–500 ms between frames. Memory usage controls its color. Below 70% it matches taskbar text, at 70% it turns amber, and at 90% it turns red.

Trend, Share, and Number follow the selected metric's [thresholds](#thresholds). By default the newest column, lit dots, and digits turn amber at 80%. A configured Critical threshold turns them red. The emblem and digits switch between white and black with the taskbar theme, like system icons.

Trend, Share, and Number follow **Refresh rate** while visible and **Refresh rate in the tray** while hidden. Runner animates independently of sampling. A missing selected metric gives minimum speed, and missing memory usage gives the taskbar text color. Switching styles stops the animation.

When a new version is ready, an accent dot appears on the icon: right of the emblem's title bar for Trend, replacing the top-right dot for Share, at top-right for Number and Runner, and at bottom-right for App icon.

The tray icon uses a stable identifier per executable path so Windows remembers whether it belongs on the taskbar or in the overflow area.

## Hiding the Tray Icon

Turn off **Show tray icon** on the Components page to hide the tray icon while Argus keeps running as usual, with sampling, history recording, and rules unaffected. Whether Argus stays in the background after the window closes is still decided by **Keep running in the background when closed**: when that option is off, closing the window exits Argus, and the description of **Show tray icon** notes this. While hidden:

- Unavailable: Clicking the icon to toggle the window, the hover card (if enabled), the quick panel or tray menu, and Windows notifications for new versions (if enabled).
- Still opens the window: The [global shortcut](settings/shortcuts.md#global-shortcut) (when enabled and registered), clicking the [Taskbar monitor](#taskbar-monitor), double-clicking the [Desktop monitor](#desktop-monitor), or launching Argus again.

When at least one of the global shortcut, Taskbar monitor, or Desktop monitor is available, the icon hides immediately with a confirmation toast in the bottom-right corner. When all three are off, closing the window leaves relaunching Argus as the only way to reopen it: Argus asks for confirmation before hiding and shows an amber note on the Components page afterward.

While the icon is hidden, icon-dependent settings in the System tray section (**Tray icon**, **Metric to show**, **Hover card**, **Hover card hints**, **Right-clicking the tray icon**) collapse and expand again once shown. New versions are announced inside the window when opened instead; see [Updates](settings/updates.md).

Turning **Show tray icon** back on takes effect immediately without confirmation using the current style and live reading; notifications skipped while hidden are not replayed.

## Hover Card and Quick Panel

While the hover card or quick panel is open, sampling switches to the foreground **Refresh rate** so readings and curves stay live, returning to the tray interval once closed. Both follow the app theme and fade in and out when **Window transitions** and Windows animation effects are enabled.

### Hover Card

Resting the pointer over the tray icon opens the hover card (waiting 0.4 s after Windows registers hover so passing over the icon does not trigger it). It shows live CPU, memory, GPU, and available NPU usage, network receive/send rates, and click / right-click hints.

Turning off **Hover card hints** hides the click and right-click hints at the bottom of the card while keeping its readings; it is on by default. Turning off **Hover card** falls back to the standard system tooltip showing CPU and memory usage.

### Quick Panel

Right-clicking the tray icon (or pressing the Menu key while it has focus) opens the quick panel by default above the taskbar next to the tray icon:

- Version number at the top; when an update is ready, an **Update** button opens the update dialog.
- Live CPU, memory, GPU, network, and available NPU readings each include a curve for the last 60 samples. Click a card to open the corresponding device on Performance.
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

The Desktop monitor shows selected readings in a compact window on the desktop. It is off by default and enabled on the [Components page](#components-page). Choose readings and appearance in the [monitor editor](#monitor-editor).

<picture>
<source media="(prefers-color-scheme: dark)" srcset="../../docs/images/guide/desktop-monitor-en-dark.png">
<img src="../../docs/images/guide/desktop-monitor-en-light.png" alt="Desktop monitor in List layout: CPU, Memory, and GPU each show a utilization bar and percentage, Disk shows read and write rates, and Network shows receive and send rates">
</picture>

### Readings Shown

**Readings shown** in the editor lists the displayed devices, one per row, with the readings available for each. Click a reading to show or hide it. A check mark means it is shown. **Add a device** lists devices still available to add with a click. **Presets** replaces everything shown with a set of readings, as described under [Presets](#presets). The default order and the available readings are as follows.

- **CPU**: Utilization (default), Temperature, Clock, Power.
- **Memory**: Percentage (default), In use (GB), Temperature.
- **GPU**: Utilization (default), Temperature, Hotspot, VRAM temperature, Memory (VRAM %), Clock, Power, Fan.
- **NPU** shows utilization. Once detected, each NPU can be selected under **Add a device**.
- **Disk**: Read & write (default), Active time, Temperature.
- **Network**: Receive & send (default).
- **Motherboard**: Fan.
- **Other**: Charge level (Battery), Battery power, Up time.

Hotspot, VRAM temperature, Memory temperature, and Motherboard fan appear only when provided on this PC, while already-selected items stay visible. Memory temperature and Motherboard fan require [Kernel sensors](settings/kernel-sensors.md). When a GPU is powered down and reports no telemetry, its Hotspot and VRAM temperature options remain selectable.

GPUs, NPUs, disks, and network adapters each have separate entries. Motherboard fans share a single entry with a reading for each fan.

- Disks show drive letters or “Disk N”, network adapters use connection names, and GPUs use device names. Hover for model, disk capacity, or dedicated GPU memory.
- **Smart disk display** and **All network adapters** show total disk or network rates. Disk activity and temperature use the highest values. With one disk or adapter, the aggregate is the only entry shown by default.
- **All motherboard fans** uses the fastest fan. Individual fans follow hardware channel numbers on **Performance**. Stopped fans have no reading.
- The first GPU has the largest dedicated memory and supplies readings without a specified GPU.
- NPUs follow **Performance** numbering and show the model to distinguish devices. Idle shows 0% and missing data shows “—”.
- Argus remembers selected devices by model and name across restarts and reconnections. Disconnected readings show a dash and the device stays listed as “Not connected” for removal. An individually selected disk stays separate from **Smart disk display** even when it is the only disk left.
- Per-device readings prefix the device name on the Desktop monitor (such as "C: Temperature" or "UHD Graphics 770 Utilization") and use the device name as the rate heading; on the Taskbar monitor, they use drive letter, connection name, or GPU index. Multi-GPU numbering matches the **Performance** page, starting at `GPU0`.

### Order and groups

The monitors show readings in groups. Readings in a group stand together, with a gap between groups. By default, each device is one group. Each monitor has its own order and groups.

Drag in the editor's preview or on the **Order and groups** page. The reading or group follows the pointer as it looks on the monitor, the rest makes room at once, and the preview shows the monitor as it would be. Releasing saves the change, and Esc cancels it.

- **Drag a group** by its tag, its three-dot handle, or its empty part to place it before or after another group. For instance, move drive D before drive C or put Network between two disks. Groups of the taskbar monitor can be dragged left and right along the row of tags without moving onto the readings. Past either end, the group becomes the first or the last.
- **Drag one reading** beside another to add it to that group, which can mix devices. Drop it between two groups to give it a group of its own.
- **Drag away from the monitor** and release to remove. On the taskbar monitor and the strip, drag up or down. The preview says what changed, and **Undo** there takes it back.
- **Drag in a reading that is not shown** from **Readings shown** on the **Common settings** page or from the list at the bottom of the **Order and groups** page. A click adds it to the group of its device.

Disk read and write rates and network receive and send rates can be separated, so that each has its own place or group. The card of a reading or group also offers **Give it its own group**, **Split up**, and **Join the previous group** under **More**.

**By device** and **By use** at the top right of **Order and groups** rearrange all readings. **By use** groups utilization and percentages, temperatures, rates, and so on.

On the desktop monitor, the first reading of each group is the large value, or the curve in Curves style. Moving Power before Utilization makes power the main CPU reading. In a group that mixes devices, each reading names its device and the group name lists the devices. You can also name the group yourself.

### Layout and Styles

When the readings of one device form a group, the group name appears once. The other readings use their editor names, such as Temperature, Clock, Power, or In use.

Choose the layout to the right of **Style** in the editor.

- **Panel** (default) arranges groups in one of five styles: Tiles, Matrix, List, Curves, or Gauges.
- **Strip** arranges all readings in one row along a screen edge and wraps between groups when wider than the work area. Choose Tiles, Matrix, or Classic. Classic separates groups with vertical lines.

Choose a style under **Style** to update the preview.

- **Tiles** gives each group a tile with a one-minute background curve or bars below the values. The number of tiles per row depends on width. See [Tiles and matrix](#tiles-and-matrix).
- **Matrix** gives each group one row of text without graphics. Single readings and paired rates align in their own columns, and the readings after them align right, column by column. Up time has a separate row.

- **List** (default): Each group's first row shows the group name, progress bar, and value. Additional bounded readings (percentages, temperatures, memory in use) each get an aligned progress bar row, while unbounded readings (clocks, power, and so on) arrange below in three columns.
- **Curves**: Group name and value on the left, with a 1-minute curve for the group's first reading filling the full group height on the right (0 at bottom, max at top; dual lines for disk and network).
- **Gauges**: Two-column tiles per group; bounded lead readings render as a ring gauge beside the name and value with extra readings below, and a lone tile on the last row spans full width.

In Tiles, List, and Curves, **Group look** on the **Shape** page chooses how groups are set apart. The choices are **Cards** (default), **Color strips**, **Dividers**, and **None**. With **Cards**, **Rounded corners** ranges from 0 to 16 px and defaults to 6 px.

Disk read and write rates and network receive and send rates each have a fixed position and their own unit. The list reserves space for the device name in the current language and shortens long names with an ellipsis. Tiles with bars use the available width to place pairs side by side or vertically. Rate and unit changes preserve that arrangement.

### Tiles and matrix

Tiles and Matrix can be set group by group. Click a group or one of its readings in the editor's preview, or click a group name or reading on **Order and groups**. A card opens beside it with these settings.

- **Name** accepts up to 12 characters for the group and each reading. Changes appear immediately on the desktop monitor only. Clear a name to show none. Click **Restore default** to the right of the name for the default one.
- **Swap the two readings** (⇅) changes the order of read and write or receive and send.
- **Arrangement** (Tiles panel): **One leads** shows the first reading as a large value and the rest smaller. **Side by side** shows all readings at the same size in columns. **One per line** gives each reading a line with its name before the value. The default is **Side by side** for groups that mix devices and **One leads** otherwise.
- **Graph** (Tiles) selects a curve, side curve, bar, ring, or no graphic for the group.
- **Alignment** (Tiles panel) aligns the values of the group left, center, or right.
- **Width** (Tiles panel) offers **Standard** or **Double**. A double tile spans two columns. Wider tiles show additional readings in labeled columns.

**Graph** on the **Shape** page (Tiles) applies to every group. Changing it also replaces what was chosen for single groups and readings.

- **Curve** (default) fills each tile from zero at the bottom to the upper limit at the top. Disk and network use two lines with read and receive more prominent.
- **Side curve** draws the curve beside the values, in the panel.
- **Bar** places bars below values with the same limit as curves.
- **Ring** draws a ring beside the values, filled up to the same limit, in the panel.
- **None** displays values only.

**Arrangement** and **Alignment** on the **Shape** page also apply to every group. **Auto** arranges groups by the defaults above. For the settings of a single reading, see [Individual settings](#individual-settings).

Tiles and Matrix omit names when the unit identifies a reading, such as `52 °C` for temperature or `3.94 GHz` for frequency. Names appear before ambiguous readings such as GPU memory or hotspot temperature, custom names, readings without a unit, and missing values. The readings after the first follow their order in the editor. By default, Tiles places the first temperature beside the group name. Another reading can take that place.

### Tile and matrix width

The panel's **Width** determines the contents of each row.

- **Tiles** ranges from 164 to 1,000 px. The default 336 px fits two tiles. Wider panels fit more tiles per row. Each row fills the width, including the last.
- **Matrix** offers **Brief** for the first two readings per group, **Full** (default) for all readings, and **Two columns** for groups in two columns.

Drag either side of the unlocked monitor window or the handle on the right of the tile panel in the editor preview. The opposite edge stays in place. On release, the width snaps to a whole number of tiles or the closest matrix layout.

### Progress Bars and Colors

In List, Curves, and Gauges, percentages, temperatures, and battery charge include progress indicators. Gauges uses rings and Classic strips use short vertical bars. Frequency, power, fan speed, and uptime show numbers only. Missing readings show a dash. Kernel-only readings give a reason such as “Off”. See [Hints when readings are missing](settings/kernel-sensors.md#hints-when-readings-are-missing).

**Battery power** shows net charge/discharge power summed across all batteries: negative while discharging, positive while charging, and absolute value on curves. When running solely on battery, the magnitude of discharge power reflects whole-system DC power draw. If any battery lacks a power reading, the total shows a dash.

Values and bars turn amber at High and red at Critical. Adjust these under [Thresholds](#thresholds). Tiles and Matrix also mark readings over the threshold with ▲. By default, Critical is unset and the following conditions turn readings amber.

- Percentages and CPU, GPU, or Memory temperatures reaching 80% (80 °C).
- GPU hotspot or VRAM temperature reaching 95 °C.
- Disk temperature reaching the drive's reported warning temperature, or 70 °C if unreported.
- Battery on battery power at or below 20%.

Disk and network display read/write and receive (↓) / send (↑) rates, following the **Network speed unit** setting.

Default metric sources:

- Unspecified GPU readings use the GPU with the largest dedicated VRAM, falling back to "% TDP" when measured watts are unavailable.
- Disk active time uses the busiest disk, disk temperature uses the hottest disk, and memory temperature uses the hottest module.
- CPU power prefers package power and falls back to core power. Desktop and taskbar monitors round measured CPU and GPU power to whole watts. Thresholds use the unrounded reading.

### Window Position and Controls

When first enabled—or if its previous display is disconnected when enabled—the Desktop monitor appears at the top-right corner of the primary display's work area. Drag anywhere on the window to move it (clamped inside the pointer's display work area) and release to save. If its display disconnects while running, the window moves temporarily to the nearest display while preserving its saved position, returning automatically when the display reconnects (unless dragged elsewhere in the meantime).

When layout, style, or readings change, the window resizes while anchoring its right edge if positioned on the right half of the display (or its left edge otherwise), staying within the work area.

A click leaves the active window focused. Double-click to open Argus. Right-click for **Open Argus**, **Layout** (panel or strip styles), **Always on top**, **Lock position**, [**Edit desktop monitor**](#monitor-editor), and **Turn off desktop monitor**.

Hovering briefly over a device group opens that device's [Detail card](#detail-cards) beside the window—to the right of a panel (or left if space is tight) aligned with the group top, or below a strip or wide short panel (above if space is tight) centered on the group.

Once open, moving to another group switches the card immediately (Battery and Up time have no card). You can move the pointer onto the card to interact with it; moving off both the window and card closes it after a brief delay, and pressing a mouse button on the monitor closes it immediately.

### Monitor window options

The editor's **Window**, **Shape**, and **Text and color** pages provide these settings. The first three also appear on the Components card.

- **Always on top**: On by default; turning it off lets other windows cover it normally.
- **Lock position** disables dragging and edge resizing.
- **Click-through** passes clicks and drags to windows underneath. The monitor ignores pointer input and shows no detail cards. Turn it off on Components or in the editor.
- **Reading card on hover** is on by default. Turn it off to suppress [detail cards](#detail-cards) while keeping clicks, dragging, and the context menu.
- **Zoom** scales text and graphics in every style from 75% to 160%, default 100%.
- **Background opacity** ranges from 0% to 100%, default 100%. It affects only the background, tiles, and border in every style. Below 60%, text gains a thin contrasting outline for readability.
- **Opacity** affects the entire window including text and graphics. Choose 100% (default), 90%, 80%, 70%, or 60%.

Starting with `--opaque-window` disables transparency, so **Background opacity** has no effect.

The Desktop monitor follows the app theme and language.

## Taskbar Monitor

The taskbar monitor shows readings on the Windows taskbar. Turn it on from the [Components page](#components-page). It is off by default. Select readings, appearance, and position in the [monitor editor](#monitor-editor). CPU, Memory, and Network are selected initially. The same metrics are available as on the desktop monitor.

Monochrome text adapts to the taskbar's light or dark theme. Values turn amber at High and red at Critical using the shared [Thresholds](#thresholds) (curves in the Curves and Two-row curves styles change color too, while capsule dots keep their device colors). Text scales with taskbar height, filling most of the height on Windows 11.

### Taskbar Styles

Choose one of five styles under **Style** in the editor. The thumbnail of each style and the preview above show the selected readings.

- **Labels** (default): Device-colored name on the left and value on the right, arranged in two rows by default (or one row). Single-value readings pair into two-row columns, and adjacent readings of the same device start a new column, so that GPU utilization and temperature, for example, stand one above the other. Disk and network rates each occupy a column. In one-row mode, readings line up horizontally. A taskbar too short for two rows always uses one row.
- **Two-row curves**: The same two rows of names and values as Labels, with each reading that has history drawing its last 40 samples as a curve behind the text (uptime has no trend and draws no curve). Curves use the device color as in the Curves style, but at about 60% of its opacity, so the text always stands out more than the curve; disk and network draw one curve each for their two rates, above and below. On a low taskbar it shows as Labels.
- **Curves**: A tinted mini-tile per item with name and value above a 40-sample sparkline in the device color (CPU cyan, Memory purple, GPU pink, NPU blue, Disk amber, Network green), shifting to amber or red on threshold alerts.
- **Capsules**: Rounded pills in a single row showing a device-colored dot, a name, and a right-aligned value. Disk and network pair both rates in one capsule, with the device-colored arrow right next to each value.
- **Large figures**: Each column has a small device-colored label centered above a large figure and its smaller, dimmed unit. Without a name, the figure stands in the middle of the taskbar's height. Disk and network each show two rates on separate rows.

In the Curves and Two-row curves styles, percentages and temperatures scale to 100; rates scale to the window peak (at least 1 MB/s so idle stays near the bottom); clocks, power, and fan speed scale between their window min and max so changes stand out.

Two-row curves, Curves, Capsules, and Large figures require two rows of height and fall back to Labels on a short taskbar. Labels, Two-row curves, Capsules, and Large figures expand immediately to fit wider readings. They shrink once the wider readings fall outside the last 60 seconds.

Set **Rows** for Labels on the **Shape** page. [Spacing](#spacing-alignment-and-separator) works with all five styles and vertical taskbars, and keeps the text sizes of labels, values, and units. For consistently abbreviated rate units, also select **Compact** in [Number format](#number-format) on the **Text and color** page.

Values and units align together at the right edge. Horizontal **Labels** and **Two-row curves** keep all digits of long byte rates and shorten the unit to its initial, for example `1023.99G`.

### Graph and background of the taskbar monitor

A style determines how names and values are laid out. The **Shape** page can also change the graph and background that come with the style.

- **Graph**: **Curve**, **Bar**, or **None**. Labels, for example, can have curves, and Curves can show bars instead. When a short taskbar has no room for the graph, only the text is shown.
- **Background**: **Card**, **Capsule**, or **None**.

Choosing another style restores the graph and background that come with it.

Except for **Rows**, the following settings are on the **Text and color** page. They take effect immediately and update the preview.

- **Rows**: **Two rows** (default) or **One row**, applying only to Labels on a horizontal taskbar (low taskbars always use one row).
- **Label color**: **Monochrome** uses black on a light taskbar and white on a dark taskbar, **Colored** (default) colors labels by device, and **Custom** lets you pick from a palette or enter a hex code.
- **Value color**: **Monochrome** (default), **Colored**, or **Custom**; values still turn amber or red when reaching High or Critical thresholds. The Desktop monitor also lets you set a normal **Value color** independently.
- **Text size**: **Small**, **Medium** (default), or **Large** (0.85×, 1.0×, or 1.1× on top of taskbar height scaling), across all five styles and vertical taskbars.
- **Font**: Defaults to Segoe UI Variable and can be set to any installed font independently of the [Interface font](settings/appearance.md#interface-font-and-monospaced-font), across all five styles; see [Taskbar monitor font](#taskbar-monitor-font).
- **Font weight**: **Standard** uses regular (400) labels and medium (500) values; **Bold** uses bold (700) for both across all five styles, falling back to the closest weight if a font lacks it.
- **Opacity**: 100% (default), 90%, 80%, 70%, or 60% for text, tiles, and capsules; the window draws no solid backdrop so the taskbar always shows through, and hover highlights remain unchanged.

### Taskbar Monitor Font

On the editor's **Text and color** page, click the font name to the right of **Font** to unfold the installed fonts below that row. The list and search match the dialog for [Interface font](settings/appearance.md#interface-font-and-monospaced-font). Click a font to apply it and update the preview. The list flags missing characters and variable-width digits that could shift as numbers change. Click the font name again or press Esc to fold the list. The first entry, **Default**, or **Restore default** beside the font name restores Segoe UI Variable.

The font button and list use the current display language for font names. Numbers render with tabular digits, and fallback rules for missing fonts and saving by English family name match [Interface font and monospaced font](settings/appearance.md#interface-font-and-monospaced-font).

### Number Format

**Number format** on the editor's **Text and color** page controls percentages, temperatures, and rates. Each monitor has its own setting, which applies to all of its styles. The hover card and tray icon, and the formatting of clocks, power, fans, memory in use, and uptime, stay unchanged. Each choice updates the preview immediately.

- **Standard** (default): The unit determines the decimals, e.g., `74%`, `1.3 MB/s`, `86 KB/s`.
- **Compact**: Drops `B` and `/s` on rates to keep only the unit's first letter (starting at `K`), drops decimals at 10 and above, and promotes to the next unit at 1000, e.g., `1.3M`, `12M`, `86K`. Percentages and temperatures stay unchanged.
- **Steady**: Shows the average of the latest 3 samples using Standard formatting.
- **Even**: Shows rates with three significant figures, e.g., `1.30 MB/s`, `12.4 MB/s`, `860 KB/s`, so that their width changes less. Percentages and temperatures stay unchanged.

Choose **Custom** for individual options. A summary below the selected format shows differences from the standard format.

- **Rate style**: Standard (default) or Brief (same as Compact).
- **Smallest rate unit**: **Auto** (default) or `MB/s` (`MiB/s` under IEC units), forcing rates below 1 MB/s to show in MB/s (e.g., `0.1 MB/s`), or at least `Mbps` when using [bits per second](metrics.md#network-rate-units).
- **Decimals**: **Auto** (default), **0**, **1**, or **Even**. The first three apply to percentages, temperatures, and rates, and Even applies to rates only. With Auto, the unit determines the decimals (whole numbers for percentages, temperatures, and KB/s; 1 decimal for MB/s and bit rates; 2 decimals for GB/s; under Brief rates, 1 decimal below 10, 0 decimals at 10+, and 0 decimals for `K` byte rates).
- **Percent sign**: **Show** (default) or **Hide** (numbers only).
- **Smoothing**: **Off** (default), **Average of 2**, or **Average of 3**. Smoothing affects displayed digits only—threshold colors still evaluate the latest raw sample, and curves in the Curves and Two-row curves styles, history, and other components keep raw values.

### Reading Labels

Readings are labeled by device name by default, switching subsequent adjacent readings of the same CPU or GPU to parameter names (such as `CPU 74%` followed by `Temp 75 °C`).

Click a reading in the editor's preview or on **Order and groups** to name it in its card. Names accept up to 12 characters and apply immediately. Clear the name to show none. Click **Restore default** to the right of the name for the default one. The two rates of disk and network can also be named separately. Click ⇅ to swap paired disk or network rates vertically or horizontally. These changes affect the taskbar monitor only. Two-row curves uses the same positional default names as Labels and always shows two rows regardless of **Rows**.

### Vertical Taskbar

When the taskbar is docked on the left or right edge of the screen, readings stack vertically from top to bottom, adapting text size and unit placement to the taskbar width; Two-row curves shows as Curves cards on a vertical taskbar. Because vertical taskbars have limited free space, typically only the first few readings fit; see [Position](#position).

### Display

The taskbar monitor starts on the primary display. Choose another display on the editor's **Position** page or in the taskbar monitor panel. Argus remembers the device across restarts and reconnections to the same port. **Main display** always follows the Windows primary display.

If the chosen display disconnects or has no taskbar (when Windows' **Show my taskbar on all displays** is off), the monitor temporarily falls back to the main display and moves back within ~2 seconds once the chosen taskbar returns. The same applies when switching projection modes (Win+P): returning to Extend restores the monitor to your chosen display automatically.

Secondary taskbars have no notification area, so readings appear beside the clock at the right end.

### Position

Choose **Next to tray** or **Left side** (top on a vertical taskbar). The native Windows 11 taskbar with centered buttons defaults to **Left side**. Other taskbars default to **Next to tray**. Button alignment changes update the default but preserve an explicit choice.

On the native Windows 11 taskbar, **Left side** requires centered buttons. With left-aligned buttons, the monitor stays next to the tray. On primary and secondary taskbars, the monitor leaves space for a visible Widgets button unless Group Policy disables it.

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

**Offset** on the editor's **Position** page sets the gap to the tray or the left or top edge, in pixels at 100% scaling. It defaults to 0 and saves separate values for **Next to tray** and **Left side**. Use it to leave room for other widgets. Click **Adjust position** in the editor or the taskbar monitor's right-click panel. Drag along the taskbar or use arrow keys (Shift for 10 px). Press Enter to save or Esc to cancel.

### Clicking and Panel

Click the Taskbar monitor to show or hide the Argus window, just like clicking the tray icon. Resting the pointer on a reading opens that device's [Detail card](#detail-cards) (adjacent readings of the same device share one card, while VRAM readings open a separate card sorted by dedicated GPU memory; Motherboard fan, Battery, and Up time have no card); resting on `+N` lists readings hidden for lack of space. Moving the pointer away briefly or clicking the monitor closes the card.

Turn off **Reading card on hover** (on by default) on the editor's **Position** page to suppress cards for readings and “+N” and remove hover highlighting. Click and right-click actions still work.

Right-clicking opens the Taskbar monitor panel above the monitor (beside it on vertical taskbars):

- **Style**: Five live preview cards of your first two readings; click to switch.
- **Display**: Lists Main display and all connected displays on multi-monitor setups; clicking moves the monitor and closes the panel.
- **Readings shown** lists CPU, Memory, GPU, NPU, Disk, Network, Motherboard, and Other rows in taskbar order, with the same options as the editor. Selected readings use their device color. Those hidden for lack of space have a dashed outline and “Not shown” label, with a count above the list.

Drag category names to reorder categories or drag individual readings within a category. Dragging **Disk** moves all disks together in their existing order. For a single disk, open **Edit taskbar monitor → Order and groups** and drag that disk's readings or the group they are in.

Tabs switch between GPUs or disks. A dot marks tabs with selected readings. Hover for the model. Each NPU and network adapter has a separate entry.

The bottom of the panel provides [**Edit taskbar monitor**](#monitor-editor), **Adjust position**, and **Turn off taskbar monitor**. When the screen cannot fit the entire panel, the style and readings area scrolls while keeping the footer buttons visible. Switching styles or toggling readings keeps the panel open and saves immediately; click outside, press Esc, or right-click the monitor again to close.

### Detail Cards

Detail cards appear when hovering a reading on the Taskbar monitor or a device group on the [Desktop monitor](#window-position-and-controls), updating live with each sample:

- **Device**: Name and model ("All network adapters" when unspecified, busiest disk when unspecified, or "Not connected" with blank values for a disconnected specific adapter).
- The primary reading shows CPU, GPU, or NPU usage, memory percentage, disk active time, or network receive and send rates, next to the last 60 samples.
- Additional readings include CPU temperature, clock, and power, memory in use, available and committed, GPU temperature, memory and power, disk read and write speeds and temperature, and network connection, type and link speed.
- The busiest apps list groups processes as on **Apps** and gives each name a process count. It reserves six rows for the top five apps and the remaining total to avoid changes in height. GPU and NPU cards use only the selected device and show each app's busiest engine and usage. Process rates span all disks or adapters, as noted on cards for specific devices. Cards explain when disk readings need the service or per-process network data is unavailable.
- **GPU memory reading**: Cards opened from a GPU memory reading rank busiest apps by dedicated GPU memory instead, summed across all GPUs.

Click an app to locate it on the Processes page. Hovering reveals `⋯`; click `⋯` or right-click to **Go to process**, **Open file location**, or end the process (**End all N processes** for multi-process apps, confirmed in the main window, or executed immediately when [**Confirm before ending a task**](settings/appearance.md) is off).

Footer links **Open in Performance** (hidden for disconnected adapters) and **View history** jump to those pages. Hiding the Taskbar or Desktop monitor closes any open card.

Each monitor has its own **Reading card on hover** setting, on the editor's **Window** page for the desktop monitor and on **Position** for the taskbar monitor. Neither affects the other.

## Monitor editor

All settings of the desktop and taskbar monitors are changed in a separate editor window. Changes take effect and save immediately. Open it from any of these places.

- Click **Edit** on a monitor card in Components.
- Choose **Edit desktop monitor** in the desktop monitor context menu or **Edit taskbar monitor** at the bottom of the taskbar panel.
- Search Components for a setting that moved to the editor. Click **Open in editor** to go directly to its page.

Both monitors share one window. Switch between them at the left of the title bar. **Show** at the right of the title bar turns the monitor on or off. Editing remains available while it is off.

When the editor first opens, it shows four tips one after another. Do what a tip says or click **Next** for the next one. **Skip** stops showing them. Click **Tips** in the title bar to see them again.

### Preview

The preview shows current readings at actual size. The desktop panel appears on the left of the window. A strip or taskbar monitor appears above the settings. Changing settings preserves the preview's position and size. Scroll to see what extends beyond it.

The desktop monitor's preview has dark, light, and white backgrounds for checking background opacity and text contrast. They do not affect the window on the desktop.

You can change the monitor right in the preview.

- **Click a reading or group** to open its card beside it. Rename it, move it earlier or later, remove it, or give its graph, color, and other looks [individual settings](#individual-settings). Three dots at the top mark the groups of the desktop monitor. Tags above mark those of the taskbar monitor.
- **Drag a reading or group** to change the order and groups. See [Order and groups](#order-and-groups).
- **Click ＋** to add from the readings that are not shown.
- **Drag the gap between two groups** to change the space between all groups. The current width appears at the bottom left or top left of the preview. For a narrow gap, the handle appears only while the pointer is on it.
- **Drag the handle on the right of the tile panel** to change the panel's width.
- After selecting a reading or group with Tab, press an arrow key to move it, Enter to open its card, or Delete to remove it.

### Undo

**Undo** and **Redo** in the title bar (Ctrl+Z, Ctrl+Y) take back or restore the changes made in the window, one after another. Each monitor keeps its own last 60 steps. Continuous dragging or typing counts as one step. Turning the monitor on or off and the position of the desktop window are not included. Closing the editor clears the steps.

After you remove a reading or apply a preset, the preview says what changed. **Undo** there takes it back as well.

### Editor pages

The settings are divided into six pages with tabs above them. The tabs are always visible, and a click leads to any page. Each page keeps its scroll position, and switching monitors stays on the same page. Rest the pointer on a tab to see what is set there. Each page lists only what the current style supports.

| Page | Desktop monitor | Taskbar monitor |
| --- | --- | --- |
| Common settings | Style and layout, presets, readings shown, three densities, my styles | Style, presets, readings shown, three densities, my styles |
| Shape | Arrangement, graph, group look, alignment, rounded corners, width, zoom | Rows, graph, background, alignment, separator |
| Spacing | Three densities and individual gaps | Three densities and individual gaps |
| Text and color | Font, number format, value color, background opacity, opacity | Font, text size, font weight, number format, colors, opacity |
| Order and groups | Order and groups of the readings, names and individual settings of each group and reading | Same |
| Window or Position | Always on top, lock position, click-through, reading card on hover | Display, side, offset, reading card on hover |

After selecting **Custom** for a color, click its swatch to open the color picker. Choose from the palette or enter a six-digit hex value. Enter or leaving the field saves a valid value.

Press Esc to cancel a drag, or to close the open card or tip. The page stays the same. Minimizing the main window leaves the editor open. Hiding it in the tray closes the editor, which can still be opened from a monitor's menu while the main window is hidden.

### Presets

**Presets** above **Readings shown** replaces what the monitor shows with a set of readings. It lists only readings that this PC has, and devices already shown keep their order.

| Preset | Desktop monitor | Taskbar monitor |
| --- | --- | --- |
| Everyday | CPU and GPU utilization, memory percentage, network receive and send rates | Same |
| Gaming | CPU and GPU utilization and temperature, memory percentage, GPU memory percentage | Same |
| Temperatures | Temperatures of the CPU, memory, GPU, and disks | Same |
| Network | Not offered | Network receive and send rates |
| Everything | All readings of each kind of device | Not offered |

Names, colors, spacing, and other settings stay unchanged. If you change your mind, click **Undo** in the preview.

### Individual settings

The settings on the pages apply to the whole monitor. To set a group or reading apart from the rest, click it and choose in the card that opens. The tabs at the top of the card switch between the whole group and its readings. Some options are under **More**, which stays unfolded on every card once you open it.

| Setting | Applies to |
| --- | --- |
| Graph | Groups and readings of the taskbar monitor and of the Tiles style |
| Color | Readings of the taskbar monitor and of the List, Curves, Gauges, and Tiles styles of the desktop monitor |
| Show the unit | Readings with a unit |
| Background | Groups of the taskbar monitor |
| Alignment | Groups of the taskbar monitor and of the Tiles panel |
| Arrangement, Width | Groups of the Tiles panel |
| Show in the top corner | One reading other than the first, in Tiles panel groups arranged as **One leads** |

- A setting that differs from the rest is marked **Set here** beside its title. Click the mark to use the setting of the whole monitor again. Changing the graph, background, alignment, or arrangement on the **Shape** page also replaces the individual choices.
- **Color** applies to the graph of the reading and, with colored labels and values on the taskbar monitor, to its text. Choose one of six colors, the device color, or another color. Values still turn amber or red at their thresholds.
- Tiles arranged as **One leads** draw a graph for the first reading only. With **Side by side** and **One per line**, each reading can have a graph of its own.

### My styles

Once you change the looks that come with a style, **Restore default** and **Save as my style** appear at the bottom of the **Common settings** page. The latter saves the current looks so that you can switch between several. Each monitor keeps up to 12 of its own.

- **Save as my style** saves the current style with the settings on the **Shape**, **Spacing**, and **Text and color** pages, and names it automatically. Once a saved style is in use, you can change its name below, up to 24 characters.
- Each saved style shows the current readings in its own looks. Click one to use it. The readings shown, their order, groups, and names, the individual settings of groups and readings, and the monitor's position stay unchanged.
- **Restore default** discards the changes to the looks of the current style, including individual settings. The readings shown, their order, groups, and names stay unchanged.
- Click × beside the name of a style to delete it. The monitor's current looks stay unchanged.

After you use, restore, or delete a style, **Undo** in the preview takes it back.

### Spacing, alignment, and separator

**Spacing** of both monitors is set on the **Common settings** page as **Compact**, **Standard** (default), or **Loose**. It changes only the space between things and keeps text sizes.

The gap between groups can also be dragged in the preview. To set each gap by itself, switch to the **Spacing** page. While you point at an item, the preview marks where that gap is. The page lists only the gaps that the current style has.

| Setting | Where |
| --- | --- |
| Edges, Both ends | Between the edge of the desktop monitor and its content, and at both ends of the taskbar monitor |
| Between groups | Between the tiles, cards, or readings of two groups |
| Inside cards | Between the edge of a tile or card of the desktop monitor and its content |
| Between readings | Between the readings of a group |
| Name to value, Value to unit | Between the texts of the taskbar monitor |
| Between rows | Between two rows of text |

Gaps are in pixels at 100% scaling. Click the restore button beside a slider to have that gap follow the chosen density again. Choosing another density restores all gaps set individually.

The taskbar monitor's **Shape** page also provides these settings.

- **Alignment** places readings at the **Left**, **Center**, or **Right** of the width they take up. With **Auto** (default), the style decides. It applies to Labels, Two-row curves, and Large figures. The content determines the width of Curves and Capsules, which do not offer it. The Tiles panel of the desktop monitor offers **Left**, **Center**, and **Right** on the same page.
- **Separator** shows a **Line** or a **Dot** between two groups. The default is **None**.

## Components Page

Components brings together desktop and taskbar monitors, tray settings, thresholds, and a preview of the planned Crow's nest. The search box above the sidebar filters the page as text is entered. Press Ctrl+F to focus and Esc to clear. As on [Settings](settings.md), the sidebar highlights the current section while scrolling. Click Desktop monitor, Taskbar monitor, System tray, Thresholds, or More components to jump there. Content expands up to 960 px. Narrow windows hide the sidebar.

Each monitor card previews the current display on the right. The left lists its style and devices, a switch, and **Edit**. Device types appear once. Narrow cards omit trailing names and show a total count. Click **Edit** to open the [editor](#monitor-editor). An enabled desktop monitor also offers **Always on top**, **Lock position**, and **Click-through** on the card.

**Tray settings** in the quick panel and **Tray and components** under **Settings → Startup and tray** both open the tray section.

Settings in the System tray section:

| Setting | Options | Effect |
| --- | --- | --- |
| Show tray icon | On (default), Off | When off, only the icon is hidden and Argus keeps running; see [Hiding the tray icon](#hiding-the-tray-icon) |
| Tray icon | App icon (default), Trend, Share, Number, Runner | Visual style of the tray icon; see [Tray icon](#tray-icon) |
| Metric to show | CPU (default), memory, GPU, GPU memory, disk active time, NPU | Drives the percentage in Trend, Share, and Number and the speed in Runner |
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

**Reopen from tray** decides which page appears when a click on the tray icon or the taskbar monitor reopens a window hidden to the tray. It also applies when the window is reopened with the shortcut, the quick panel, or the tray menu, or by launching Argus again. Restoring from minimized or focusing an already-visible window always keeps the current page. Opening a specific page from the quick panel, detail cards, or monitor menus always shows the requested page.

If an open dialog is pending, Argus keeps that page so you can finish your action. In-page filters and sort orders are also preserved.

### Thresholds

The **Thresholds** table is shared by the desktop and taskbar monitors. The [tray icon](#tray-icon) uses the row for the selected metric. Runner always uses memory for color. **Now** shows the current reading in its threshold color. Other columns control when the color changes.

- **High**: Turns amber when reached; leave blank to use the default.
- **Critical**: Off by default; check and enter a value to turn red when reached.
- **Hold**: **At once** (default), 3 s, 5 s, or 10 s.

Thresholds support tenths (one decimal place), and utilization, percentages, temperatures, and battery charge evaluate at the threshold's precision. When a row's thresholds are whole numbers, readings round to whole numbers before comparison to match default integer display (so `79.6%` displays as `80%` and triggers an `80%` High threshold). When any threshold on a row has a decimal, readings evaluate to tenths (for an `80.2%` threshold, `80.3%` triggers and `80.1%` does not). Clocks, power, fan speeds, and transfer rates compare raw values.

When **Hold** is not **At once**, a reading must remain past the threshold for the full hold duration before changing color, and must drop back inside the threshold by more than 3 percentage points (3 °C for temperature, or 10% of the threshold for clocks, power, fan speeds, and transfer rates) before resetting—preventing rapid flickering near the boundary.

Default High thresholds:

| Reading | Default High threshold | Notes |
| --- | --- | --- |
| CPU utilization, GPU utilization, NPU utilization, Memory percentage, GPU memory, Disk active time | 80% | Memory in use follows Memory percentage |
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
