# Data and history

This page describes the settings in the **Data and history** section on the Settings page: refresh rates, freeing memory when hidden, byte and network speed units, and history recording contents, retention limits, detail of older records, and storage location.

This section contains the following settings:

| Setting | Values | Effect |
| --- | --- | --- |
| Refresh rate | Every 0.5, 1 (default), 2, or 5 s | Foreground sampling interval |
| Refresh rate while minimized | Every 0.5, 1, 2, 5 (default), 10, or 30 s | Sampling interval while the window is minimized to the taskbar |
| Free memory when hidden | After 1, 10 (default), or 30 min, or Never | Releases UI caches and returns unused memory after the window stays hidden |
| Byte units | Traditional (default), Binary IEC, Decimal SI | Unit system used for byte-based values |
| Network speed unit | Bytes per second (default), bits per second | Unit used for network rates |
| Record history | On (default), Off | Records resource usage history |
| What to record | Individual toggles per reading category, all on by default | Readings and processes included in history |
| Retention limits | Time: 30 days (default); Space: 2 GB (default) | Maximum duration and disk space kept for history |
| Detail of older records | Keep all 5-second records, or merge after 7 days (default) or 30 days | Whether older records are merged into one frame per minute |
| Location | Default `%LOCALAPPDATA%\dev.argus.taskmanager\history` | Folder where history records are stored |

## Refresh intervals

A shorter **Refresh rate** updates readings more frequently at higher sampling cost. The refresh control in the status bar can switch intervals or pause UI updates; while paused, history and rules continue sampling every 5 seconds.

**Refresh rate while minimized** applies when the window is minimized to the taskbar. While minimized, the interface stops drawing and only sampling continues. Longer intervals reduce background cost, though rules can take up to one interval to apply to newly started programs, and intervals above 5 seconds record history more sparsely.

