# History

The History page displays recorded CPU, memory, disk, network, GPU, and battery readings while Argus runs, along with the busiest processes at each moment. This page explains what is recorded, chart and process-table controls, storage location and retention policies, file formats, and process observation.

## Recorded Data

While Argus runs, it records one frame every 5 seconds containing the average of samples collected during those 5 seconds:

- **Processor**: CPU utilization (plus peak sample), kernel time, clock speed, package power, and temperature; CPU core voltage and motherboard fan speeds are read via the privileged service.
- **Memory and system**: Memory in use, committed, cached, compressed, paged and non-paged pool, plus process, thread, and handle counts.
- **Storage and network**: Total disk read and write plus per-disk read/write, active time, average response time, and temperature; total network receive and send plus per-adapter receive/send. If any disk is missing a directional counter, the total for that direction is recorded as unknown.
- **Graphics and battery**: Busiest GPU engine plus per-GPU utilization, dedicated and shared GPU memory, temperature, power, and clock; battery charge (average across batteries), charge/discharge power (sum across batteries), voltage, and temperature.
- **Processes**: Top processes by CPU, memory, I/O, disk, GPU, and network, recording CPU, private working set, I/O, disk read/write, GPU (plus per-GPU utilization on multi-GPU systems), dedicated GPU memory, network, power usage, threads, and handles.

About 20 processes are recorded per frame by default, configurable in Settings to about 40 or all active processes. Per-process network traffic is recorded whenever local or privileged-service collection is available.

Metrics not provided by hardware are not recorded and never stored as zero. Aside from system totals, individual metric groups can be disabled under **Recorded data** in **Settings → Data and history**. Every individual sample from the last 10 minutes is also kept in memory.

