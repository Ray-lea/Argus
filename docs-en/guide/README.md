# Interface and Controls

This page introduces the Argus window layout, first-run onboarding, page navigation, common cross-page actions, keyboard and touch controls, permissions, and the About page.

## Window Layout

The Argus window has a title bar at the top, followed by the navigation bar, the current page, and the status bar at the bottom. By default, the navigation bar sits below the title bar, and can be moved to the left side of the window. The Processes page can also display a system overview band above the process list.

<picture>
<source media="(prefers-color-scheme: dark)" srcset="../../docs/images/screenshot-en-dark.png">
<img src="../../docs/images/screenshot-en-light.png" alt="Processes page: the search box sits in the center of the title bar, followed by the navigation bar, the overview band showing CPU, Memory, Disk, Network, and GPU readings and curves, the process list grouped by app, the This PC panel on the right, and the status bar at the bottom">
</picture>

### Title Bar

The title bar shows the Argus icon and name on the left, the search box for the current page in the middle, and the minimize, maximize, and close buttons on the right. Hovering over the maximize button on Windows 11 shows Snap Layouts.

The search box is about 30% of the window width, no narrower than its placeholder text and no wider than 480 px. When space allows and the box is empty, the Ctrl+F shortcut appears at its right end. It stays centered in the window when there is room on both sides, and otherwise follows immediately after the title on the left.

Empty space in the title bar can be dragged to move the window or double-clicked to maximize it. The pin button to the left of the minimize button toggles **Always on top**: when enabled, the window stays above other windows and the pin is filled with the accent color; click it again to turn it off. This state is preserved across restarts.

### Navigation Bar

By default, the navigation bar appears as tabs below the title bar, with the page bar to the right of the tabs. When the page bar runs short of space (for example, in a narrow window), the tabs collapse to icons just like a collapsed side navigation bar, showing page names and shortcuts on hover; they expand back to text when space allows, animating smoothly between the two states.

In **Settings → Language and appearance** or during first-run onboarding, you can switch to the side navigation bar. The side navigation bar sits on the left edge of the window, with **Settings** and **About** at the bottom. By default it shows icons only, with page names and shortcuts on hover.

Click the ☰ button at the top of the side navigation bar to expand it and show page names, and click again to collapse it. When expanded, drag its right edge to resize it (150–320 px), or double-click the right edge to restore the default width. The navigation position, expanded state, and width are preserved across restarts.

### Page Bar

With top navigation, the page bar sits to the right of the tabs. With side navigation, it sits at the top of the page with the page title on the left. The page bar holds the controls for the current page followed by the **More actions** button:

| Page | Page bar controls |
| --- | --- |
| Processes | View switcher (**Apps**, **Tree**, **List**, icons only), **Hide system processes**, and the **Details pane** button |
| Services | **Start**, **Stop**, and **Restart** for the selected service |
| Connections | View switcher (**Apps**, **List**, icons only) and **Hide system processes** |
| History | **Live** or **Back to latest** |

**More actions** is always at the far right of every page and contains **Run new task…** (Ctrl+N), **Find processes using a file…**, **Open Windows Services** on the Services page, and **Keyboard shortcuts**.

Empty space between the tabs (or page title) and the controls can also be dragged to move the window or double-clicked to maximize it. In top navigation, if the controls still do not fit after the tabs collapse to icons, the page controls move onto a separate row below, while keeping button tooltips on hover.

### Status Bar

The status bar shows the version number on the left, followed by system readings, and the refresh controls and permission badge on the right:

