# Interface and Controls

This page introduces the Argus window layout, first-run onboarding, page navigation, common cross-page actions, keyboard and touch controls, permissions, and the About page.

## Window Layout

The Argus window has a title bar at the top, followed by the navigation bar, the current page, and the status bar at the bottom. By default, the navigation bar sits below the title bar, and can be moved to the left side of the window. The Processes page can also display a system overview band above the process list.

<picture>
<source media="(prefers-color-scheme: dark)" srcset="../../docs/images/screenshot-en-dark.png">
<img src="../../docs/images/screenshot-en-light.png" alt="Processes page: the search box sits in the center of the title bar, followed by the navigation bar, the overview band showing CPU, Memory, Disk, Network, and GPU readings and curves, the process list grouped by app, the This PC panel on the right, and the status bar at the bottom">
</picture>

### Title Bar

The title bar shows the icon and name on the left, the search box for the current page in the center (press Ctrl+F to focus), and the **Always on top** pin button next to the minimize button on the right (preserved across restarts).

### Navigation Bar

By default, the navigation bar appears as tabs below the title bar, with the page bar to the right of the tabs. When the page bar runs short of space (for example, in a narrow window), the tabs collapse to icons just like a collapsed side navigation bar, showing page names and shortcuts on hover; they expand back to text when space allows, animating smoothly between the two states.

In **Settings → Language and appearance** or during first-run onboarding, you can switch to the side navigation bar. The side navigation bar sits on the left edge of the window, with **Settings** and **About** at the bottom. By default it shows icons only, with page names and shortcuts on hover.

Drag the right edge of the side navigation bar to set its expanded width (80–320 px). Drag farther left to fade out the page names while keeping icons in place. Release to collapse the bar to icons or return to the minimum expanded width. Drag right to reopen it.

Long names end in an ellipsis. If even one character and the ellipsis cannot fit, the icon remains. Hover for the full name and shortcut.

Click ☰ at the top to collapse the bar or restore its previous width. Double-click the right edge to restore the default 184 px. With the edge focused, use the left and right arrow keys to resize, collapse, or expand. Home and End select the minimum and maximum expanded widths. Position, state, and width persist across restarts.

### Page Bar

With top navigation, the page bar sits to the right of the tabs. With side navigation, it sits at the top of the page with the page title on the left. The page bar holds the controls for the current page, followed by **Find window’s process** and **More actions**:

| Page | Page bar controls |
| --- | --- |
| Processes | View switcher (**Apps**, **Tree**, **List**, **Distribution**, icons only), the distribution view's measure picker, **Show only featured processes**, **Hide system processes**, and the **Details pane** button |
| Services | **Start**, **Stop**, and **Restart** for the selected service |
| Connections | View switcher (**Apps**, **List**, icons only) and **Hide system processes** |
| History | **Live** or **Back to latest** |