Once the window is closed to the background or hidden in the tray, sampling follows **Refresh rate in the tray** on the Components page instead; see [Closing the window and background refresh rate](../resident-mode.md#closing-the-window-and-background-refresh-rate). The description of each option states which window state it applies to.

While the desktop monitor or taskbar monitor is shown, sampling follows **Refresh rate**, and **Refresh rate while minimized** does not apply. When either monitor is active and this interval differs from **Refresh rate**, the dropdown appears dimmed (still selectable, taking effect once the monitors are turned off), and an expanded line beneath the description states which monitor is active and the actual sampling interval.

During system suspend, Argus pauses sampling, tray icon updates, and the taskbar monitor. On Modern Standby PCs, sampling pauses as soon as the display turns off. Dimming or locking alone leaves the interval unchanged. On other PCs, sampling, history, and rules continue at the usual interval even with the screen locked or off.

Open windows stop drawing while the screen is locked or off and show the latest readings immediately on unlock or wake. During Remote Desktop use, turning off the local screen does not interrupt sampling. If the screen is still off when the session disconnects, the Modern Standby pause resumes. Pauses leave gaps in history. Process rules resume checking new processes when sampling restarts.

### Intervals shorter than 5 seconds

Selecting a minimized or tray refresh rate shorter than 5 seconds takes effect immediately and expands a note beneath the description warning that background CPU usage and power draw will increase—especially on battery power.

**Refresh rate in the tray** is located on the [Components page](../resident-mode.md#components-page) and follows the same rules. Neither background interval is shown in the welcome guide.

### Notice when the interval was relaxed

When the window returns to the foreground from minimized or tray state after using a longer background sampling interval, Argus shows a one-time notice in the bottom-right corner offering **Adjust** and **Don't remind me** (configured separately for minimized and tray states).

## Free memory when hidden

When the window is minimized or hidden in the tray, Argus immediately releases renderer caches and shrinks decoded icons. After staying hidden for the selected duration, Argus further releases chart images, remaining decoded icons, component previews, and idle tray popups, returning unused memory to Windows. Choosing **Never** keeps these caches. Sampling, history recording, and rules keep running normally, and charts redraw when the window reopens.

## Byte and speed units

**Byte units** determines the units used for memory, storage capacity, transfer rates, and other byte-based amounts across the entire app:

- **Traditional**: `1 MB = 1024 KB`, matching Windows conventions.
- **Binary IEC**: `1 MiB = 1024 KiB`.
- **Decimal SI**: `1 MB = 1000 KB`, matching drive manufacturer ratings; multiplying a byte rate by 8 gives the exact bit rate.

Under Decimal SI, values sized in powers of 1024 are shown as their true decimal equivalents—for example, 16 GiB of memory displays as 17.2 GB, and a 2 GB retention limit displays as 2.1 GB; sector and cluster sizes display in bytes, such as 4096 B. Bit rates always count in multiples of 1000.

**Network speed unit** switches between bytes per second (MB/s, matching disk speeds) and bits per second (Mbps, matching network link speeds and broadband plans) across the entire app. The Network view on the Performance page always displays both.

## History recording contents

When **Record history** is turned off, **What to record** collapses while existing data continues to be cleaned up and merged under the retention limits. For viewing and interacting with history, see [History](../history.md).

Under **What to record**, system totals are always recorded. The following categories can be turned off individually: Processor extras, Sensors, Memory details, System counts, Each disk, Each network adapter, Each GPU, device and per-process NPU usage, Battery details, and per-process disk, network, and GPU memory readings.

Items that require the privileged service display a shield badge and begin recording once the service is available. **Processes per frame** can be set to About 20 (default), About 40, or All active processes. The bottom of the card estimates the size of a full day of continuous recording with the current selection.

## Retention limits and detail

**Retention limits** has two independent limits:

- **Time**: 7, 14, 30 (default), 90, 180 days, 1 year, or No limit.
- **Space**: 256 MB, 512 MB, 1 GB, 2 GB (default), 5 GB, 10 GB, or No limit.

When both are set, whichever limit is reached first applies; excess records are deleted oldest days first, while the current day's records are always kept. Lowering a limit requires confirmation. If both are set to No limit, history grows indefinitely and the card warns in red text.

> [!CAUTION]
> Once older records are merged, the original 5-second detail cannot be recovered.

**Detail of older records** can keep all 5-second records, or merge them into one frame per minute after 7 days or 30 days. Merged days retain each minute's average, peak, and busiest processes at roughly one quarter of the original size (or roughly two fifths when recording all active processes). Moving to an earlier merge threshold requires confirmation.

## Location

History is stored by default in `%LOCALAPPDATA%\dev.argus.taskmanager\history`, and the Settings page shows the active path. **Open** opens that folder in File Explorer.

Click **Change…** to pick an empty folder or an existing folder containing the `.argus-history` marker. If the chosen folder already contains other files, Argus uses an `Argus History` subfolder inside it; if that subfolder already contains files without the marker, choose another location.

When running as administrator, the chosen folder must also be writable by the current account with standard permissions: because both permission levels share the history location, launches with standard permissions write there too, so administrator-only folders such as those under Program Files cannot be selected.

When changing the location, you can choose whether to move existing records and process observations along with it; otherwise recording starts afresh in the new location. Moving follows these rules:

- The old and new locations cannot contain each other.
- Recording pauses during the move, and each day's records must move intact.
- If the destination already contains records for the same date or an observation with the same name, the original location is kept.
- Original files are cleaned up only after the destination copy is ready and the new setting is saved. Any files in the previous location that cannot be deleted remain as copies, and the completion notice reports their count and path so you can delete them manually.

When using a custom location, **Restore default** moves back to the default folder.

If history persistently fails to write to the configured location (for example, due to access denied or a full disk), a toast in the bottom-right corner warns that history is not being saved with a **Change location** button jumping here; this card also states the reason until writing recovers.

**Saved history** displays the space used by history, the date of the earliest record, and the breakdown across System readings, Processes, and Observations. **Clear** deletes all history records after confirmation and also clears saved [digital signature verification results](../processes.md#digital-signature-verification); results of verifications still in progress at that moment are not saved either. If the verification results file cannot be deleted, Argus reports that clearing failed, and you can click **Clear** again.
