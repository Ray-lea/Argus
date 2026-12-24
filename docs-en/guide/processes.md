# Processes

The Processes page lists running processes and lets you end individual processes or entire process trees, locate processes by picking a window on screen, control foreground windows, adjust priority and efficiency mode, suspend and resume processes, and create memory dumps or attach a debugger; selecting multiple items enables batch actions. This page explains the views, grouping, columns, details pane, and available actions.

For how each column's readings are calculated, see [Metrics](metrics.md).

<picture>
<source media="(prefers-color-scheme: dark)" srcset="../../docs/images/guide/processes-en-dark.png">
<img src="../../docs/images/guide/processes-en-light.png" alt="Processes page in Tree view: expanded Windows Explorer lists child processes including Paint, Calculator, and Microsoft Edge; with Microsoft Edge selected, the Details pane on the right displays its CPU and memory curves, PID, parent process, user, integrity level, and priority">
</picture>

## Four Views

The Processes page provides four views switched from the page bar: **Apps** merges multiple processes of the same program into one row, **Tree** arranges processes by parent-child hierarchy, **List** shows a flat list of all processes, and **Distribution** compares each program's usage by area. Columns such as CPU, Memory, I/O, and GPU are sortable in the first three views, and search works in all four views.

Even when the overview band is set to **Always show**, the Processes page reserves space for the table header, a group header, and at least one process row. If remaining height is insufficient, the overview band temporarily collapses and restores automatically when the window grows.

Whenever the regular page bar would leave less than one row of height for the table, the Processes page switches to a compact page bar. The view switcher, featured and system-process filters, and details-pane controls move into **More actions → Processes**, and return to the page bar once the window is larger.

### Apps

The **Apps** view merges processes using the same rules as Windows Task Manager:

- Core system hosts (`explorer.exe`, `svchost.exe`, `services.exe`, `conhost.exe`, `WerFault.exe`, and critical system processes) neither merge into their parent nor merge the child processes they start.
- Packaged apps (MSIX) merge by app: helper processes running under that app identity (such as Terminal's console host or in-app WebView2 processes) join the same row, while distinct apps within the same package appear separately. A package's Runtime Broker and its own Windows services join the app when only one app from that package is running.
- Other programs merge by launch hierarchy: while the parent is still running, same-named child processes and helper processes without their own taskbar window (including embedded WebView2, renderer processes, language servers, and multi-process background services) join the starter's row; apps started by another program that own their own taskbar window get their own row.
- WebView2 processes whose host has exited, or that were started directly by a core system host such as `explorer.exe`, are grouped into one row per runtime instance. Expand a host or WebView2 row to see page titles and renderer, GPU, network, and other roles.

Service hosts (`svchost.exe`) display the services they host. For other processes whose host is not recognized, check parent-child relationships in **Tree** view.

Apps that own taskbar windows can be expanded to show window rows—including single-process apps; multi-process app groups list window rows first, followed by child processes. Each window row shows only the app icon and window title (falling back to the app name when untitled), leaves numeric columns such as CPU, Memory, and PID blank, and always sorts alphabetically by title regardless of the active table sort column. A single-process app's expanded state persists while that process runs and clears when it exits.

Search also matches window titles: matching apps appear expanded to reveal the matching window, and multi-process app groups list only the member process that owns that window alongside it. Window rows do not represent processes, so selecting one shows **This PC** in the Details pane; **Tree** view, **List** view, and the History page omit window rows. For window row actions, see [Window rows](#window-rows).

### Distribution

The **Distribution** view draws each program as a rectangle whose area is its share of usage, showing what is using the processor or memory. Each block corresponds to a row in the **Apps** view, with the same grouping, name, and selection; search, **Show only featured processes**, **Hide system processes**, and grouping by user apply as well. Categories and users collapsed in the list still appear on the chart.

The drop-down button to the left of the view buttons in the page bar (at the end of that row of buttons in narrow windows) chooses the metric: **CPU**, **Memory**, or both at once arranged **Side by side** or **Stacked**. When the window is short and the page bar hides these buttons, the metric is in the **More actions → Processes** menu.

Besides programs, the chart may include the following blocks so that all areas together add up to the whole computer:

- **Idle**: processor time not in use on the CPU chart, and available memory on the memory chart.
- **Unattributed**: only on the memory chart; memory in use that does not belong to any program's private working set, such as the kernel, cache, and shared pages.
- **Not matched**: processes hidden by search or filters.
- **Other**: blocks smaller than 0.4% of the largest block, merged together.

A block shows text only when the full name and value fit; otherwise it shows only the icon. When the pointer rests on a block, a card shows the name, value, and process count. Click a block to select the corresponding row; you can also move to the block with Tab and press Enter or Space to select it.

### Tree

**Tree** view collapses all branches by default. To expand or collapse an individual branch:

- Click the arrow to the left of a parent process, or double-click the parent process.
- Press ← or →.
- Choose **Expand** or **Collapse** from the context menu.

Right-click any column header (Name, CPU, and so on) to choose **Expand all** or **Collapse all**.

Expanded states are kept for the current session and reset to collapsed on restart; newly appearing branches start collapsed. While searching, ancestors of matching processes expand automatically and manual collapsing is temporarily disabled; clearing the search restores the previous expanded state.

### Selecting Processes

Click any row in the list to select it, and click it again to clear selection. Double-clicking a row with children (expandable apps and parent processes in Tree view) expands or collapses its children; double-clicking a window row brings that window to the front. Window rows do not participate in multi-select—Ctrl+click, Shift selection, and Ctrl+A all skip them.

## Multi-Select and Batch Actions

You can select multiple apps or processes at once to end them, change their priority, or copy their information in one step. Multi-select works in the Apps, Tree, and List views; category headers and window rows are excluded from selection. The Distribution view supports single selection only; switching to it from another view keeps only the currently selected item.

### Selecting Multiple Items

Select multiple items as follows:

- Ctrl+click: Add or remove the clicked item from the selection.
- Shift+click: Select all items between the last clicked item and the clicked item; hold Ctrl at the same time to add that range to the existing selection.
- Shift+↑ or Shift+↓: Extend the selection continuously from the last clicked item; PageUp, PageDown, Home, and End also work with Shift.
- Ctrl+A: Select all visible items in the list.

Clicking an item without Ctrl or Shift, or pressing arrow keys alone, returns to single selection; press Esc to clear selection. While holding Ctrl to add items, updates pause automatically and resume when you release Ctrl; see [Pausing updates](README.md#pausing-updates).

Items hidden by searching, collapsing, or process exit are automatically removed from the selection so batch actions only affect items visibly highlighted in the list.

### Batch Actions

Right-click any selected item to apply actions to the entire selection:

- **End N selected processes**: Ends all selected processes after confirmation; Delete or Alt+E also works, and Shift+Delete skips confirmation. Turning off **Confirm before ending a task** in **Settings → Language and appearance** ends processes and process trees immediately without prompting.
- **Priority and cores** (**Set priority** on homogeneous-core processors) and **Efficiency mode**: If all selected processes share the same value, that value is checked in the menu. Setting **Realtime** asks for confirmation first.
- **Suspend process** and **Resume process**: Apply to the running and suspended processes in the selection respectively; see [Suspending and resuming processes](#suspending-and-resuming-processes).
- **Copy**: Name, image name, PID, image path, or details, one item per line; right-clicking on a specific column also offers copying that column's displayed value for each selected item.

Selecting an app group targets every process in that group; if both a group and its member processes are selected, each process is counted once. End process tree, Create memory dump file, Debug, Add rule, and Watch process are available only for a single process. Window actions are available for window rows, a single process owning a taskbar window, and an app group containing only one windowed process.

Right-clicking an unselected item selects only that item and opens its context menu.

## Name Display and Grouping

In all three views, the **Name** column prefers the app name or file description with the executable filename as secondary text, while the **Image name** column always shows the executable filename. When an app group is expanded, child processes keep their executable filenames so members are easy to distinguish.

Packaged apps (MSIX) and desktop programs registered with a path identifier in the Start menu (such as "File Explorer") prefer the Windows shell's app name, in the Windows display language; other programs show their file description. Helper processes started by packaged apps (such as Console Host or background task hosts) keep their own descriptions. App groups are preferably named after the app process that owns a window—even if a packaged service or Runtime Broker started before the app—while other groups take the name of their earliest-started non-WebView2 process.

Child processes of browsers and multi-process apps also display their tab titles, extensions, Service Workers, or process roles (such as GPU, network, or audio service) in the **Name** column. Microsoft Edge and WebView2 show live page and task titles, while other Chromium- and Firefox-based programs identify roles from startup arguments. These descriptions appear on expanded child rows in **Apps**, child nodes in **Tree**, and rows in **List**; the main browser process in **Tree** keeps its application name.

### Apps, Background Processes, and Windows Processes

When sorted by Name, the Apps and List views divide processes into three categories following Windows Task Manager's rules:

- **Apps**: Programs that own a taskbar window, plus Start-menu packaged apps suspended by Windows whose windows have left the taskbar (such as minimized Settings).
- **Background processes**: Other programs that belong to neither Apps nor Windows processes, including most Windows components such as Runtime Broker and WMI Provider Host.
- **Windows processes**: Critical system processes (ending them stops Windows immediately), kernel system processes, and core system programs always classified as Windows processes by Task Manager—such as `svchost.exe`, `csrss.exe`, `dwm.exe`, `conhost.exe`, and `explorer.exe`.

In **Apps** view, if any process in a row qualifies as an App, the entire row belongs to **Apps**; if every process in the row (excluding merged WebView2 helpers) is a Windows process, the row belongs to **Windows processes**. Identifying critical system processes requires opening the process, so critical processes that cannot be opened with standard permissions (such as `LsaIso.exe`) appear under Background processes when running unprivileged.

Across all three views, apps display a short blue bar beneath their icon, matching running apps on the Windows taskbar—making apps easy to spot even when sorting by numeric columns or viewing **Tree** ungrouped. When an app group is expanded, only member processes owning taskbar windows carry this mark (window rows do not), and packaged apps suspended by Windows use a dimmer bar. Hover over the icon to see the app's taskbar window count.

The optional **Type** column labels each row's category by the same rule with a colored dot matching its category header; sorting ascending orders rows as App, Background process, and Windows process.

**Hide system processes** matches Windows components more broadly than the **Windows processes** category; see [Hiding system processes](#hiding-system-processes).

Each category header shows its item count and resource totals; click the header to collapse or expand it. The count reflects top-level visible entries under the current filter (expanding child rows does not increase the count), and empty categories are hidden.

Sorting by numeric columns such as CPU or Memory uses a global sort across all processes so the heaviest consumers always appear at the top.

### Marks Beside Names

The following marks appear after the name and executable filename, in this order: first the amber alerts, namely "Not responding", "Invalid signature", and [resource leak](#resource-leak-alerts) badges; then states, namely the [efficiency mode](#priority-and-efficiency-mode) leaf and ["Suspended"](#suspending-and-resuming-processes); and last the program's traits:

- **Not responding**: the process's taskbar window has stopped responding, judged the same way as when Windows shows "Not responding" in the title bar. Hover to see roughly how long it has lasted. Suspended processes and processes frozen by Windows are not marked.
- **Invalid signature**: the program file has a digital signature that failed verification, for example because the file was modified after signing, or the certificate has expired or is not trusted by this computer. Hover to see the reason.
- **Shield**: the process runs as administrator. Only non-system processes in a user's session are marked; services and system processes already run with high privileges and are not marked.
- **32-bit**: the process runs as a 32-bit program, including x86 programs emulated on Arm devices.
- **Unsigned**: the program file has no digital signature, so its publisher cannot be confirmed. Many open-source tools and self-compiled programs are unsigned; being unsigned does not mean a program is harmful.

In the **Apps** view, a mark shows on the whole row when any process in the group qualifies, and hovering shows how many processes qualify; for "Not responding", the tooltip names the process when only one in the group qualifies, or gives the process count and the longest duration among them when several do. Window rows and user group headers show no marks; when an app group is expanded, "Not responding" appears on the process that owns the window. Processes whose architecture or privileges have not been read yet, or whose signature check has not finished, are not marked. When the Name column is narrow, the executable filename is shortened first and then the name; marks do not shrink, and those beyond the column width are clipped from the end. Hovering over the name lists all of the row's marks in the last line of the tooltip.

In **Settings → Language and appearance → Marks beside names**, click **Expand** to turn off each mark individually; "Invalid signature" and "Unsigned" share the **Digital signature** switch. The **Architecture**, **Elevated**, and **Digital signature** columns and the Details pane still show this information.

### Digital Signature Verification

Argus verifies the program files of running processes one by one in the background; on first use, larger files may take a few minutes to get a result. Results are saved on this computer, and files that have not changed are not read again.

Verification runs only on this computer without going online, so it does not check whether a certificate has been revoked; when this computer lacks the issuing certificates needed to decide, the Details pane shows "Can’t be confirmed" and no mark appears after the name. Programs without an embedded signature are also looked up in system catalog signatures; programs larger than 16 MiB outside the Windows folder are not looked up, and a lookup error also leaves the result undetermined, so these programs are not marked "Unsigned". Programs that come with Windows are signed by system catalogs, and app packages are verified by Windows at installation, so both count as signed. A signature only shows where a file came from and that it is intact; it does not mean the program is safe.

### Collapsing and Navigating Groups

Category collapse states are preserved across restarts, and pressing ← on a top-level item moves focus to its category header. While scrolling, the current category header stays pinned below the table header and can still be clicked to collapse that group. During search, all matching items are shown and collapsing is paused until the search is cleared; jumping to a process from Services or Connections automatically expands its category.

## Sorting Rules

Sorting by Name follows the Windows NLS rules used by Windows Task Manager and File Explorer: punctuation and digits come first (digits compare numerically), Latin letters sort before Chinese characters, Chinese characters sort by pinyin in the Simplified Chinese UI, and case and diacritics are ignored. Text columns on the Services, Startup, and Connections pages follow the same rules.

Clearing the active sort column returns the process list to ascending Name order.

## Sorting Paused

While the pointer rests over the process list, or while a context menu or confirmation dialog is open, row positions stay frozen while resource readings continue updating. Expanding or collapsing groups or child processes inserts the revealed rows under their parent without shifting other rows. Newly started processes appear immediately after the peer entry that precedes them in the current sort order, without intruding between another app's processes or another process's children. When a process changes category (for example, opens its first window) or when user grouping turns on, it moves under its proper category or user. Moving the pointer away or closing the menu or dialog resumes sorting.

Whenever row order diverges from the active sort, the sort column's arrow changes to an accent-colored pause icon. When caused by hovering, the status bar also shows "Sorting paused" with a tooltip explanation.

Disabling **Pause sorting while hovering** in **Settings → Language and appearance** lets rows re-sort live as readings change, though row order still stays frozen while a context menu or confirmation dialog is open.

## Search and Filtering

When the process list, a button, or empty space on the Processes page has focus, typing letters or digits appends directly to the search box. Press ↓ to return to the list, or Esc to clear the search and return to your previous position.

With an IME (such as Chinese input), composition starts on the first keystroke and filters the list once text is committed; Enter, arrow keys, and Esc during composition are handled by the IME.

Separate multiple keywords in the search box with `|` to match any of them—for example, `argus|claude` lists processes for both. Leading/trailing spaces and empty segments are ignored, and all-digit keywords also match PID prefixes. Search on the Processes page matches executable filenames, window titles, full command lines, and browser subprocess page titles and task roles; all-digit keywords do not match command lines. Search boxes on the Services, Startup, Connections, and History process tables support `|` multi-keyword queries as well.

While the list is filtered, the table border, header, and search box highlight in the accent color, and a funnel icon appears before the process count in the Name column header with a tooltip. Starting a filter triggers a single border glow pulse, respecting **Interface animations**.

## Featured Processes

Featured processes is a saved watchlist of programs independent of the search box, handy for keeping target apps in view during desktop development or troubleshooting.

- **Manage list**: Choose **More actions → Featured Processes…** to open the **Featured processes** dialog. Enter an executable filename or substring and click **Add** (or press Enter); separate multiple entries with `|` to add several at once. Each entry shows how many running processes currently match (or "Not running"), and clicking the delete button on the right removes it immediately.
- **Add from a process**: Right-click a process and choose **Add to featured** to add its executable filename (or every executable in an app group). If already listed, the menu item changes to **Remove from featured**.
- **Show only featured processes**: Click the star button in the page bar to filter the list to featured processes (highlighted in the accent color); click again to show all processes. It works across all four views and combines with temporary search queries; if the list is empty, clicking the star opens the dialog.

A process matches whenever its executable filename contains an entry (case-insensitive)—for example, `argus` matches both `argus.exe` and `argus-helper.exe`, whereas `argus.exe` matches only that executable. Up to 100 entries are saved alongside the toggle in interface preferences across restarts. When no featured processes are running, an empty-state prompt offers **Show all processes** to turn off the filter. Navigating to a non-featured process from Services or Connections—or removing the last entry—turns off the filter automatically. When the page bar collapses, the toggle moves into the **Processes** submenu under **More actions**.

## Hiding System Processes

The Processes page bar provides a **Hide system processes** button (off by default, highlighted in the accent color when active). The button shows an icon only, with a tooltip on hover. The Connections page has its own toggle saved separately; on Processes, it applies to Apps, Tree, and List views alike.

Hiding affects only the displayed list—the overview band, data collection, history, and rules continue tracking all processes. When enabled on Processes, the count above the Name header displays as `607 (27 hidden)`, showing total processes first and hidden count in parentheses.

Hiding a parent process still allows its remaining non-hidden child processes to appear. Navigating to a hidden process from Services, Connections, or another entry point automatically turns off **Hide system processes** on the Processes page so the target is visible.

Hiding rules live in **Settings → Language and appearance → System process hiding rules** and are shared between Processes and Connections. Default rules identify Windows system components while keeping Explorer, Command Prompt, Console Host, and PowerShell visible: `explorer.exe`, `cmd.exe`, `conhost.exe`, `openconsole.exe`, `powershell.exe`, and `pwsh.exe`.

Both the **Always show** and **Also hide** lists can be edited by executable filename (case-insensitive), with **Always show** taking precedence. Click **Save** to apply and persist changes, including after restoring default rules.

## Grouping by User

The Processes page can group processes at the outermost level by signed-in user via **Settings → Language and appearance → Group processes by user**:

- **Automatic** (default): Groups only when multiple users are signed in simultaneously, including disconnected sessions that have not signed out.
- **Always group** and **Never group**: Lock grouping on or off.

When a user signs in or out, the list updates on the next sample without restarting.

### User Group Assignment

Each user gets a group: the current session's user appears first, other users follow alphabetically, and **System** comes last; user group order does not change with column sorting.

Processes belong to the signed-in user of their session, merging multiple sessions of the same user into one group; if two accounts share a username, they display as `DOMAIN\User`. Sessions without a signed-in user—such as Session 0 for system services and the sign-in screen—are grouped under **System**.

Each user header displays the username, process count, and column resource totals; if all of a user's sessions are disconnected, it is labeled "Disconnected". Click a user header to collapse or expand it; collapse states are saved.

### Display Inside User Groups

Inside each user group, display works just as without user grouping: all three views, the three categories when sorted by Name, column sorting, search, and **Hide system processes** apply within each group.

**Tree** view connects parent and child processes only within the same user group; processes whose parent belongs to another group appear at the top level of their own group. When two users run the same program, **Apps** view shows one row per user inside their respective groups, and the Details pane counts only that user's processes, resources, and curves.

Collapsing a category (such as **Windows processes**) applies across all user groups at once. Searching displays all matching items and hides user groups with no matches.

### Managing and Signing Out Users

Right-clicking a user group header offers two actions in addition to collapse/expand, matching the **Users** tab of Windows Task Manager:

- **Manage user accounts**: Opens Control Panel's User Accounts page.
- **Sign out**: Ends all sessions for that user after confirmation.

> [!CAUTION]
> Save your work before signing out: signing out closes programs running in that user's sessions and unsaved data may be lost.

Signing out the current user behaves like signing out from the **Start** menu—programs can prompt to save and Argus exits with the session. Signing out another user requires administrator permissions and is available only when Argus runs as administrator; otherwise it is disabled and labeled "Administrator rights required". The **System** group can only be collapsed or expanded.

## Choosing Process Columns

Right-click the process table header to open the column menu, where you can sort or hide the clicked column, choose **Auto-fit this column**, open the **Select columns** dialog, toggle **Automatic widths** and **Full width**, or choose **Restore default columns**.

### Select Columns Dialog

The left side lists properties and descriptions grouped by category. You can filter by category or search by column name or description; **Select all** and **Clear** beside a category header apply to the currently listed properties in that category.

The **Column order** list on the right shows selected columns in table order. Drag an item to reorder it (it lifts under the pointer while other items make room), or hover to move it up, move it down, or remove it.

Click **OK** to apply and save changes, or **Cancel** / Esc to keep previous settings. The **Name** column stays fixed at the front. Selected columns are shared across Apps, Tree, and List views and preserved across restarts.

### Column Order

Drag column headers directly in the table to reorder them; the **Name** column stays pinned on the far left. While dragging, the entire column follows the pointer, swapping as soon as it crosses a neighbor's midpoint while other columns slide aside smoothly; on release, the column glides into place.

Column order is saved, and temporarily hidden columns return to their saved position when re-enabled. Transitions follow the **Interface animations** setting and snap immediately when animations are off.

## Column Widths

**Automatic widths** is enabled by default, sizing columns from headers and content (numeric columns reserve room for typical values, while text columns fit content and truncate long outliers with an ellipsis whose full text appears on hover); window titles are excluded from automatic width measurement.

Drag any header column divider to resize manually: while **Automatic widths** is on, only the dragged column is pinned (double-click its divider or choose **Auto-fit this column** to return it to automatic sizing); when **Automatic widths** is off, all columns keep manual widths. **Full width** (off by default) stretches the **Name** column to fill any trailing space on the right, scrolling horizontally with **Name** pinned on the left when space runs out. **Restore default columns** resets column selection, order, Automatic widths, and Full width together.

## Optional Columns

The **Select columns** dialog organizes optional columns by category:

- **General**: Parent PID, Image name and path, Type, Description, Company, File version, Digital signature, Architecture, Elevated, Command line, Session ID, Start time, Running time, Child processes, Suspended, Efficiency mode, Power usage and Power usage trend, Peak threads.
- **CPU**: CPU time, Kernel CPU and User CPU usage, Context switches, Base priority.
- **Memory**: Working set and peak, Shared working set, Commit size and peak, Virtual address space and peak, Paged pool and Non-paged pool, Page faults and Hard faults, Memory priority.
- **Disk and I/O**: Total disk read/write bytes and request counts, Total I/O read/write/other bytes and operation counts, I/O priority.
- **Network**: Network send and receive.
- **GPU**: GPU engine and GPU memory usage.

Counter columns also have per-second rate variants. Kernel CPU and User CPU split the **CPU** column proportionally by kernel and user CPU time within the refresh interval; context switches count only currently live threads of the process.

### App Group Aggregation

App groups sum current resource counts as well as total CPU time, I/O bytes, and operation counts. Virtual address space, peak values, running time, and child process count apply to individual processes—expand the app group to view them.

Per-instance properties such as PID, Start time, Base priority, and status appear only on single-process rows; text fields such as Image path and Company show the shared value when all members match. Peaks, address-space ranges, and cumulative totals use neutral cell backgrounds.

Virtual address space includes both reserved and committed address ranges, so browsers and similar programs may reserve several terabytes; check **Commit size** for actual private committed memory.

### Power Usage

**Power usage** and **Power usage trend** in the **General** category correspond to the same-named columns in Windows Task Manager, rating estimated power draw across five levels—Very low, Low, Moderate, High, and Very high—with progressively deeper cell shading.

**Power usage** reflects the current sampling interval. **Power usage trend** reflects the average over roughly the last two minutes and appears about 10 seconds after the process or Argus starts.

App groups are rated by the sum of their members' estimates. Sorting orders by displayed level and breaks ties by name. For the estimation formula, see [Power usage estimation](metrics.md#power-usage-estimation).

## Details Pane

The **Details pane** is docked on the right side of the process list by default: it shows details for the selected row, or **This PC** hardware configuration when nothing is selected.

### Pane Visibility Modes

The Details pane button in the page bar cycles through three modes on click, or lets you pick directly on right-click:

| Mode | Button | Pane behavior |
| --- | --- | --- |
| **Always show** | Pane icon, accent color | Docked on the right; shows This PC when nothing is selected |
| **Show when a process is selected** | Pane icon with right arrow, accent color | Slides open when a process is clicked; slides closed when deselected or closed via the top-right close button |
| **Hide** | Pane icon | Hidden; pressing Enter or opening a process's details from another page shows the pane temporarily only while that process stays selected, sliding closed once another process is selected or selection clears without changing the button state |

The chosen mode is preserved across restarts. Drag the pane's left edge to resize it, or double-click the left edge to restore the default width.

### This PC

When no process is selected, the pane shows **This PC**: processor, memory, storage, network, graphics, and battery. Click any hardware item to jump to that device on the **Performance** page.

The show/hide toggle beside the **This PC** heading hides only the hardware list while keeping the tips section and remembering its state; it does not affect viewing process details when a process is selected. After you click the close button at the top right of the tips, they no longer appear.

Click **Copy PC specifications as text** to copy the current hardware specifications even when the list is hidden. When submitting a GitHub inaccurate-reading report, paste this into **Related hardware** (or **References & notes** in feature requests).

### Single Process Details

Selecting a single process first lists **Running services** (when hosted) and browser subprocess **Tasks** (such as multiple tabs, subframes, or extensions hosted by the process) beneath the charts, followed by these sections in order:

- **Process**: PID, parent process, child processes, start time, running time, user name, integrity, architecture, priority, I/O and memory priority, efficiency mode, suspended state, and session.
- **Resources**: Kernel and user CPU portions, context switches/s, private working set, working set, shared working set, commit size, virtual address space, paged and non-paged pool, page faults/s and hard faults/s; followed by disk read/write rates and ops/s, I/O total/read/write/other rates and ops/s, GPU and GPU memory, network, power usage and trend, threads, and handles. Working set, commit size, virtual address space, and threads include their peaks.
- **Totals**: CPU time (user and kernel), context switches, page faults and hard faults, and cumulative bytes and counts for disk read/write and I/O read/write/other.

The final three sections are **File location**, **Command line**, and **Version and signature**. The digital signature row shows the signer or why verification failed; if the selected program has not been verified yet, verification starts right away. All readings match the optional process columns described in **Select columns**; when disk readings are temporarily unavailable, hover to see the reason.

User name, integrity, and product name are queried on demand when a process is selected (including via right-click).

### App Group Details

Selecting an app group displays:

- CPU and memory curves for the group
- Combined resource totals (per-process fields such as peaks, virtual address space, child count, and running time are omitted)
- First started time
- Summed cumulative totals
- Member processes sorted by CPU (including browser subprocess task descriptions), plus file location

Click a member to inspect that individual process. Ending, changing priority, or toggling efficiency mode on an app group affects every member process of that group—including members hidden by search—without affecting separately launched instances on other rows, WebView2 processes started by that app, or other users' processes when grouped by user.

### Multi-Selection Details

When [multiple items are selected](#multi-select-and-batch-actions), the Details pane shows the count of selected items and processes, combined CPU and memory totals, the selected items sorted by CPU (click one to select it alone), and summed resource and cumulative totals.

**End all** at the bottom terminates all selected processes after confirmation. The top-right copy button copies details for every selected item, and the close button clears selection.

## Inspect Process

Choose **Advanced → Inspect process** from a single process's context menu, or click the inspect button in the Details pane, to open four read-only tabs:

- **Handles**: Handle value, object type, object name, and access mask.
- **Files**: Currently open disk-backed file handles, including directory handles, showing path, handle value, and access mask. NT paths convert to drive-letter or network paths when possible, keeping the raw path otherwise.
- **DLLs / modules**: Base address, image size, and full path of loaded modules.
- **Threads**: TID, start address, priority, NT state code, wait reason code, cumulative CPU time, and context switches.

Each tab reads once when opened or switched to. Click **Refresh** on the right of the tab bar to re-read, or **Copy** to export all rows on the current tab (hover icons for tooltips). Tables support resizing columns, selecting rows with arrow keys, scrolling, and hovering long text for full content. Numbers use regional formatting and tabular digits. The footer displays the entry count, and narrow windows scroll horizontally across columns.

Refreshing preserves manual column widths on the active tab. Updating results or switching tabs clears row selection, which can be restored with the arrow keys.

Thread CPU time is cumulative milliseconds, and wait reasons apply only while a thread is waiting; start addresses are not resolved to symbols or call stacks. The module list excludes DLLs mapped strictly as data files and modules already unloaded.

The **Files** tab scans File objects on demand and verifies disk file type without querying names on pipes or character devices. Each handle appears on its own row, so multiple handles to the same file produce multiple rows. An open handle does not imply an exclusive lock, nor is every memory-mapped file or loaded module guaranteed to appear here—check **DLLs / modules** for loaded modules.

## Inspect Process Copy Format and Limits

Copied output begins with a single-line JSON query metadata header, followed by tab-separated column headers and rows.

Inspection runs with Argus's current permissions without elevating or installing the service automatically. If the target has exited, permissions are insufficient, or some handle/module metadata fails to read, Argus keeps already-collected entries and marks the results as incomplete. Each query is capped at 10 seconds and 20,000 entries, returning partial results with a notice on timeout or limit.

## Copying

The copy button in the top-right corner of the Details pane (Ctrl+Shift+C) copies all listed pane contents as structured text grouped into sections such as `[Process]` and `[Resources]`, omitting unavailable fields.

When the process list has focus, Ctrl+C copies the selected item's name as shown in the Name column. With multiple items selected, names are placed one per line, and Ctrl+Shift+C separates each item's details with a blank line. If text is selected inside the Details pane or elsewhere, both shortcuts copy the highlighted text instead.

In a process's context menu, the **Copy** submenu copies Name, Image name, PID, Image path, Command line, Details, or the displayed value of the right-clicked column.

Lists on the Services, Startup, and Connections pages support the same copying shortcuts:

- Ctrl+C copies the text in the Name column.
- Ctrl+Shift+C or **Copy details** in the context menu copies each visible column as `Column: value`, skipping blank or unavailable cells.
- Right-clicking on a column also offers **Copy "Column"**.

## Query Delay and Faded Readings

When a process query takes longer than usual, the table keeps the last valid readings and dims readings older than 10 seconds without double-counting held values in curves or history; updates resume automatically once fresh readings arrive.

## Disk Read and Write Columns

**Disk read** and **Disk write** show each process's disk read and write rates separately, while **I/O** also includes network and device I/O. For how these counters are attributed, see [Disk read and write attribution](metrics.md#disk-read-and-write-attribution).

Windows 11 24H2 and later prefer standard process queries; earlier versions collect per-process disk data via the privileged service or administrator permissions. Cumulative disk bytes, request counts, and ops/s come from the same source. Privileged service versions 0.6.0 and earlier do not report request counts—click **Update service** in **Settings → Permissions → Privileged service** to enable them.

Idle processes show "0" and unavailable readings show "—" (hover for the reason). Table headers and app groups sum available readings and show "—" only when all readings are unavailable.

## GPU Column

The **GPU** column shows the percentage of time a process uses its busiest GPU engine; hover to see which engine, such as `GPU 0 - 3D`. App groups show their busiest aggregated engine; see [GPU metrics](metrics.md#gpu-metrics).

Dedicated and shared GPU memory reflect Windows-reported per-process resident usage, with unavailable readings shown as "—".

The GPU column tracks only GPUs listed on the Performance page. When no GPU is detected (such as a VM with only the Microsoft Basic Render Driver), the GPU column is hidden while keeping its selection state so it returns if a GPU appears.

## Network Column

When Argus runs as administrator, or when the privileged service is enabled with ETW available, the process table includes a **Network** column showing combined bytes sent and received per second per process (hover for separate send and receive rates).

When network collection is temporarily unavailable, the Network column is hidden while preserving its selection state. For rate units, see [Network rate units](metrics.md#network-rate-units).

## Priority and Efficiency Mode

> [!IMPORTANT]
> Modifying system processes or processes owned by other users requires enabling the [Privileged service](settings/permissions.md#privileged-service) or running Argus as administrator.

Right-click a process or app group and choose **Priority and cores** (shown as **Set priority** on processors where all cores share the same type). The **Process** tab opens by default; click tabs along the top to switch categories, or use ← and → with the keyboard, ↓ to enter options, Enter to apply, and Esc to return to the main menu:

- **Process**: **Realtime**, **High**, **Above normal**, **Normal**, **Below normal**, and **Low**. Setting Realtime asks for confirmation; with standard permissions, Windows downgrades Realtime to High and Argus notifies you.
- **I/O**: **Very low**, **Low**, and **Normal**. Lowering I/O priority schedules a process's disk reads and writes behind other programs, keeping foreground apps responsive during heavy background archiving, indexing, syncing, or downloads. High and Critical are reserved by Windows and cannot be set.
- **Memory**: **Very low**, **Low**, **Medium**, **Below normal**, and **Normal**. Under memory pressure, Windows reclaims pages from lower-priority processes first, useful for seldom-used background programs.
- **CPU cores**: Shown only on hybrid processors (with both performance and efficiency cores), offering **All cores**, **P-cores only**, and **E-cores only** (including LP E-cores). Argus sets default cores through Windows CPU Sets rather than hard thread affinity, making it friendlier to games and anti-cheat software that check affinity; thread-level CPU Sets chosen by the application itself take precedence. Custom sets configured by external tools appear as "Custom" and can be reset to the options above. Settings apply until the process exits.

Current I/O and memory priorities can also be inspected and sorted in the **I/O priority** and **Memory priority** columns.

**Efficiency mode** in the context menu matches Windows Task Manager, steering Windows to schedule the process on efficiency cores and lower clocks while lowering priority to Low; turning it off restores Normal priority. Processes in Efficiency mode display a leaf badge after their name.

Choose **Advanced → Add rule** to create a [rule](settings/rules.md) applied automatically whenever the program starts.

## Suspending and Resuming Processes

> [!WARNING]
> Confirm that a program can safely pause before suspending it: suspended windows stop responding, network connections may time out, and programs with anti-cheat or self-protection may fail.

**Suspend process** freezes all threads of a process until resumed, useful for temporarily pausing long renders, encodes, or builds. Argus asks for confirmation before suspending. Critical system processes, Desktop Window Manager (`dwm.exe`), Argus itself, and its privileged service cannot be suspended.

**Suspend process** applies only to running processes and **Resume process** only to suspended processes; if an app launches a new process while suspended, the menu offers both actions. Packaged apps suspended in the background by Windows (such as a minimized Calculator) also show as "Suspended" and are resumed by Windows itself, so these two items are omitted.

Actions respect current thread states: already-suspended processes are not suspended a second time, and resuming undoes one suspend level without resuming threads paused by the program itself or a debugger. Processes suspended multiple times by external tools may require resuming more than once.

## Open File Location

**Open file location** opens the folder containing the executable and selects the file, using Windows Explorer by default.

If another file manager is registered as the default folder handler (such as Directory Opus with Explorer replacement), Argus opens it there instead. Whether the file is pre-selected depends on the file manager; if not supported, the folder opens without selection. If the registered file manager was uninstalled or cannot be read, Argus falls back to Explorer.

When Argus runs as administrator, the file manager still launches with standard permissions.

## Window Actions

The Processes page can control foreground windows via the context menu and locate the owning process of any window on screen using the crosshair picker in the page bar.

### Window Context Menu

Right-clicking a foreground process that owns a taskbar window reveals the **Window** submenu. In Apps view, an app group with exactly one windowed member process also shows it; background processes, Windows system processes, and app groups with multiple independent windowed processes hide it.

The **Window** submenu offers **Bring to front** (restoring first if minimized), **Restore**, **Minimize**, **Maximize**, and **Close window** (sending a close message so the program can prompt to save); items matching the window's current state are disabled.

Window actions run with Argus's own permissions. Controlling an elevated process's window (restore, minimize, maximize, or close) requires running Argus as administrator.

### Window Rows

Right-clicking a window row in **Apps** view provides the same actions as the [Window context menu](#window-context-menu), plus **Copy title** (Ctrl+C). Double-clicking a window row or pressing Enter brings that window to the front; because a window row does not represent a process, pressing Delete or Alt+E does not end the process.

### Finding a Window's Process

To the left of **More actions** at the top right of the page bar is a crosshair button (**Find window’s process**), available on every page.

Press and drag the crosshair onto any window on screen: Argus temporarily drops behind other windows so it does not obstruct the target, and highlights the window under the pointer. Releasing the left mouse button switches to **Processes**, clears any active search, expands the target's group or parent, and selects the owning process. If the target is a hidden system process, **Hide system processes** turns off automatically. Press Esc or right-click while dragging to cancel.

Packaged app (MSIX) windows and unresponsive windows resolve to their actual application process rather than a host or Desktop Window Manager.

## Memory Dumps and Debugging

Right-click a single process and choose **Advanced → Create memory dump file** or **Advanced → Debug**. In Apps view, expand an app group first to right-click an individual process.

### Creating a Memory Dump File

Like Windows Task Manager, **Create memory dump file** writes the process's full memory, threads, and modules to the temporary folder (`%TEMP%`). The file is named after the image name plus `.DMP`, or `Name (2).DMP`, `Name (3).DMP`, and so on if a file already exists.

Argus snapshots the process first and writes from the snapshot so the process pauses only briefly; if snapshotting is unavailable, it dumps directly while keeping the process paused during the write. Snapshot-based dumps also include handles and their types (without handle names).

A notification tracks progress and displays the final path on completion, with **Open file location** to highlight the dump file; see [Open file location](#open-file-location). Dumps of large processes can reach several gigabytes and take seconds to minutes.

Local Security Authority (`lsass.exe`) holds sign-in credentials and reading its memory triggers security alerts, so dumping it is disabled.

### Debugging

**Debug** appears when a just-in-time debugger is registered on the system (for example, after installing Visual Studio or registering WinDbg with `windbg -I`). The debugger is read from the `Debugger` value under `HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion\AeDebug`.

> [!CAUTION]
> Save the program's work before debugging: the process may pause during debugging and exit when debugging ends, losing unsaved data.

After confirmation, Argus launches the registered debugger attached to the process. Critical system processes, Desktop Window Manager (`dwm.exe`), and Argus's privileged service cannot be debugged.

### Required Permissions

Both actions execute with Argus's own permissions and do not go through the privileged service:

- With standard permissions (even with the privileged service enabled), you can only dump or debug non-elevated processes in the current account.
- Running as administrator also allows dumping or debugging other users' processes, system service processes, and elevated processes.
- Protected processes cannot be dumped or debugged even as administrator, including `csrss.exe`, Microsoft Defender processes, and certain `svchost.exe` instances hosting services like AppIDSvc.

## Resource Leak Alerts

Every 30 seconds, Argus records each process's handle count, live child process count, and CPU time for the last 60 minutes to flag three potential leaks:

- **Handle leak**: A process holds over 100,000 handles (excluding the System process), or after 10 minutes of observation its handle floor keeps climbing by at least 1,000 handles and at least 50% of its starting value. One-time spikes such as opening many windows do not trigger it.
- **Piling children**: A process's live child count climbs steadily during observation, gaining at least 10 children and currently holding at least 15.
- **Leftover process**: More than 5 processes of the same program have an exited parent and have used no CPU for at least 10 minutes. Processes with taskbar windows and Windows components are excluded.

Detection starts when Argus launches; the two growth-based checks require at least 10 minutes of observation.

### Badges and Explanations

When an issue is detected, an amber badge with the alert count appears beside the process count in the Name header. Click the badge to list all flagged processes and jump directly to any of them.

Flagged processes show a "Handle leak", "Piling children", or "Leftover process" tag after their name (hover for evidence), and handle-leak processes also highlight their handle count in amber. Selecting a flagged process displays the evidence, recent trend, and suggested actions at the top of the Details pane.

### Ignoring Alerts

Click **Ignore this program** in the Details pane to stop alerting on that program (matched by executable path); the resulting toast lets you undo. In **Settings → Language and appearance → Resource leak alerts**, you can turn off all alerts or restore ignored programs.
