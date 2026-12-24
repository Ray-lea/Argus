# History

The History page displays recorded CPU, memory, disk, network, GPU, and battery readings while Argus runs, along with the busiest processes at each moment. This page explains what is recorded, chart and process-table controls, storage location and retention policies, file formats, and process observation.

## Recorded Data

While Argus runs, it records one frame every 5 seconds containing the average of samples collected during those 5 seconds:

- **Processor**: CPU utilization (plus peak sample), kernel time, clock speed, package power, and temperature; CPU core voltage and motherboard fan speeds are read via the privileged service.
- **Memory and system**: Memory in use, committed, cached, compressed, paged and non-paged pool, plus process, thread, and handle counts; memory temperature records the hottest module via the privileged service.
- **Storage and network**: Total disk read and write plus per-disk read/write, active time, average response time, and temperature; total network receive and send plus per-adapter receive/send. If any disk is missing a directional counter, the total for that direction is recorded as unknown.
- **Graphics and battery**: Busiest GPU engine plus per-GPU utilization, dedicated and shared GPU memory, temperature, power, and clock, along with hotspot and VRAM temperatures when reported by the driver; battery charge (average across batteries), charge/discharge power (sum across batteries), voltage, and temperature.
- **Processes**: Top processes by CPU, memory, I/O, disk, GPU, and network, recording CPU, private working set, I/O, disk read/write, GPU (plus per-GPU utilization on multi-GPU systems), dedicated GPU memory, network, power usage, threads, and handles.

About 20 processes are recorded per frame by default, configurable in Settings to about 40 or all active processes. Per-process network traffic is recorded whenever local or privileged-service collection is available.

Metrics not provided by hardware are not recorded and never stored as zero. Aside from system totals, individual metric groups can be disabled under **What to record** in **Settings → Data and history**. Every individual sample from the last 10 minutes is also kept in memory.