**Find window’s process** (see [Finding a window's process](processes.md#finding-a-windows-process)) and **More actions** sit at the far right of every page. **More actions** contains **Run new task** (Ctrl+N), **Find processes using a file**, [**Process rules**](settings/rules.md), **Open Windows Services** on the Services page, and **Keyboard shortcuts**.

Empty space between the tabs (or page title) and the controls can also be dragged to move the window or double-clicked to maximize it. In top navigation, if the controls still do not fit after the tabs collapse to icons, the page controls move onto a separate row below, while keeping button tooltips on hover.

### Status Bar

The status bar shows the version number on the left, followed by system readings, and the refresh controls and permission badge on the right:

- **Version number**: Development builds append the commit count after the version number, and hovering shows the full version and update channel. Click to view what is new in the current version, or right-click to copy the version number. When a new version is available, it turns into an update badge; see [Status bar version number](settings/updates.md#status-bar-version-number).
- Click **Up time** for boot time and process, thread, and handle counts. On battery power, if Windows provides an estimate, click **Battery time left** for charge level and discharge power.
- With the overview band visible on Processes, the status bar shows available memory and dedicated GPU memory usage. With the band hidden or on other pages, it shows CPU, memory and NPU usage and network rates. When an NPU is detected and space permits, click the NPU reading to list devices and open a device on Performance.
- If a window stops responding, the bar shows the affected process count. Click to locate the process or choose among multiple affected processes. A closed details pane stays closed.
- **Refresh controls**: The left side displays the current refresh status, such as "Updates every 1 s" or "Updates paused"; click to choose a refresh rate, and click again to close the menu. The button on the right pauses or resumes updates across all pages, keeping a fixed position regardless of status text length.
- **Permission badge**: **Administrator** means Argus is running elevated; **Privileged service** means Argus is running as a standard user and delegates operations requiring administrator rights to the connected privileged service; **Standard user** means neither is active. Hover for details.

Click a reading to open its details. Click again, click elsewhere, or press Esc to dismiss. Click memory to view cached memory and paged pool. Dedicated GPU memory uses the GPU with the highest dedicated capacity. Click for the model and remaining capacity.

Narrow windows prioritize uptime and unresponsive processes. Refresh controls shrink to a dot, arrow, and pause button. Click the dot or arrow for the refresh rate. The permission badge becomes an icon with a tooltip.

### Overview Band

On Processes, the overview band above the list can show CPU, Memory, the busiest Disk, Network, GPU, and NPU. Each large figure has secondary readings.

| Card | Secondary readings |
| --- | --- |
| CPU | Clock speed, temperature, and power |
| Memory | Used / total ratio |
| Disk | Active time |
| Network | Receive and send rates |
| GPU | Temperature and power of the busiest GPU |
| NPU | Model of the busiest NPU, when detected |

Missing readings are omitted. In narrower cards, the numbers and secondary readings scale down automatically. When the Memory card cannot fit `/ total`, the unit shows only `GB`, while total capacity remains in the upper-right scale label. Each curve fills its card and fades out beneath the text. A thin top rule marks the upper scale limit, labeled in the top-right corner: 100% for utilization, total capacity for memory, and the current scale tier for disk and network.

Hover over CPU temperature and power to see their sources. GPU power prefers watts and falls back to "% TDP" when only relative readings are available. Click any card to jump to the corresponding device on the **Performance** page.

Drag the band's bottom edge to resize its cards (56–128 px). Double-click it to restore 128 px, or the tallest height that fits in a short window. As the cards shrink, secondary readings fade out, leaving the resource name, primary value, and curve. Drag below 28 px and release to hide the band. Drag down from the top of the process table to bring it back.

**Settings → Language and appearance → Process overview band** offers **Automatic** (default), **Always show**, and **Hidden**. Dragging the band closed selects **Hidden**. Dragging it back selects **Always show**. Showing it again from Settings restores the saved height. A temporary collapse for lack of space preserves the setting. Collection continues while hidden.

## First Run

On first launch, Argus opens an onboarding guide to configure common settings. Changes in each step are saved immediately. Click **Skip** or press Esc at any step to finish onboarding; you can reopen it anytime from the [About](#about) page.

### Onboarding Steps

> [!NOTE]
> Installing the privileged service, enabling kernel sensors, and replacing Windows Task Manager during onboarding all require administrator authorization. Kernel sensors and Task Manager replacement depend on the privileged service.

Onboarding walks through the following steps:

1. Check the official sources and choose a display language and theme. Argus releases are available only on [argustask.com](https://argustask.com/) and in the [GitHub repository](https://github.com/Ray-lea/Argus). Click either card to open it in a browser.
2. Configure navigation position, interface animations, curve animations, and refresh rate.
3. Configure **Start when signing in to Windows**, **Keep running in the background when closed**, and view the shortcut to show or hide the window.
4. Choose the [tray icon](resident-mode.md#tray-icon) style and metric and turn the [taskbar monitor](resident-mode.md#taskbar-monitor) and [desktop monitor](resident-mode.md#desktop-monitor) on or off. Set readings and styles in the [monitor editor](resident-mode.md#monitor-editor) and thresholds on [Components](resident-mode.md#components-page).
5. Configure automatic update checks, update notifications, update channel, and download route.
6. Optional: Enable **Run as administrator**. After authorization, permissions switch when onboarding finishes.
7. Optional: Configure the privileged service and its authorized scope. You can install it here or skip and install it later in **Settings → Permissions**.
8. Optional: Enable **Kernel sensors**. Enabling it automatically prepares the PawnIO driver.
9. Choose whether to replace Windows Task Manager with Argus.
10. Review common tips: shortcuts for switching pages and searching, context menus and multi-select, picking a window to locate its process, dropping files to check file locks, History and process observation, and AI access.

Minimized and tray refresh intervals default to 5 seconds and can be adjusted in [Data and history](settings/data.md#refresh-intervals) and on the [Components page](resident-mode.md#components-page).

### Portable Version Notice

The portable version describes edition differences below **Theme** in the first welcome step and once on each Windows account's first normal visit to the main window. Use the website or GitHub card in the guide or the download link in the main window notice to get the installer. See [Installation and updates](../start/install.md) for differences and shared data.

## Pages

The navigation bar lists the following pages in order:

| Page | Shortcut | Contents |
| --- | --- | --- |
| Processes | Ctrl+1 | Running processes, the details pane, and process actions; see [Processes](processes.md) |
| Performance | Ctrl+2 | Live readings, curves, and specifications per device, plus memory, disk, and GPU details; see [Performance](performance.md) |
| Services | Ctrl+3 | Start and stop services and change startup types; see [Services](services.md#services-page) |
| Startup | Ctrl+4 | Enable or disable programs that start at sign-in; see [Startup](services.md#startup-page) |
| Connections | Ctrl+5 | TCP / UDP endpoints and their owning processes; see [Connections](connections.md) |
| History | Ctrl+6 | Recorded system readings and busiest processes over time; see [History](history.md) |
| Components | Ctrl+7 | Tray icon, hover card, quick panel, tray behavior, [Desktop monitor](resident-mode.md#desktop-monitor), [Taskbar monitor](resident-mode.md#taskbar-monitor), and [Thresholds](resident-mode.md#thresholds); see [Components](resident-mode.md#components-page) |
| Settings | Ctrl+8 | Application configuration; see [Settings](settings.md) |
| About | Ctrl+9 | Version, permissions, changelog, project links, licenses, and logs; see [About](#about) |

## History

The History page displays system readings recorded while Argus runs, along with the busiest processes at each moment. For chart controls and page usage, see [History](history.md); for the default storage location, retention limits, and merging rules, see [Data and history](settings/data.md).

## Run New Task

**Run new task…** is located in the **More actions** menu at the far right of the page bar on any page, or can be opened with Ctrl+N. Enter an app name, file, or folder path, optionally with startup arguments, or click **Browse…** to select a file.

The **Run as** dropdown provides five identities: **Current user (standard)**, **Current user (administrator)**, **Other user…**, **SYSTEM**, and **TrustedInstaller**. Even when Argus itself is running as administrator, choosing the default standard identity launches the new task with standard permissions.

Selecting **Other user…** expands **User name**, **Password**, and **Run as administrator** fields, plus a button on the right to pick from currently signed-in sessions. When **Run as administrator** is unchecked, standard permissions are sufficient to launch a program on the current desktop with the target account's credentials.

Checking **Enable all privileges** enables all system privileges held by the target token; checking it while using the standard identity automatically switches to **Current user (administrator)**. When **SYSTEM**, **TrustedInstaller**, or **Enable all privileges** is selected, clicking **Run** displays a red **High-privilege warning** confirmation overlay before launching. If authorization is canceled or launch fails, your input is preserved so you can edit and retry.

When opening a document or URI (such as `https://…` or `ms-settings:`) as another user, SYSTEM, TrustedInstaller, or with **Enable all privileges**, Argus opens the target using that identity's file associations; a failure to open is reported as a launch failure.

## Restarting Windows Explorer

> [!WARNING]
> Make sure no file operations are in progress before restarting: restarting may affect Explorer windows and ongoing file operations.

On the Processes page, right-click the current desktop's Windows Explorer process, select **Restart**, and confirm to restore the desktop and taskbar. This action applies only to the instance hosting the current desktop and preserves its original account and elevation level (restarting an elevated instance requires running Argus as administrator). Choosing **End task** or **End process tree** on that instance is blocked with a prompt to use **Restart** instead.

If the old instance takes too long to exit and the restart times out, click **Run Explorer** in the failure notification, or open **Run new task…** and enter `explorer.exe` to restore the desktop.

## File Locks

Choose **Find processes using a file…** from the **More actions** menu, or drag and drop a file or folder directly onto the window or dialog to inspect file locks (an elevated window also accepts files dragged from a standard-permission file manager).

Queries combine Restart Manager and handle scanning, deduplicating by process to show the matching path and handle count. Handle scanning runs through the authorized privileged service when available, or falls back to the current account's permissions. Symbolic links, network drives, and protected processes may return partial results; see [Known issues](../known-issues.md). When the locking process is the current desktop's Windows Explorer, the action button shows **Restart**; other processes can be closed with **End** to release the lock.

After a process ends or Explorer restarts successfully, an open file locks dialog rechecks the original path. If a newer query has started, the dialog keeps its results.

## Exporting the Current Page as CSV

The Processes, Services, Startup, and Connections pages can export their current list to a CSV file:

1. Click **More actions** (…) in the top-right corner.
2. Select **Export current page as CSV…**.
3. Choose a save location and optionally edit the filename.

The exported file preserves the active filter, sort order, column order, display units, and group expand states at the moment of export, including rows outside the scrolled viewport. If the filter yields no rows, the file contains only the header row.

When running as administrator, the main window remains interactive while choosing a save location. Save or cancel the current dialog and wait for writing to finish before starting another export.

The default filename includes the page name, local export date and time, and row count (excluding the header); on the Processes page it also includes the view name, for example `Argus-Processes-List-2026-11-21_13-35-42-128rows.csv`.

CSV files use UTF-8 with BOM so they open cleanly in Excel. Text fields such as names, descriptions, or command lines that start with formula characters are prefixed with a leading single quote so spreadsheets treat them as plain text.

## Notes and Pinning

On the Services, Startup, and Connections pages, you can add notes to items or pin them: right-click an item and choose **Pin**, **Unpin**, **Add note**, **Edit note**, or **Delete note**.

Notes appear after the item name as a lightly tinted tag with an icon. Item names always remain readable in full: when space is tight, the note narrows first, and hovering shows the full note text. The search box matches notes as well.

Pinned items stay at the top of the list with a pin icon at the end of the name column, separated from the rest of the list by a divider line. Pinned items are sorted among themselves according to the current sort column.

Notes and pins are stored locally with interface preferences and preserved across restarts. Each page identifies items as follows:

- **Services**: By service name.
- **Startup**: By location and item name.
- **Connections**: By program and port—local port for listening ports, UDP endpoints, and accepted connections; remote address and port for outbound connections.

Multiple connections from the same program on the same port share their note and pin state, which persists across program restarts and PID changes.

## Pausing Updates

Pausing updates freezes only the displayed UI data; history recording and rules continue normally, sampling every 5 seconds while paused. The pause/resume button is at the right end of the [Status bar](#status-bar).

On the Processes or Performance page, hold Ctrl to temporarily pause updates while keeping curves frozen at that instant. Releasing Ctrl, switching to another window, or hiding the window ends the temporary pause.

Manual pause state is preserved. Clicking the status bar pause button while holding Ctrl lets you choose whether to stay paused or resume after releasing Ctrl.

## Keyboard Controls

Common shortcuts are listed below:

| Action | Shortcut |
| --- | --- |
| Switch pages | Ctrl+1 … Ctrl+9 |
| Next / previous page | Ctrl+Tab / Ctrl+Shift+Tab (wraps around at both ends) |
| Search | Ctrl+F or / (jumps to Processes when the current page has no search box); on the Processes page, start typing letters or digits directly, see [Search and filtering](processes.md#search-and-filtering) |
| Run new task | Ctrl+N (inactive while typing in text fields) |
| Temporarily pause updates | Hold Ctrl on the Processes or Performance page, release to resume; see [Pausing updates](#pausing-updates) |
| Select | ↑ ↓ |
| Multi-select | On the Processes page: Ctrl+click, Shift+click, or Shift+↑ ↓; Ctrl+A selects all; see [Multi-select and batch actions](processes.md#multi-select-and-batch-actions) |
| Collapse / expand | ← →; Enter or Space also works on group headers |
| Open details | Enter |
| Copy name / details | Ctrl+C / Ctrl+Shift+C on Processes, Services, Startup, and Connections; copies selected text if text is highlighted |
| Scroll list horizontally | Shift+wheel (with pointer over the list) |
| End task | Alt+E on the Processes page; Delete also works when the list has focus (Shift+Delete skips confirmation) |
| Cancel / minimize | Esc: closes menus or dialogs, clears search, or clears selection in order; minimizes the window to the taskbar when nothing remains to clear |
| Show / hide window (global) | Ctrl+Alt+Esc, customizable in Settings |

Alt+E uses the same confirmation and permission handling as the context menu, acts on the whole app group when a group is selected, and acts on all selected items during multi-select; it does not trigger while a text field, dialog, or menu is open. For the complete shortcut reference, open **Settings → Keyboard shortcuts → View shortcuts**.

## Touch Controls

Touchscreens support long-pressing a process, table header, device, or chart to open its context menu, and text fields automatically request the Windows touch keyboard. Interface sizing can be adjusted in [Interface scale and font size](settings/appearance.md#interface-scale-and-font-size).

## Permissions

Standard permissions are sufficient to view all processes. When higher privileges are needed, enable **Run as administrator** or install the **Privileged service** on demand in [Settings → Permissions](settings/permissions.md); check the permission badge in the [Status bar](#status-bar) for the current status. When starting as administrator while the desktop Explorer has exited, Argus asks whether to restore the desktop first with standard permissions under the original desktop account.

## About

The About page sits after **Settings** in the navigation bar. It shows the version, current permission level, and license, and provides entry points for release notes, [checking for updates](settings/updates.md#checking-for-updates-from-the-about-page), exiting Argus, and reopening first-run onboarding.

### Version and Links

Release builds show the release version number. Test builds append the commit count and short commit hash, such as `0.9.2+2265.g48271ea`, to identify the exact build.

Two cards below the version info link to the [Argus website](https://argustask.com/) and the [GitHub repository](https://github.com/Ray-lea/Argus). Clicking a card opens its homepage, and the buttons at the bottom jump directly to common pages:

- **Argus website**: **Download**, **User guide**, and **Changelog**. Download and Changelog follow the display language, and the User guide is available in English and Chinese.
- **GitHub repository**: **Issues** (issue template chooser), **Discussions**, and **Releases**.

Under **Project and support**, three community cards open the invite or channel page, or copy the group number or full link:

| Community | Number or link | Purpose |
| --- | --- | --- |
| QQ group (Chinese) | [1102367945](https://qm.qq.com/q/vDZcqepGZU) | Share tips and report feedback (in Chinese) |
| Official Discord server | [discord.gg/DUJzvrTNDq](https://discord.gg/DUJzvrTNDq) | Click **Join server** to open the invite page and confirm in Discord |
| Telegram channel | [t.me/argustask](https://t.me/argustask) | Release updates and project news |

**Third-party components** lists open-source components and their licenses.

### Logs

Click **Open log folder** to view `%LOCALAPPDATA%\dev.argus.taskmanager\logs\diagnostics`. `argus.log` records the OS version, renderer, sensor and privileged feature status, and the running executable's SHA-256 hash to distinguish different builds sharing a version number. Failure entries include the specific step, system error code, and relevant path.

Logs are stored locally only and never record command lines, credentials, or file contents. Timestamps include local date, milliseconds, and UTC offset, falling back to `+00:00` if timezone lookup fails.

Once `argus.log` exceeds 1 MiB, it rotates before writing the next entry, keeping up to 3 previous log files. The Task Manager replacement launcher writes separately to `taskmgr.log`.

> [!WARNING]
> Before sharing logs publicly, check whether any file paths contain your Windows user directory name.

### Hardware support

**Hardware support** lists unsupported hardware detected by kernel sensors for processors, motherboards, and memory, or by opening a disk's details. Click **View** to check and copy the report before submitting it to GitHub. See [Hardware support](hardware-support.md). With no detected issues or no sensor connection, the card shows status only.

### Diagnostic Info

Click **Copy diagnostic information** to copy a summary for GitHub issues. It includes the following items.

- Full Argus version, Windows version, build, and installation type
- Current permission level, detected privileged service and Task Manager replacement status, kernel sensor setting and snapshot status, and snapshot timestamp (UTC)
- CPU, family, model, stepping, motherboard model, BIOS version, memory, GPUs and drivers, NPU models, disk models, buses, and storage drivers
- Unsupported hardware and its identifying codes
- Current display resolution, window client size, system and interface scale, font size, UI and monospace fonts, display language, and refresh interval

The summary reuses the existing snapshot and settings, showing unknown for missing fields and preserving the original snapshot timestamp while updates are paused. It omits process lists, command lines, account names, device serial numbers, file paths, and network addresses.

Paste this summary into the **Diagnostic information** section of a bug report or inaccurate-reading report, alongside the diagnostic log covering the time of the issue.