- **Version number**: Development builds append the commit count after the version number, and hovering shows the full version and update channel. Click to view what is new in the current version, or right-click to copy the version number. When a new version is available, it turns into an update badge; see [Status bar version number](settings/updates.md#status-bar-version-number).
- **System readings**: Threads, handles, cached memory, paged pool, and system up time. In narrow windows, items hide from the last one backward.
- **Refresh controls**: The left side displays the current refresh status, such as "Updates every 1 s" or "Updates paused"; click to choose a refresh rate, and click again to close the menu. The button on the right pauses or resumes updates across all pages, keeping a fixed position regardless of status text length.
- **Permission badge**: **Administrator** means Argus is running elevated; **Privileged service** means Argus is running as a standard user and delegates operations requiring administrator rights to the connected privileged service; **Standard user** means neither is active. Hover for details.

### Overview Band

The Processes page can display an overview band above the list showing CPU, Memory, the busiest Disk, Network, and GPU. Secondary readings appear below each large figure:

| Card | Secondary readings |
| --- | --- |
| CPU | Clock speed, temperature, and power |
| Memory | Used / total ratio |
| Disk | Active time |
| Network | Receive and send rates |
| GPU | Temperature and power of the busiest GPU |

Missing readings are omitted. In narrower cards, the numbers and secondary readings scale down automatically. Each curve fills its card and fades out beneath the text. A thin top rule marks the upper scale limit, labeled in the top-right corner: 100% for utilization, total capacity for memory, and the current scale tier for disk and network.

Hover over CPU temperature and power to see their sources. GPU power prefers watts and falls back to "% TDP" when only relative readings are available. Click any card to jump to the corresponding device on the **Performance** page.

**Settings → Language and appearance → Process overview band** offers **Automatic** (default), **Always show**, and **Hidden**. Automatic mode reserves a fixed height budget for the overview band, table header, scrollbar, and 10 virtual process rows, collapsing the band when window height is insufficient.

Automatic mode calculates against the full page height, independent of the actual process count, collapsed groups, active search filter, scroll position, or whether the band is currently shown, so collapsing never frees space that causes it to bounce back open.

Expanding and collapsing smoothly transitions the band height and shifts the list with it, or switches immediately when interface animations are off. While hidden, Argus continues collecting data and maintaining curve history.

## First Run

On first launch, Argus opens an onboarding guide to configure common settings. Changes in each step are saved immediately. Click **Skip** or press Esc at any step to finish onboarding; you can reopen it anytime from the [About](#about) page.

### Onboarding Steps

> [!NOTE]
> Installing the privileged service, enabling kernel sensors, and replacing Windows Task Manager during onboarding all require administrator authorization. Kernel sensors and Task Manager replacement depend on the privileged service.

Onboarding walks through the following steps:

1. Choose the display language and theme.
2. Configure navigation position, interface animations, curve animations, and refresh rate.
3. Configure **Start when signing in to Windows**, **Keep in the system tray when closed**, and view the shortcut to show or hide the window.
4. Choose the [tray icon](resident-mode.md#tray-icon) style and turn [Taskbar monitor](resident-mode.md#taskbar-monitor) and [Desktop monitor](resident-mode.md#desktop-monitor) on or off. Displayed readings, styles, and thresholds can be customized on the [Components page](resident-mode.md#components-page).
5. Configure automatic update checks, update notifications, update channel, and download route.
6. Optional: Enable **Run as administrator**. After authorization, permissions switch when onboarding finishes.
7. Optional: Configure the privileged service and its authorized scope. You can install it here or skip and install it later in **Settings → Permissions**.
8. Optional: Enable **Kernel sensors**. Enabling it automatically prepares the PawnIO driver.
9. Choose whether to replace Windows Task Manager with Argus.
10. Review common tips: shortcuts for switching pages and searching, context menus and multi-select, picking a window to locate its process, dropping files to check file locks, History and process observation, and AI access.

Minimized and tray refresh intervals are not part of onboarding; both default to 5 seconds and can be adjusted in [Data and history](settings/data.md#refresh-intervals) and [Components](resident-mode.md#refresh-interval-in-the-tray).

### Portable Version Notice

In the portable version, a note below **Display language** in step 1 explains what is missing compared to the installed version: in-app updates, Start menu shortcuts and an uninstall entry, and automatic updates of the privileged service and Task Manager replacement alongside Argus. **Download from the website** opens the official download page, and **Download from GitHub** opens the latest GitHub release.

After first-run onboarding finishes, a toast in the bottom-right corner shows the same notice and both download links for about 30 seconds (staying open while hovered). Accounts that previously completed onboarding see this notice the next time they start the portable version and open the window.

This notice appears only once per Windows account: reopening onboarding from the About page does not show it again, and the GitHub star reminder is suppressed on the run where this notice appears. Launches triggered via Task Manager replacement skip the notice and defer it to the next normal launch.

The installed and portable versions share settings and history data, so switching to the installed version requires no reconfiguration.

## Pages

The navigation bar lists the following pages in order:

| Page | Shortcut | Contents |
| --- | --- | --- |
| Processes | Ctrl+1 | Running processes, the details pane, and process actions; see [Processes](processes.md) |
| Performance | Ctrl+2 | Live readings, curves, specifications, and disk details per device; see [Performance](performance.md) |
| Services | Ctrl+3 | Start and stop services and change startup types; see [Services](services.md#services-page) |
| Startup | Ctrl+4 | Enable or disable programs that start at sign-in; see [Startup](services.md#startup-page) |
| Connections | Ctrl+5 | TCP / UDP endpoints and their owning processes; see [Connections](connections.md) |
| History | Ctrl+6 | Recorded system readings and busiest processes over time; see [History](history.md) |
| Components | Ctrl+7 | Tray icon, hover card, quick panel, tray behavior, [Desktop monitor](resident-mode.md#desktop-monitor), [Taskbar monitor](resident-mode.md#taskbar-monitor), and [Thresholds](resident-mode.md#thresholds); see [Components](resident-mode.md#components-page) |
| Settings | Ctrl+8 | Application configuration; see [Settings](settings.md) |
| About | Ctrl+9 | Version, permissions, changelog, project links, licenses, and logs; see [About](#about) |

## History

The History page displays system readings recorded every 5 seconds while Argus runs, along with the busiest processes at each moment. Records are stored by default in `%LOCALAPPDATA%\dev.argus.taskmanager\history`; back up that folder if you need to keep older recordings. For recorded metrics, chart controls, retention policies, and file formats, see [History](history.md).

## Run New Task

**Run new task…** is located in the **More actions** menu at the far right of the page bar on any page, or can be opened with Ctrl+N. Enter an app name, file, or folder path, optionally with startup arguments, or click **Browse…** to select a file.

The **Run as** dropdown provides five identities: **Current user (standard)**, **Current user (administrator)**, **Other user…**, **SYSTEM**, and **TrustedInstaller**. Even when Argus itself is running as administrator, choosing the default standard identity launches the new task with standard permissions.

Selecting **Other user…** expands **User name**, **Password**, and **Run as administrator** fields, plus a button on the right to pick from currently signed-in sessions. When **Run as administrator** is unchecked, standard permissions are sufficient to launch a program on the current desktop with the target account's credentials.

Checking **Enable all privileges** enables all system privileges held by the target token; checking it while using the standard identity automatically switches to **Current user (administrator)**. When **SYSTEM**, **TrustedInstaller**, or **Enable all privileges** is selected, clicking **Run** displays a red **High-privilege warning** confirmation overlay before launching. If authorization is canceled or launch fails, your input is preserved so you can edit and retry.

When opening a document or URI (such as `https://…` or `ms-settings:`) as another user, SYSTEM, TrustedInstaller, or with **Enable all privileges**, Argus launches a hidden `cmd.exe` under that identity and uses its `start` command to open the item via that identity's file associations. The target and arguments are passed through environment variables `ARGUS_OPEN_TARGET` and `ARGUS_OPEN_ARGS` without re-parsing by `cmd.exe`, and the launched program inherits those variables. If `start` reports a failure, the launch is treated as failed.

## Restarting Windows Explorer

> [!WARNING]
> Make sure no file operations are in progress before restarting: restarting may affect Explorer windows and ongoing file operations.

On the Processes page, right-click the current desktop's Windows Explorer process, select **Restart**, and confirm to restore the desktop and taskbar.

This action supports both standard and elevated Explorer instances and preserves the original account and elevation level after restarting. Restarting an elevated instance requires Argus to run as administrator. It applies only to the Explorer instance hosting the current desktop, including when **Restart** is chosen on the Explorer app group.

Choosing **End task** or **End process tree** on that instance does not terminate any process; instead, a notification directs you to use **Restart**. Ending an app group that includes this instance terminates the other processes in the group while keeping the desktop Explorer instance intact.

Before restarting, Argus checks permissions and prepares a replacement process. If the old Explorer hangs during shutdown cleanup or error reporting, Argus terminates the verified old instance after a timeout and restores the desktop once it exits; if Windows has already restored the desktop, Argus uses the existing instance. Completion is reported only after both the desktop and taskbar are responsive.

If Windows Explorer has already exited, open **Run new task…** and enter `explorer.exe` to start it again.

## File Locks

Choose **Find processes using a file…** from the **More actions** menu, or drag and drop a file or folder directly onto the Argus window to inspect file locks. While the dialog is open, you can drag additional files or folders into it to update the target. An elevated Argus window also accepts files dragged from a standard-permission file manager.

### Query Sources

Results combine two sources: Restart Manager finds file references and loaded modules, while handle scanning adds open files, directories, and descendants—including command-line processes whose current working directory is the selected folder. File IDs detect the same file opened through hard links.

When an authorized privileged service is available, handle scanning is delegated to the service; otherwise, Argus queries using the current account's permissions, which still finds many processes owned by the current user.

### Query Results

Each entry shows the matching path and handle count, merging duplicate sources by PID and start time. The results also report inaccessible processes, skipped handles, and timeouts.

"None found" means no matches were found within the query scope. If a query stalls, already-discovered results are preserved; if a time or count limit is reached, partial results are returned. Handles opened with delete-sharing enabled may also appear.

Handle scanning uses absolute local-disk paths. For symbolic links, directory junctions, network drives, and SUBST paths, Restart Manager results are kept, and specifying the actual target path allows handle scanning as well. Protected processes and mappings whose handles have already been closed may be missed; see [Known issues](../known-issues.md).

### Releasing Locks

When the locking process is the current desktop's Windows Explorer, the action button shows **Restart**; confirming restores the desktop and taskbar and then re-checks the file locks. Other processes can be closed with **End** to release the lock.

**End** always asks for confirmation and verifies the exact process instance to avoid terminating another process if the PID is reused.

## Exporting the Current Page as CSV

The Processes, Services, Startup, and Connections pages can export their current list to a CSV file:

1. Click **More actions** (…) in the top-right corner.
2. Select **Export current page as CSV…**.
3. Choose a save location and optionally edit the filename.

The exported file preserves the active filter, sort order, column order, display units, and group expand states at the moment of export, including rows outside the scrolled viewport. If the filter yields no rows, the file contains only the header row.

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
| Search processes | Ctrl+F or /; on the Processes page, start typing letters or digits directly, see [Search and filtering](processes.md#search-and-filtering) |
| Run new task | Ctrl+N (inactive while typing in text fields) |
| Temporarily pause updates | Hold Ctrl on the Processes or Performance page, release to resume; see [Pausing updates](#pausing-updates) |
| Select | ↑ ↓ |
| Multi-select | On the Processes page: Ctrl+click, Shift+click, or Shift+↑ ↓; Ctrl+A selects all; see [Multi-select and batch actions](processes.md#multi-select-and-batch-actions) |
| Collapse / expand | ← →; Enter or Space also works on group headers |
| Open details | Enter |
| Copy name / details | Ctrl+C / Ctrl+Shift+C on Processes, Services, Startup, and Connections; copies selected text if text is highlighted |
| Scroll list horizontally | Shift+wheel (with pointer over the list) |
| End task | Alt+E on the Processes page; Delete also works when the list has focus (Shift+Delete skips confirmation) |
| Show / hide window (global) | Ctrl+Alt+Esc, customizable in Settings |

Alt+E uses the same confirmation and permission handling as the context menu, acts on the whole app group when a group is selected, and acts on all selected items during multi-select; it does not trigger while a text field, dialog, or menu is open. For the complete shortcut reference, open **Settings → Keyboard shortcuts → View shortcuts**.

## Touch Controls

On Windows touchscreens, you can tap buttons, select list items, and double-tap to expand or collapse process tree branches. Swipe vertically or horizontally over lists or page content to scroll, with inertial scrolling after a fast swipe that stops on touch.

Long-press a process, table header, device, or chart to open its context menu; list context menus target the item under your finger when pressed. Tap a menu item to run it, or tap outside the menu to dismiss it. Scrollbar thumbs can be dragged directly.

Text fields support tap-to-place cursor, long-press text selection, and requesting the Windows touch keyboard in the foreground window. Interface sizing can be adjusted in **Settings → Language and appearance**; see [Interface scale and font size](settings/appearance.md#interface-scale-and-font-size).

## Permissions

Enable **Run as administrator** in [Settings → Permissions](settings/permissions.md#run-as-administrator) or during first-run onboarding. After authorizing once, all launch entry points follow the same policy: sign-in autostart stays hidden, and the global shortcut shows the running administrator instance. This mode is off by default and managed separately from the privileged service.

When launched under a different administrator account, settings, history, and logs are stored in that administrator account's profile, and interface preferences such as process views and column widths are saved separately.

When starting as administrator while Windows Explorer is not running, Argus asks whether to restore the desktop first. If confirmed, Argus launches Explorer with standard permissions under the original desktop account before continuing; choosing **No** cancels startup.

Standard permissions can read paths and resource usage for ordinary processes, though some details of protected processes may be unavailable. Operations assisted by the privileged service are listed in [Privileged service](settings/permissions.md#privileged-service). Process details, memory dumps, debugging, and modifying all-users startup items always use the UI process's own permissions. Check the permission badge in the [Status bar](#status-bar) for the current status.

## About

The About page sits after **Settings** in the navigation bar. It shows the version, current permission level, and license, and provides entry points for release notes, exiting Argus, and reopening first-run onboarding.

### Dot Matrix

When opening the About page or step 1 of onboarding, a 10 × 10 dot matrix first forms the letter A, then transitions into a live chart of the last 10 CPU usage samples. Each column represents one sample, lighting from bottom to top according to usage, with the topmost lit dot brightest and the rightmost column newest; columns reaching 80% turn amber.

Each new sample shifts all columns left by one cell while dot positions stay fixed. When **Interface animations** is off, the dot matrix displays directly.

### Version and Links

Release builds show the release version number. Test builds built from unreleased commits append the commit count and short commit hash, such as `0.3.4+583.g4c638d7`, to identify the exact build.

Two cards below the version info link to the [Argus website](https://argustask.com/) and the [GitHub repository](https://github.com/Ray-lea/Argus). Clicking a card opens its homepage, and the buttons at the bottom jump directly to common pages:

- **Website**: **Download**, **User Guide**, and **Changelog**. Download and Changelog follow the interface language; the User Guide is currently Chinese-only.
- **GitHub**: **Report an issue** (issue template chooser), **Discussions**, and **Releases**.

**Community & feedback** opens the QQ group invite or copies group number `453803497`; **Telegram channel** opens the channel page or copies [t.me/argustask](https://t.me/argustask). **Third-party components** lists open-source components and their licenses.

### Logs

Click **Open log folder** to view `%LOCALAPPDATA%\dev.argus.taskmanager\logs\diagnostics`. `argus.log` records the OS version, renderer, sensor and privileged feature status, and the running executable's SHA-256 hash to distinguish different builds sharing a version number. Failure entries include the specific step, system error code, and relevant path.

Logs are stored locally only and never record command lines, credentials, or file contents. Timestamps include local date, milliseconds, and UTC offset, falling back to `+00:00` if timezone lookup fails.

Once `argus.log` exceeds 1 MiB, it rotates before writing the next entry, keeping up to 3 previous log files. The Task Manager replacement launcher writes separately to `taskmgr.log`.

> [!WARNING]
> Before sharing logs publicly, check whether any file paths contain your Windows user directory name.

### Diagnostic Info

Click **Copy diagnostic info** to copy a summary formatted for pasting into GitHub issues. The summary includes:

- Full Argus version, Windows version, build, and installation type
- Current permission level, detected privileged service and Task Manager replacement status, kernel sensor setting and snapshot status, and snapshot timestamp (UTC)
- CPU and memory, GPUs and drivers, disk models and buses
- Current display resolution, window client size, system and interface scale, font size, UI and monospace fonts, display language, and refresh interval

The summary reuses the existing snapshot and settings, showing unknown for missing fields and preserving the original snapshot timestamp while updates are paused. It omits process lists, command lines, account names, device serial numbers, file paths, and network addresses.

Paste this summary into the **Diagnostic info** section of a bug report or inaccurate-reading report, alongside the diagnostic log covering the time of the issue.