Recording continues normally when the window is minimized or hidden in the tray; for background intervals and monitor overrides, see [Refresh intervals](settings/data.md#refresh-intervals), and for behavior while updates are paused, see [Pausing updates](README.md#pausing-updates).

History stays empty while the system is suspended. On Modern Standby PCs, recording pauses from when the display turns off and resumes once the display is on and the system has resumed.

## Charts

By default, the chart displays one CPU lane, overlaying CPU temperature on the right axis when recorded. The sections below cover metric pills, lanes, time ranges, live tracking, and the process table.

<picture>
<source media="(prefers-color-scheme: dark)" srcset="../../docs/images/guide/history-en-dark.png">
<img src="../../docs/images/guide/history-en-light.png" alt="History page: below the metric pills, the chart displays second-by-second CPU utilization over the last 5 minutes with CPU temperature overlaid on the right axis, followed by the time range selector, overview navigator bar, and process table listing recent processes with CPU, memory, disk, and network readings">
</picture>

### Metric Pills

Pills along the top show CPU, memory, disk, network, GPU (one per GPU on multi-GPU systems), and battery values at the inspected time. GPU numbering matches the **Performance** page; if a GPU has been removed or cannot be matched, its recorded model name is shown. Values use fixed widths so pills never shift while hovering the chart. In narrow windows where pills with values do not fit on one row, pills show names only and overflow scrolls horizontally with the mouse wheel.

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

The vertical axis rounds cleanly to the visible maximum. When the upper limit changes, curves, gridlines, and tick labels transition smoothly according to **Chart animations**.

When a point spans 10 seconds or more, a light shaded band shows the min-to-max range within that bucket (using peak samples for CPU's upper edge). The range band can be toggled in the page bar's **More actions** menu.

Unrecorded gaps appear with diagonal hatching and a label explaining the cause: sleep, shutdown or restart, Argus not running, recording off, or unknown reason. Curves break at hatched edges, extending the last value to the start of the gap. Brief gaps shorter than one merged bucket with data on both sides stay continuous without hatching.

When background sampling runs every 10 or 30 seconds while the system stays awake with continuous records, those normal intervals are not marked as not running. Older records already compacted to 1-minute frames keep their original gap markers.

### Time Ranges

Click the time-range button left of the navigator bar to open the dropdown: **5 minutes** (default), **3 hours**, **1 day**, **3 days**, and **Custom…**. Click to switch, or use ↑ ↓, Enter, and Esc; the active range is marked on the left in the accent color.

The navigator bar previews the current lane's curve across the full range, with a selection box marking the portion shown in the main chart. While live-tracking the full range, the box fills the navigator and new records stream in from the right. When zoomed in while tracking live, the main chart keeps the zoomed duration; resetting to the full range shows everything again.

Switching ranges waits until the new range's data is ready, then cross-fades the old and new curves and updates axis ticks. Opening the dropdown preloads preset ranges so switching back is instant.

At 5 minutes, each point is a single sample. Longer ranges aggregate into 1-second to 6-hour buckets aligned to clock boundaries based on chart width, so curve shapes stay stable as time advances.

#### Custom Range

**Custom…** opens the **Custom time range** dialog. Preset ranges (5 minutes through 30 days, All, Today, Yesterday) appear on the left and apply immediately on click; in narrow windows they move above the calendar.

The calendar displays one month at a time, with a thin bar under each day showing how much of that day has recorded data. Click one day to select it, then click a later day to select the full span between them; double-click a day to view that day immediately.

You can also type start and end timestamps directly, such as `2026/11/19 16:40`. Checking **Follow the latest records when ending now** pins the start time while advancing the end time with the clock.

#### 30-Day Overview and Events

Expanding **Show the 30-day overview and events** adds an events column on the right (scrolling internally when long) and an hourly 30-day heatmap below the calendar for CPU, GPU, memory usage, CPU temperature, or network receive. In narrow windows, events move below the heatmap.

Drag across the heatmap to select a time span, or click a date to select the full day. Skipped hours at the start of Daylight Saving Time stay blank, and repeated hours at the end of DST split into two cells so each can be selected separately.

Detected events for the selected dates include high CPU load, high CPU temperature, memory pressure, sustained high GPU load, heavy downloads, busy disk, and unrecorded gaps—showing duration, peak value, and top process. Click an event to select the time span around it.

### Following the Latest Readings

When the page bar displays **Live**, the chart tracks the latest readings. For ranges up to 15 minutes, curves glide continuously leftward; ranges up to 6 hours update every second, and longer ranges update every minute.

Longer ranges draw only completed buckets so an in-progress bucket's average does not bounce on every sample. As each bucket completes, the new segment draws smoothly from left to right transitioning from the previous bucket.

Zoom and pan controls:

- Mouse wheel over a curve zooms centered on the pointer's timestamp and pauses live tracking. Two-finger vertical swipes on a touchpad zoom as well.
- Shift+wheel pans horizontally.
- Pinching with two fingers on a touchpad zooms centered between the fingers; two-finger horizontal swipes pan the curve along with the fingers. When the full range is already shown, horizontal swipes do not pause live tracking.
- `+` or `-` zooms while keeping the right edge pinned to latest when live.
- `0`, or double-clicking the chart or navigator, resets to the full range.
- Drag the navigator box or its edges to pan and zoom; panning always pauses live tracking and does not auto-resume when dragged back to the right edge.

Click **Back to latest**, right-click the chart, or press End to resume live tracking.

### Points and Ranges

Hovering places a vertical hairline under the pointer inside the hovered lane only, with dots marking each curve's value there. The tooltip shows the timestamp and readings, displaying average and peak for merged buckets. While live, curves scroll beneath a stationary pointer while dots, values, and tooltips update live.

When the primary metric is CPU utilization, memory in use, total disk read/write, total network send/receive, or GPU utilization, the tooltip lists the top 5 processes at that time. On multi-GPU systems, processes are ranked by their usage on that specific GPU; older recordings without per-GPU breakdown list usage across all GPUs with a note. Lanes such as compressed memory, temperature, or single-disk read/write omit the process list.

The **Dedicated GPU memory** lane plots the selected GPU's reading, while its hover list shows the top 5 programs by dedicated GPU memory in the recording. Each process uses the peak sum of its dedicated GPU memory across all GPUs in that frame or bucket, summing peaks for same-named processes (which may occur at different moments). Recordings without per-process dedicated GPU memory omit the list. The **Shared GPU memory** lane shows the recorded system reading only.

Single samples in the last 10 minutes are labeled by their actual spacing (such as "Per-second reading" or "Reading every 5 s") rather than as averages, even when minimized or tray intervals reach 5 seconds or more.

The Processes count lane lists the top 5 programs by instance count plus the count of remaining programs and their processes, taken from a frame in that moment or bucket (omitted in older recordings lacking this count).

Clicking a single sample or frame pins the cursor in that lane only; clicking a merged bucket selects that bucket. Clicking the chart pauses live tracking at that position.

Drag across the chart to select a range and click **Zoom to selection** to fill the chart with it. Press ← → to step point by point (Shift for 10 points), or Home to jump to the earliest point on the chart. Press Esc or click × at the top of the cursor or beside the process table title to clear the cursor and selection.

When a range crosses a Daylight Saving Time transition, timestamps append UTC offsets; if a selection spans the transition, each end displays its own offset so repeated clock times during fall-back stay unambiguous.

### Process Table

The process table has two modes:

- **Moment**: While live with no pinned cursor, lists currently running processes (top 40 groups) updated every second; with a pinned cursor or paused tracking, lists processes recorded in that moment's frame.
- **Range**: Lists processes across the selected range (or the visible chart span if no range is selected), showing average and peak CPU, peak memory, disk and network totals, average GPU, power usage, recorded duration, and a sparkline following the top lane's metric.

Same-named processes merge into one row; click to expand the top 4 instances plus a summary row for the rest. Press ↑ or ↓ to move the selection between rows of same-named processes, skipping group headers and expanded instances; Enter works like double-clicking, expanding or collapsing the row, or going to the Processes page when there is only one instance.

When the selected columns exceed the table width, a horizontal scrollbar appears at the bottom so headers and rows scroll together; Shift+wheel and horizontal touchpad scrolling also work.

When sorted by Name, rows group into **Apps**, **Background processes**, and **Windows processes** just like the Processes page, with counts and totals on each header, collapsible on click, and auto-expanded during search. Exited programs are grouped by the category Argus last observed for them (or Background processes if never seen live); clearing history clears these cached categories too.

Names are followed by "32-bit", "Unsigned", and "Invalid signature" marks, the same as the Processes page's [marks beside names](processes.md#marks-beside-names). **Moment** judges by running instances; in **Range** and with a pinned cursor, Argus likewise remembers by name what it last saw when the program was running, and hovering shows the explanation. For programs with the same name but different paths, the most recently seen one applies; clearing history clears this as well.

The search box filters by name (press Ctrl+F or / to focus, Esc to clear), and **Columns** chooses visible columns saved independently for each mode. Right-click a process to overlay its curve as a dashed line on matching lanes, or copy its name and PID. **Keyboard shortcuts** in the page bar's **More actions** menu lists all keyboard and mouse chart controls.

### Going to a Process

Double-clicking a single instance or choosing **Go to process** from its context menu jumps to the Processes page when PID, name, and creation time match a currently running instance; older recordings without creation times do not offer jumping.

## Storage Location and Retention Policy

History is stored by UTC day in `%LOCALAPPDATA%\dev.argus.taskmanager\history` by default, keeping up to 30 days and 2 GB and compacting records older than 7 days to one frame per minute. Storage location, retention limits, compaction age, and recorded metrics can all be adjusted in [Data and history](settings/data.md).

## File Format

History files written by Argus 0.6 and later are read directly, while older pre-0.6 formats are no longer read. For backup notes before downgrading to an older version, see [Upgrading from older versions and data](settings/updates.md#upgrading-from-older-versions-and-data); for binary layout and quantization details, see [History and process observation](../architecture/core/history.md).

## Process Observation

Right-click a process in the process list and choose **Watch process**, or click the watch button below **Deselect** in the Details pane, to start observing it and open the **Process observation** subpage in History. A toggle at the top of the History page switches between **System history** and **Process observation**.

### Observed Metrics

Even when the process does not appear in System history's top lists, Argus records its readings alongside the main sampler: private working set, private commit, working set, CPU, GPU, dedicated GPU memory, disk read/write, I/O read/write, network receive/send (when per-process network collection is active), threads, and handles.

Private working set is physical memory used exclusively by the process; working set also includes pages shareable with other processes; private commit is private committed memory.

### Observation Charts

Charts match System history: metric pills, step curves and multiple lanes, right-axis overlays, hover tooltips, time range and navigator bar, live tracking, and smooth transitions. The default range is 5 minutes, with options for 1 hour, 3 hours, 1 day, or All.

The chart displays the selected launch instance with the newest readings on the right; once an instance exits, the chart stops at its last record and hides **Live**. Intervals lacking valid samples appear with diagonal hatching.

Below the chart, Argus lists the observed program (name and its [marks](processes.md#marks-beside-names), path, status, stop, and delete) and each of its launch instances; click an instance to display its recording in the chart.

### Program Identity

Observation identifies a program by its full executable path, recording current and future launches from that same path without merging same-named executables in different folders; if the path cannot be read, only the selected instance is recorded until it exits. Once all instances exit, observation waits for future launches or manual stop.

### Sampling and Gaps

Every sample from the last 10 minutes is kept in memory, while older spans and sessions reloaded after a restart read on-disk records (typically one every ~5 seconds). Interrupted sampling or backward clock jumps appear as gaps.

### Observation File

Observation records are stored separately inside the history folder (independent of the top-processes history toggle, though counted toward total history size), keeping up to 7 days and 32 MiB before automatically evicting the oldest records; legacy observation files written by 0.8.0 upgrade automatically when opened. For storage layout and encoding details, see [Process observation](../architecture/core/history.md#process-observation).

### Stopping and Deleting Recordings

**Stop recording** preserves collected data; **Delete recording** stops observation and removes the file. Delete any existing recording before starting a new one.

Exiting or restarting Argus does not automatically resume a previous observation; unfinished recordings are marked as interrupted. Unrecognized or damaged recordings can also be deleted. **Clear history** stops and deletes any active observation as well.
