# Processes

The Processes page lists running processes and lets you end individual processes or entire process trees, locate processes by picking a window on screen, control foreground windows, adjust priority and efficiency mode, suspend and resume processes, and create memory dumps or attach a debugger; selecting multiple items enables batch actions. This page explains the views, grouping, columns, details pane, and available actions.

For how each column's readings are calculated, see [Metrics](metrics.md).

<picture>
<source media="(prefers-color-scheme: dark)" srcset="../../docs/images/guide/processes-en-dark.png">
<img src="../../docs/images/guide/processes-en-light.png" alt="Processes page in Tree view: expanded Windows Explorer lists child processes including Paint, Calculator, and Microsoft Edge; with Microsoft Edge selected, the Details pane on the right displays its CPU and memory curves, PID, parent process, user, integrity level, and priority">
</picture>

## Three Views

The Processes page provides three views switched from the page bar: **Apps** merges multiple processes of the same program into one row, **Tree** arranges processes by parent-child hierarchy, and **List** shows a flat list of all processes. Columns such as CPU, Memory, I/O, and GPU are sortable, and search works in all three views.

Even when the overview band is set to **Always show**, the Processes page reserves space for the table header, a group header, and at least one process row. If remaining height is insufficient, the overview band temporarily collapses and restores automatically when the window grows.

Short and narrow windows switch to a compact page bar, and also do so whenever the regular page bar would leave less than one row of height for the table. The view switcher, system-process filter, and details-pane controls move into **More actions → Processes**, and return to the page bar once the window is larger.

### Apps

The **Apps** view groups processes by executable path, so programs with the same filename in different folders appear separately. WebView2 child processes launched by other apps are grouped by host and runtime instance; expand a group to inspect renderer, GPU, network, and other roles, or search by host name.

Service hosts (`svchost.exe`) display the services they host. For other processes whose host is not recognized, check parent-child relationships in **Tree** view.

### Tree

**Tree** view collapses all branches by default. To expand or collapse an individual branch:

- Click the arrow to the left of a parent process, or double-click the parent process.
- Press ← or →.
- Choose **Expand** or **Collapse** from the context menu.

Right-click any column header (Name, CPU, and so on) to choose **Expand all** or **Collapse all**.

Expanded states are kept for the current session and reset to collapsed on restart; newly appearing branches start collapsed. While searching, ancestors of matching processes expand automatically and manual collapsing is temporarily disabled; clearing the search restores the previous expanded state.

### Selecting Processes

Click an app or process in the list to select it, and click it again to deselect it. Double-clicking only expands or collapses rows with children—namely app groups and parent processes in Tree view.

When you click an already-selected parent or group row, Argus waits for the system double-click interval before deselecting it. Double-clicking to expand or collapse keeps the row selected so the Details pane does not collapse or switch back to This PC.

## Multi-Select and Batch Actions

You can select multiple apps or processes at once to end them, change their priority, or copy their information in one step. Multi-select works in all three views; category headers are excluded from selection.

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