Recording continues normally when the window is minimized or hidden in the tray; for behavior while updates are paused, see [Pausing updates](README.md#pausing-updates). If the minimized or tray refresh interval is longer than 5 seconds, history records at that interval; while the Desktop monitor or Taskbar monitor is visible, sampling and recording follow **Refresh rate**.

If the system clock moves backward, system history keeps previously recorded frames and resumes writing once time catches up to the end of the existing record.

## Charts

By default, the chart displays one CPU lane, overlaying CPU temperature on the right axis when recorded. The sections below cover metric pills, lanes, time ranges, live tracking, and the process table.

<picture>
<source media="(prefers-color-scheme: dark)" srcset="../../docs/images/guide/history-en-dark.png">
<img src="../../docs/images/guide/history-en-light.png" alt="History page: below the metric pills, the chart displays second-by-second CPU utilization over the last 5 minutes with CPU temperature overlaid on the right axis, followed by the time range selector, overview navigator bar, and process table listing recent processes with CPU, memory, disk, and network readings">
</picture>

### Metric Pills

Pills along the top show CPU, memory, disk, network, GPU (one per GPU on multi-GPU systems), and battery values at the inspected time. Values use fixed widths so pills never shift while hovering the chart. In narrow windows where pills with values do not fit on one row, pills show names only and overflow scrolls horizontally with the mouse wheel.

To place a metric onto a lane using pills:

- Click a pill to show that metric in the current lane.
- Click + on a pill to add a new lane for that metric.
- Drag a pill onto a lane's curve to overlay it on that lane, or drag between lanes / below the last lane to create a new lane.

### More Readings

**More readings** opens the metric picker listing all other metrics. The search box at the top filters by name, device, or group; the left sidebar groups metrics into Processor, Memory, Storage, Network, Graphics, Battery, and System with counts. Per-disk, per-adapter, and per-GPU readings appear under their device names, and readings requiring the privileged service show a shield icon. When kernel sensors are off or temporarily unavailable (such as when the privileged service is stopped) and the viewed range has no recorded data for those readings, the lane explains why and offers **Open permission settings**.

Click an item to show it in the current lane, or click + at the end of a row to add a new lane; use ↑ ↓ to navigate, Enter to select, and Esc to close. Clicking a lane's metric title, **Overlay**, or **Add lane** opens the same picker.

### Lanes

Click a lane title's metric name to switch its metric. **Overlay** adds a second metric on the right vertical axis (sharing the left axis when units match); adding or removing overlays fades curves and smoothly transitions axis scales. When no overlay is active or both share the left axis, the right axis mirrors the left axis ticks.

Drag the grip handle left of a lane title to reorder lanes: the lane follows the pointer while other lanes make room, snapping into the dashed drop slot on release. Drag dividers between lanes to resize lane heights. **Add lane** to the right of the metric pills adds a lane, and × at the right of a lane title removes it.

Lanes divide chart height proportionally down to a minimum of about 76 px. When too many lanes are open to fit, the lanes scroll vertically inside the chart while keeping the time axis and navigator bar visible. Scrolling the wheel over lane titles or axis labels scrolls lanes vertically, while scrolling over curves zooms.

Disk and network draw read (receive) as a solid line with fill and write (send) as a darker solid line of the same hue. Both can also be overlaid on another lane using the right axis without fill.

### Curves and Scales

Curves draw as step lines: each point stays horizontal across the interval it covers and steps at the start of the next point. At the 5-minute range, one point spans from one sample to the next; longer ranges use merged buckets.

The vertical axis rounds cleanly to the visible maximum. When the upper limit changes, curves, gridlines, and tick labels transition smoothly according to **Curve animations**.

When a point spans 10 seconds or more, a light shaded band shows the min-to-max range within that bucket (using peak samples for CPU's upper edge). The range band can be toggled in the page bar's **More actions** menu.

Unrecorded gaps appear with diagonal hatching and a label explaining the cause: sleep, shutdown or restart, Argus not running, or recording disabled. Curves break at hatched edges, extending the last value to the start of the gap. Brief gaps shorter than one merged bucket with data on both sides stay continuous without hatching.

### Time Ranges

Click the time-range button left of the navigator bar to open the dropdown: **5 minutes** (default), **3 hours**, **1 day**, **3 days**, and **Custom…**. Click to switch, or use ↑ ↓, Enter, and Esc; the active range is marked on the left in the accent color.

The navigator bar previews the current lane's curve across the full range, with a selection box marking the portion shown in the main chart. While live-tracking the full range, the box fills the navigator and new records stream in from the right. When zoomed in while tracking live, the main chart keeps the zoomed duration; resetting to the full range shows everything again.

Switching ranges waits until the new range's data is ready, then cross-fades the old and new curves and updates axis ticks. Opening the dropdown preloads preset ranges so switching back is instant.

At 5 minutes, each point is a single sample. Longer ranges aggregate into 1-second to 6-hour buckets aligned to clock boundaries based on chart width, so curve shapes stay stable as time advances.

#### Custom Range

**Custom…** opens the **Custom time range** dialog. Preset ranges (5 minutes through 30 days, All, Today, Yesterday) appear on the left and apply immediately on click; in narrow windows they move above the calendar.

The calendar displays one month at a time, with a thin bar under each day showing how much of that day has recorded data. Click one day to select it, then click a later day to select the full span between them; double-click a day to view that day immediately.

You can also type start and end timestamps directly, such as `2026/11/19 16:40`. Checking **Follow latest when ending at current time** pins the start time while advancing the end time with the clock. Click **Apply** or press Enter to confirm, or click **Cancel** / press Esc to keep the previous range.

#### 30-Day Overview and Events

Expanding **Show 30-day overview and events** adds an events column on the right (scrolling internally when long) and an hourly 30-day heatmap below the calendar for CPU, GPU, memory usage, CPU temperature, or network receive. In narrow windows, events move below the heatmap.

Drag across the heatmap to select a time span, or click a date to select the full day. Skipped hours at the start of Daylight Saving Time stay blank, and repeated hours at the end of DST split into two cells so each can be selected separately.

Detected events for the selected dates include high CPU load, high CPU temperature, memory pressure, sustained high GPU load, heavy downloads, busy disk, and unrecorded gaps—showing duration, peak value, and top process. Click an event to select the time span around it.

### Following the Latest Readings

When the page bar displays **Live**, the chart tracks the latest readings. For ranges up to 15 minutes, curves glide continuously leftward; ranges up to 6 hours update every second, and longer ranges update every minute.

Longer ranges draw only completed buckets so an in-progress bucket's average does not bounce on every sample. As each bucket completes, the new segment draws smoothly from left to right transitioning from the previous bucket.

Zoom and pan controls:

- Mouse wheel over a curve zooms centered on the pointer's timestamp and pauses live tracking.
- Shift+wheel pans horizontally.
- `+` or `-` zooms while keeping the right edge pinned to latest when live.
- `0`, or double-clicking the chart or navigator, resets to the full range.
- Drag the navigator box or its edges to pan and zoom; panning always pauses live tracking and does not auto-resume when dragged back to the right edge.

Click **Back to latest**, right-click the chart, or press End to resume live tracking.

### Points and Ranges

Hovering places a vertical hairline under the pointer inside the hovered lane only, with dots marking each curve's value there. The tooltip shows the timestamp, readings, and the top 5 processes for that lane's metric (merged buckets show average and peak). On multi-GPU systems, per-GPU lanes rank processes by their usage on that specific GPU; older recordings without per-GPU breakdown list overall GPU usage with a note. While live, curves scroll beneath a stationary pointer while dots, values, and tooltips update live.

Single samples in the last 10 minutes are labeled by their actual spacing (such as "Per-second reading" or "Every 5 s reading") rather than as averages, even when minimized or tray intervals exceed 5 seconds.

The Process count lane instead lists the top 5 programs by instance count plus the count of remaining programs and their processes, taken from a frame in that moment or bucket (omitted in recordings from older versions). Metrics not composed of per-process totals—such as battery charge or temperature—do not list processes.

Clicking a single sample or frame pins the cursor in that lane only; clicking a merged bucket selects that bucket. Clicking the chart pauses live tracking at that position.

Drag across the chart to select a range and click **Zoom to selection** to fill the chart with it. Press ← → to step point by point (Shift for 10 points), or Home to jump to the earliest point on the chart. Press Esc or click × at the top of the cursor or beside the process table title to clear the cursor and selection.

When a range crosses a Daylight Saving Time transition, timestamps append UTC offsets; if a selection spans the transition, each end displays its own offset so repeated clock times during fall-back stay unambiguous.

### Process Table

The process table has two modes:

- **At this moment**: While live with no pinned cursor, lists currently running processes (top 40 groups) updated every second; with a pinned cursor or paused tracking, lists processes recorded in that moment's frame.
- **In range**: Lists processes across the selected range (or the visible chart span if no range is selected), showing average and peak CPU, peak memory, disk and network totals, average GPU, power usage, recorded duration, and a sparkline following the top lane's metric.

Same-named processes merge into one row; click to expand the top 4 instances plus a summary row for the rest.

When sorted by Name, rows group into **Apps**, **Background processes**, and **Windows processes** just like the Processes page, with counts and totals on each header, collapsible on click, and auto-expanded during search. Exited programs are grouped by the category Argus last observed for them (or Background processes if never seen live); clearing history clears these cached categories too.

The search box filters by name, and **Columns** chooses visible columns saved independently for each mode. Right-click a process to overlay its curve as a dashed line on matching lanes, or copy its name and PID. **Keyboard shortcuts** in the page bar's **More actions** menu lists all keyboard and mouse chart controls.

### Going to a Process

Double-clicking a single instance or choosing **Go to process** from its context menu jumps to the Processes page only if PID, name, and recorded creation time match a currently running instance (verified again at jump time).

Older recordings without creation times still display historical metrics but disable jumping. A creation time may fall within the frame's 5-second recording window, never after it.

## Storage Location and Retention Policy

Records are stored by default in `%LOCALAPPDATA%\dev.argus.taskmanager\history`, with one file set per UTC day. By default Argus keeps up to 30 days and 2 GB, enforcing whichever limit is reached first.

Records older than 7 days are compacted to one frame per minute, preserving averages, peaks, and top processes. On a development machine replaying a full day of 5-second frames (default metrics, with simulated process load and select sensors), compacted files take roughly 13% of their original size.

Storage location, retention limits, compaction age, and recorded metrics can all be customized in **Settings → Data and history**; see [Data and history](settings/data.md).

## File Format

History files use format v3, keyed by metric so adding new devices or readings requires no format changes; days compacted to 1-minute frames use v4.

v1 and v2 history files recorded by Argus versions prior to 0.6 are no longer read: those dates appear empty and are cleaned up once past the retention window. If today's file is in an old format, continued recording replaces today's old file with a new one.

> [!WARNING]
> Back up the history folder before downgrading to an older version of Argus: older versions cannot read v3 and v4 files and may overwrite today's file with an unsupported format.

Legacy backups can only be read by the older Argus version that created them.

## Process Observation

Right-click a process in the process list and choose **Watch process**, or click the watch button below **Deselect** in the Details pane, to start observing it and open the **Process observation** subpage in History. A toggle at the top of the History page switches between **System history** and **Process observation**.

### Observed Metrics

Even when the process does not appear in System history's top lists, Argus records its readings alongside the main sampler: private working set, private commit, working set, CPU, GPU, dedicated GPU memory, disk read/write, I/O read/write, network receive/send (when per-process network collection is active), threads, and handles.

Private working set is physical memory used exclusively by the process; working set also includes pages shareable with other processes; private commit is private committed virtual memory. Growth in private working set or working set alone does not prove a memory leak.

### Observation Charts

Charts match System history: metric pills, step curves and multiple lanes, right-axis overlays, hover tooltips, time range and navigator bar, live tracking, and smooth transitions. The default range is 5 minutes, with options for 1 hour, 3 hours, 1 day, or All.

The chart displays the selected launch instance with the newest readings on the right; once an instance exits, the chart stops at its last record and hides **Live**. Intervals lacking valid samples appear with diagonal hatching.

Below the chart, Argus lists the observed program (name, path, status, stop, and delete) and each of its launch instances; click an instance to display its recording in the chart.

### Program Identity

Observation reads the native image path from a verified handle of the chosen instance and tracks both that launch and subsequent launches from the exact same path; the UI display name is only a label and never determines identity.

Same-named executables in different folders are not merged. Path comparison preserves case-sensitive directory distinctions, does not promise to unify path aliases, and does not define binary versions by signature or hash.

Each confirmed instance holds a read-only query handle until exit, separating curves by PID and creation time. If a new instance's identity cannot be read temporarily, Argus shows the count of unconfirmed same-named instances and retries once per minute without splicing its data onto an older instance.

After all instances exit, observation waits for future launches until manually stopped. Each cycle records exited instances before admitting new ones; if more than 512 confirmed instances run concurrently, observation stops.

If the native image path cannot be read, observation degrades to tracking only the selected instance without matching other same-named processes, ending when that instance exits.

### Sampling and Gaps

Every sample from the last 10 minutes is kept in memory and labeled by actual sample spacing on hover (per-second when foreground sampling is 1 s, or at the active background rate). Older spans and curves reloaded after restarting Argus use on-disk records, typically one every ~5 seconds.

Intervals with invalid readings or interrupted sampling show as gaps, and newly launched instances do not inherit gaps from before they started. If the system clock moves backward, observation stops rather than splicing out-of-order timestamps.

Whether an instance has exited is determined by its held read-only query handle rather than its disappearance from the process list. If a sample misses valid readings for a still-live instance, that span is recorded as a gap; the instance status switches to "This instance exited" only after the handle confirms process termination.

### Observation File

Observation data is stored in a dedicated file `program-watch.v1.bin` capped at 7 days, 131,072 points, and roughly 20 MiB. Whichever limit is reached first evicts the oldest records, and expired record slots are zeroed.

Stopped recordings follow the same cleanup rules, and records that expire while Argus is closed are cleaned on next launch. Entries include sequence numbers and integrity checks so corrupted records are never plotted as readings. The instance list paginates at 256 items per page with controls to browse earlier or latest launches.

Observation is independent of System history: disabling System history does not stop an active Process observation. History storage totals in Settings include the observation file.

### Stopping and Deleting Recordings

**Stop recording** preserves collected data; **Delete recording** stops observation and removes the file. Delete any existing recording before starting a new one.

Exiting or restarting Argus does not automatically resume a previous observation; unfinished recordings are marked as interrupted. Unrecognized or damaged recordings can also be deleted. **Clear history** stops and deletes any active observation as well.