- **End N selected processes**: Ends all selected processes after confirmation; Delete or Alt+E also works, and Shift+Delete skips confirmation.
- **Set priority**, **I/O priority**, **Memory priority**, and **Efficiency mode**: If all selected processes share the same value, that value is checked in the menu. Setting **Realtime** asks for confirmation first.
- **Suspend process** and **Resume process**: Apply to the running and suspended processes in the selection respectively; see [Suspending and resuming processes](#suspending-and-resuming-processes).
- **Copy**: Name, image name, PID, image path, or details, one item per line; right-clicking on a specific column also offers copying that column's displayed value for each selected item.

Selecting an app group targets every process in that group; if both a group and its member processes are selected, each process is counted once. End process tree, Create memory dump file, Debug, Add rule, and Watch process are available only for a single process; Window actions are available only for a single process with a taskbar window (or an app group containing a single windowed process).

Right-clicking an unselected item selects only that item and opens its context menu.

## Name Display and Grouping

In all three views, the **Name** column prefers the app name or file description with the executable filename as secondary text, while the **Image name** column always shows the executable filename. When an app group is expanded, child processes keep their executable filenames so members are easy to distinguish.

Packaged apps (MSIX) display their app name in the Windows display language just like Windows Task Manager (for example, "Terminal"). Helper processes started by packaged apps (such as Console Host or background task hosts) keep their own descriptions.

### Apps, Background Processes, and Windows Processes

When sorted by Name, the Apps and List views divide processes into three categories:

- **Apps**: Programs that own a taskbar window.
- **Background processes**: Other programs that are neither Apps nor Windows processes.
- **Windows processes**: Remaining processes in system directories with Windows component version metadata, plus kernel system processes.

Each category header shows its item count and resource totals; click the header to collapse or expand it. The count reflects top-level visible entries under the current filter (expanding child rows does not increase the count), and empty categories are hidden.

Sorting by numeric columns such as CPU or Memory uses a global sort across all processes so the heaviest consumers always appear at the top. Grouping is for readability only—always verify a process's purpose before ending it.

### Collapsing Groups

Category collapse states are preserved across restarts. Pressing ← on a top-level item moves focus to its category header.

During search, all matching items are shown and categories cannot be collapsed; clearing the search restores previous collapse states. Jumping to a process from Services, Connections, or another page automatically expands its category.

### Group Colors and Indicators

Categories and user groups are color-coded: **Apps** is blue, **Background processes** is rose, **Windows processes** and **System** are slate gray, and non-System user groups cycle through teal, lime, and indigo. Group headers carry a matching light tint, category headers show a color bar on the left, the count badge and trailing rule use the same color, and user headers color their avatar accordingly.

While scrolling, the current group's header stays pinned below the table header with its count and totals until the next group's header pushes it out; when grouping by user, the user header and category header stack together. Clicking a pinned header collapses that group as well.

Thin color segments along the outer edge of the scrollbar mark each group's position and span, with the group at the top of the viewport shaded darker. While scrolling, a pill beside the scrollbar thumb shows the current group and position (such as `Windows processes 23 / 56`, or `User · Category` when grouped by user), fading out 1 second after scrolling stops.

## Sorting Rules

When sorting by Name, Chinese locales sort Chinese characters by pinyin before Latin letters, while English locales sort Latin letters first; embedded numbers compare numerically, ignoring case and diacritics. Text columns on the Services, Startup, and Connections pages follow the same rules.

Clearing the active sort column returns the process list to ascending Name order.

## Sorting Paused

While the pointer rests over the process list, or while a context menu or confirmation dialog is open, row positions stay frozen while resource readings continue updating. Expanding or collapsing groups or child processes inserts the revealed rows under their parent without shifting other rows. Newly started processes appear immediately after the peer entry that precedes them in the current sort order, without intruding between another app's processes or another process's children. When a process changes category (for example, opens its first window) or when user grouping turns on, it moves under its proper category or user. Moving the pointer away or closing the menu or dialog resumes sorting.

Whenever row order diverges from the active sort, the sort column's arrow changes to an accent-colored pause icon. When caused by hovering, the status bar also shows "Sorting paused" with a tooltip explanation.

Disabling **Pause sorting while hovering** in **Settings → Language and appearance** lets rows re-sort live as readings change, though row order still stays frozen while a context menu or confirmation dialog is open.

## Search and Filtering

When the process list, a button, or empty space on the Processes page has focus, typing letters or digits appends directly to the search box. Press ↓ to return to the list, or Esc to clear the search and return to your previous position.

With an IME (such as Chinese input), composition starts on the first keystroke and filters the list once text is committed; Enter, arrow keys, and Esc during composition are handled by the IME.

While the list is filtered, the table border, header, and search box highlight in the accent color, and a funnel icon appears before the process count in the Name column header with a tooltip. Starting a filter triggers a single border glow pulse, respecting **Interface animations**.

## Hiding System Processes

The Processes page bar provides a **Hide system processes** button (off by default, highlighted in the accent color when active). The button shows an icon only, with a tooltip on hover. The Connections page has its own toggle saved separately; on Processes, it applies to Apps, Tree, and List views alike.

Hiding affects only the displayed list—the overview band, data collection, history, and rules continue tracking all processes. When enabled on Processes, the count above the Name header displays as `607 processes (27 hidden)`, showing total processes first and hidden count in parentheses.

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

Signing out the current user behaves like signing out from the **Start** menu—programs can prompt to save and Argus exits with the session. Signing out another user requires administrator permissions and is available only when Argus runs as administrator; otherwise it is disabled and labeled "Requires administrator". The **System** group can only be collapsed or expanded.

## Choosing Process Columns

Right-click the process table header to open the column menu. The upper section acts on the clicked column: sort ascending or descending, hide the column (except Name), and **Auto-size this column**. The lower section offers **Select columns**, **Auto-fit width**, **Full width**, and **Restore default columns**.

To show or hide other columns:

1. Right-click the table header.
2. Click **Select columns**.
3. Choose the columns to display in the dialog and click **OK**.

### Select Columns Dialog

The left side lists properties and descriptions grouped by category. You can filter by category or search by column name or description; **Select all** and **Clear** beside a category header apply to the currently listed properties in that category.

The **Display order** list on the right shows selected columns in table order. Drag an item to reorder it (it lifts under the pointer while other items make room), or hover to move it up, move it down, or remove it.

Click **OK** to apply and save changes, or **Cancel** / Esc to keep previous settings. The **Name** column stays fixed at the front. Selected columns are shared across Apps, Tree, and List views and preserved across restarts.

### Column Order

Drag column headers directly in the table to reorder them; the **Name** column stays pinned on the far left. While dragging, the entire column follows the pointer, swapping as soon as it crosses a neighbor's midpoint while other columns slide aside smoothly; on release, the column glides into place.

Column order is saved, and temporarily hidden columns return to their saved position when re-enabled. Transitions follow the **Interface animations** setting and snap immediately when animations are off.

## Column Widths

**Auto-fit width** is enabled by default: widths are computed from headers, summary totals, row contents, and font size so each column takes only the space it needs, leaving any extra width on the right edge of the table.

Width changes animate smoothly according to **Interface animations**. Resizing the window updates widths directly; changing font size or display language recalculates widths.

### Numeric and Text Columns

Numeric columns (percentages, memory, rates, and so on) and their summaries reserve width for typical maximum values in their format, so they start near their final width and do not jitter as values change. They grow only, in 8 px increments.

Text columns (Name, Image path, Description, and so on) are measured across all processes, including collapsed groups and rows hidden by search, so scrolling, expanding/collapsing groups, or searching never shifts column widths.

When table width is tight, text columns size to fit most processes completely (at least 95% of rows), truncating unusually long outliers with an ellipsis (hover to read the full text). When width is plentiful, text columns expand to fit all content completely. Text columns narrow only after content shrinks by more than one step to avoid oscillation.

In the **Name** column, the executable filename truncates before the process name; efficiency mode, suspended, resource leak, and pin badges stay right after the text.

### Manual Column Resizing

Hovering over a header column divider displays an accent vertical line and, after a brief pause, the tooltip "Drag to resize; double-click to auto-fit". While dragging, the line extends to the bottom of the list and headers do not show hover highlights or tooltips.

With **Auto-fit width** on, dragging a column divider pins only that column to the dragged width so it stops resizing with content. Columns to its right shift accordingly, while all other columns continue auto-fitting.

Double-click a manually resized column's divider, or choose **Auto-size this column** from the header menu, to return it to auto-fit. Columns already using auto-fit disable that menu item.

When **Auto-fit width** is off, all columns use manual widths and dragging saves the new width immediately. Double-clicking a divider or choosing **Auto-size this column** sizes that column to fit its header and currently listed rows completely.

When a column returns to auto-fit or fits to content, the entire column flashes an accent highlight that fades out with the width transition.

Toggling **Auto-fit width** follows these rules:

- Turning it off for the first time, or after **Restore default columns**, keeps the currently displayed widths and saves them as manual widths.
- Turning it back on returns all columns—including previously dragged ones—to auto-fit, while keeping saved manual widths intact.
- Turning it off again later restores the saved manual widths rather than the widths displayed just before toggling.

### Full Width and Horizontal Scrolling

**Full width** is off by default and available while Auto-fit width is on: it stretches the **Name** column to fill the table with no trailing gap, unless Name has been manually resized.

When columns exceed available width, scroll horizontally while keeping the **Name** column pinned on the left. Horizontal wheel, Shift+wheel, and clicking the scrollbar track animate smoothly according to **Interface animations**.

**Restore default columns** resets column selection, order, Auto-fit width, and Full width together.

## Optional Columns

The **Select columns** dialog organizes optional columns by category:

- **General**: Parent PID, Image name, Image path, Description, Company, File version, Architecture, Elevated, Command line, Session ID, Start time, Run time, Child processes, Status, Power usage and Power usage trend, Peak threads.
- **CPU**: Total CPU time, Kernel CPU and User CPU usage, Context switches, Priority.
- **Memory**: Working set and peak, Shared working set, Commit size and peak, Virtual size and peak, Paged pool and Non-paged pool, Page faults and Hard faults, Memory priority.
- **Disk & I/O**: Total disk read/write bytes and request counts, Total I/O read/write/other bytes and operation counts, I/O priority.
- **Network**: Network send and receive.
- **GPU**: GPU engine and GPU memory usage.

Counter columns also have per-second rate variants. Kernel CPU and User CPU split the **CPU** column proportionally by kernel and user CPU time within the refresh interval; context switches count only currently live threads of the process.

### App Group Aggregation

App groups sum current resource counts as well as total CPU time, I/O bytes, and operation counts. Virtual size, peak values, run time, and child process count apply to individual processes—expand the app group to view them.

Per-instance properties such as PID, Start time, Priority, and Status appear only on single-process rows; text fields such as Image path and Company show the shared value when all members match. Peaks, address-space ranges, and cumulative totals use neutral cell backgrounds.

Virtual size includes both reserved and committed address space, so browsers and similar programs may reserve several terabytes; check **Commit size** for actual private committed memory.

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
| **Hide** | Pane icon | Hidden; pressing Enter or opening a process's details from another page switches to **Always show** |

The chosen mode is preserved across restarts. Drag the pane's left edge to resize it, or double-click the left edge to restore the default width.

### This PC

When no process is selected, the pane shows **This PC**: processor, memory, storage, network, graphics, and battery. Click any hardware item to jump to that device on the **Performance** page.

The show/hide toggle beside the **This PC** heading hides only the hardware list while keeping the tips section and remembering its state; it does not affect viewing process details when a process is selected. Click the **Tips** heading to collapse or expand tips (also preserved across restarts).

Click **Copy specs as text** to copy the current hardware specifications even when the list is hidden. When submitting a GitHub inaccurate-reading report, paste this into **Related hardware** (or **References & notes** in feature requests).

### Single Process Details

Selecting a single process displays these sections in order:

- **Process**: PID, parent process, child processes, start time, run time, user, integrity level, architecture, priority, I/O and memory priority, efficiency mode, suspended state, and session.
- **Resources**: Kernel and user CPU portions, context switches/s, private working set, working set, shared working set, commit size, virtual size, paged and non-paged pool, page faults/s and hard faults/s; followed by disk read/write rates and requests/s, I/O total/read/write/other rates and ops/s, GPU and GPU memory, network, power usage and trend, threads, and handles. Working set, commit size, virtual size, and threads include their peaks.
- **Totals**: Total CPU time (user and kernel), context switches, page faults and hard faults, and cumulative bytes and counts for disk read/write and I/O read/write/other.

The final three sections are **File location**, **Command line**, and **File version**. All readings match the optional process columns described in **Select columns**; when disk readings are temporarily unavailable, hover to see the reason.

User, integrity level, and product name are queried on demand when a process is selected (including via right-click).

### App Group Details

Selecting an app group displays:

- CPU and memory curves for the group
- Combined resource totals (per-process fields such as peaks, virtual size, child count, and run time are omitted)
- Earliest start time
- Summed cumulative totals
- Member processes sorted by CPU, plus file location

Click a member to inspect that individual process. Ending, changing priority, or toggling efficiency mode on an app group affects every member process of that group—including members hidden by search—without affecting same-named programs at different paths, other WebView2 runtime instances, or other users' processes when grouped by user.

### Multi-Selection Details

When [multiple items are selected](#multi-select-and-batch-actions), the Details pane shows the count of selected items and processes, combined CPU and memory totals, the selected items sorted by CPU (click one to select it alone), and summed resource and cumulative totals.

**End all** at the bottom terminates all selected processes after confirmation. The top-right copy button copies details for every selected item, and the close button clears selection.

## Copying

The copy button in the top-right corner of the Details pane (Ctrl+Shift+C) copies all listed pane contents as structured text grouped into sections such as `[Process]` and `[Resources]`, omitting unavailable fields.

When the process list has focus, Ctrl+C copies the selected item's name as shown in the Name column. With multiple items selected, names are placed one per line, and Ctrl+Shift+C separates each item's details with a blank line. If text is selected inside the Details pane or elsewhere, both shortcuts copy the highlighted text instead.

In a process's context menu, the **Copy** submenu copies Name, Image name, PID, Image path, Command line, or Details. Right-clicking on a specific column also offers **Copy "Column"** (for example, **Copy "CPU"**) to copy that cell's displayed text. If any selected process exits while the menu is open, **Details** copies only items still visibly selected; if none remain, nothing is copied, the clipboard is untouched, and a notification states that the process instance information is no longer valid.

Lists on the Services, Startup, and Connections pages support the same copying shortcuts:

- Ctrl+C copies the text in the Name column.
- Ctrl+Shift+C or **Copy details** in the context menu copies each visible column as `Column: value`, skipping blank or unavailable cells.
- Right-clicking on a column also offers **Copy "Column"**.

## Query Delay and Faded Readings

If a process query takes longer than usual, the table keeps the last valid readings (hover for update status) and dims readings older than 10 seconds. Once fresh data arrives, values update automatically without double-counting held values in curves or history. System-wide and device readings continue updating independently.

On systems supporting lightweight process enumeration, the process list updates independently: even when full counter queries are slow, new processes appear and exited processes disappear promptly. New processes show "—" until their counters arrive, preserving selection when populated. Other systems fall back automatically to full snapshots.

End task, priority, and efficiency mode actions remain disabled until a process's identity is confirmed.

## Disk Read and Write Columns

**Disk read** and **Disk write** show each process's disk read and write rates separately, while **I/O** also includes network and device I/O. For how these counters are attributed, see [Disk read and write attribution](metrics.md#disk-read-and-write-attribution).

Windows 11 24H2 and later prefer standard process queries; earlier versions collect per-process disk data via the privileged service or administrator permissions. Cumulative disk bytes, request counts, and requests/s come from the same source. Privileged service versions 0.6.0 and earlier do not report request counts—click **Update service** in **Settings → Permissions → Privileged service** to enable them.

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

Right-click a process or an app group in Apps view for these options:

- **Set priority**: **Realtime**, **High**, **Above normal**, **Normal**, **Below normal**, and **Low**. Setting Realtime asks for confirmation; with standard permissions, Windows downgrades Realtime to High and Argus notifies you.
- **I/O priority**: **Very low**, **Low**, and **Normal**. Lowering I/O priority schedules a process's disk reads and writes behind other programs, keeping the desktop responsive during heavy background archiving, indexing, syncing, or downloads. High and Critical are reserved by Windows and cannot be set.
- **Memory priority**: **Very low**, **Low**, **Medium**, **Below normal**, and **Normal**. Under memory pressure, Windows reclaims pages from lower-priority processes first, making it useful for seldom-used background programs.
- **Efficiency mode**: Matches Windows Task Manager, steering Windows to schedule the process on efficiency cores and lower clocks while lowering priority to Low; turning it off restores Normal priority. Processes in Efficiency mode display a leaf badge after their name.
- **Suspend process** and **Resume process**: See [Suspending and resuming processes](#suspending-and-resuming-processes).
- **Add rule**: Creates a rule for the program so these settings apply automatically whenever it launches; see [Rules](settings/rules.md).

Current I/O and memory priorities can also be inspected and sorted in the **I/O priority** and **Memory priority** columns.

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

The Processes page can control foreground windows via the context menu and locate the owning process of any window on screen using the crosshair picker.

### Window Context Menu

Right-clicking a foreground process that owns a taskbar window reveals the **Window** submenu. In Apps view, an app group with exactly one windowed member process also shows it; background processes, Windows system processes, and app groups with multiple independent windowed processes hide it.

The **Window** submenu provides these actions (items matching the window's current state are disabled):

- **Bring to front**: Activates the window and brings it to the foreground, restoring it first if minimized.
- **Restore**: Restores a minimized or maximized window to normal size.
- **Minimize**: Minimizes the window to the taskbar.
- **Maximize**: Maximizes the window.
- **Close**: Sends a close message so the program can prompt to save unsaved work.

Window actions run with Argus's own permissions. Controlling an elevated process's window (restore, minimize, maximize, or close) requires running Argus as administrator.

### Finding a Window's Process

To the left of **More actions** at the top right of the page bar is a crosshair button (**Find window's process**), available on every page.

Press and drag the crosshair onto any window on screen: Argus temporarily drops behind other windows so it does not obstruct the target, and highlights the window under the pointer. Releasing the left mouse button switches to **Processes**, clears any active search, expands the target's group or parent, and selects the owning process. If the target is a hidden system process, **Hide system processes** turns off automatically. Press Esc or right-click while dragging to cancel.

Packaged app (MSIX) windows and unresponsive windows resolve to their actual application process rather than a host or Desktop Window Manager.

## Memory Dumps and Debugging

Right-clicking a single process offers **Create memory dump file** and **Debug**. In Apps view, expand an app group first to right-click an individual process.

### Creating a Memory Dump File

Like Windows Task Manager, **Create memory dump file** writes the process's full memory, threads, and modules to the temporary folder (`%TEMP%`). The file is named after the image name plus `.DMP`, or `Name (2).DMP`, `Name (3).DMP`, and so on if a file already exists.

Argus snapshots the process first and writes from the snapshot so the process pauses only briefly; if snapshotting is unavailable, it dumps directly while keeping the process paused during the write. Snapshot-based dumps also include handles and their types (without handle names).

A notification tracks progress and displays the final path on completion, with **Open file location** to highlight the dump file; see [Open file location](#open-file-location). Dumps of large processes can reach several gigabytes and take seconds to minutes.

Local Security Authority (`lsass.exe`) holds sign-in credentials and reading its memory triggers security alerts, so dumping it is disabled.

### Debugging

**Debug** appears in the context menu when a just-in-time debugger is registered on the system (for example, after installing Visual Studio or registering WinDbg with `windbg -I`). The debugger is read from the `Debugger` value under `HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion\AeDebug`.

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
- **Child process buildup**: A process's live child count climbs steadily during observation, gaining at least 10 children and currently holding at least 15.
- **Leftover processes**: More than 5 processes of the same program have an exited parent and have used no CPU for at least 10 minutes. Processes with taskbar windows and Windows components are excluded.

Detection starts when Argus launches; the two growth-based checks require at least 10 minutes of observation.

### Badges and Explanations

When an issue is detected, an amber badge with the alert count appears beside the process count in the Name header. Click the badge to list all flagged processes and jump directly to any of them.

Flagged processes show a "Handle leak", "Child buildup", or "Leftover" tag after their name (hover for evidence), and handle-leak processes also highlight their handle count in amber. Selecting a flagged process displays the evidence, recent trend, and suggested actions at the top of the Details pane.

### Ignoring Alerts

Click **Ignore this program** in the Details pane to stop alerting on that program (matched by executable path); the resulting toast lets you undo. In **Settings → Language and appearance → Resource leak alerts**, you can turn off all alerts or restore ignored programs.
