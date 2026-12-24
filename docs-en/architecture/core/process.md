# Process and system collection

This page describes process and system-wide sampling: process snapshots and additional counters, CPU usage and memory calculations, process names, icons, and grouping, as well as per-process GPU, VRAM, disk, network, and power readings and leak detection.

## Process snapshot

The process module is split into a platform-independent model (`process/model.rs`) and Windows collection implementations (`process/{rates,query,roster,handles,facts,on_demand}.rs`). `ProcessTracker` fetches all processes and threads in a single `SystemProcessInformation` call, computes CPU usage (see [CPU usage](#cpu-usage)) and I/O rates, and reuses row buffers in place via `last_rows.clone_from`.

On-demand queries reuse a thread-local aligned buffer from `nt.rs`. Buffers up to 2 MiB are kept for the thread's next query, matching the lower bound below which the sampling buffer does not shrink; buffers that grow beyond 2 MiB during a process spike shrink back to 512 KiB once the query finishes so that a thread that stops querying does not retain the extra memory. When suspending or resuming a process, the pre-check and confirmation polls read the process table back-to-back: `nt::ProcessQueries` lets those queries share the same buffer and only shrinks it under the same rule once the operation finishes, avoiding repeated reallocation when the process table is normally large.

`collector.rs` abstracts the four data-source ports—system, process, per-process GPU, and hardware—via `CollectorWith<S, P, G, H>`. On each sampling cycle, it reads per-process GPU counters first, then reads system counters and calls `ProcessSource::prefetch`. While the background thread queries processes, the sampling thread queries hardware. The process snapshot started after the GPU read completes is used to verify reading attribution; see [GPU usage](#gpu-usage).

It then collects the LUIDs of active GPUs into a `BusyGpuSet` for hardware sampling, attaches taskbar window flags and leak detection results, and finally merges single-socket integrated GPU readings in `SnapshotBuilder::seal` after external kernel sensors are populated.

`identity.rs` separates raw NT 100 ns timestamps (`NtBirthTicks`) from the millisecond values carried in snapshots (`ProcessBirthMs`, pass-through `i64`). `BirthTime` distinguishes pending (`Pending`), kernel boot (`KernelBoot`), and verified positive timestamps (`Verified(UnixBirthMs)`). After a burst of process exits, tracking tables and buffers automatically shrink their high-water capacities back down to match the current count.

### Query thread and waiting

`process/query.rs` (the `argus-process-query` thread) runs time-bounded native process queries, waiting at most 50 ms from `prefetch` on each sampling cycle. At most one query is in flight at a time. Regular sampling reuses a single aligned buffer. When a late result must be preserved until a new query completes, a second buffer is temporarily allocated; after one continuous minute without needing to retain a late result, the spare buffer is freed. Once the process count drops back down, the query thread also shrinks oversized buffers.

A successful reply that arrives late is picked up on the next sampling cycle. The clock and system cycle counts are stored alongside the raw reply so rates are computed over the actual elapsed interval between two captures.

While waiting, the last valid readings are retained, and hovering shows the update status. If valid readings have not been updated for more than 10 seconds, they are marked `stale` and dimmed. System, device, and independently collected GPU and network metrics continue updating.

Reused readings are flagged `sampleReused`. Process and app charts preserve the gap, and historical averages exclude reused counts.

### Lightweight roster

On systems that support `SystemBasicProcessInformation`, `process/roster.rs` (the `argus-process-roster` thread) updates each process's PID, parent PID, sequence number, and name, waiting at most 5 ms per sampling cycle. During decoding, it caches `Arc<str>` process names by `(pid, sequence)` and merges the row list in place; when this interface is unavailable, it automatically falls back to the full snapshot.

The roster detects PID reuse by sequence number. Counters from a full snapshot are merged using the sequence number of a verified handle; for restricted processes, the lightweight roster must confirm that the same instance was alive both before and after the query. Late snapshots neither resurrect exited rows nor transfer an old instance's counters to a new instance.

### Query handles and on-demand reads

`process/handles.rs` caches one lightweight query handle per running instance, verifying `GetProcessTimes` against `NtBirthTicks` when opening to guard against PID reuse. Handles are used to read efficiency mode, I/O and memory priorities, CPU sets on hybrid processors, and final cycle counts after a process exits; suspended processes are queried for the frozen flag (`frozen`) only when all of their threads are suspended. While the window is minimized or hidden to the system tray (`Collector::set_background(true)`), running instances whose priority and efficiency mode have already been read reuse their cached attributes, skipping per-process kernel queries during background polling.

On every process sample and whenever CPU sets are changed, the cache is checked against the active logical processor count. When the count changes, CPU sets are re-matched to core types by processor group and within-group index. If topology reads are incomplete or CPU set enumeration or matching fails, the stale mapping is disabled and retried after 5 seconds. Confirmed homogeneous processors skip per-process CPU set queries.

When the thread count in a full snapshot reaches zero, the handle is released immediately; a zero-thread record seen for the first time does not create a cached handle either. This ensures references held by the collector do not keep exited processes resident. The final slice of CPU and I/O counters before exit is still computed from that snapshot. Suspended processes retain their threads and query handles.

The command line, architecture, and elevation status needed by optional columns and the marks beside names (`argus_view_logic::name_marks`) are read on a separate thread in `process/facts.rs` by reopening the instance by `(pid, NtBirthTicks)`, keeping the sampling thread unblocked. Incomplete reads are retried up to twice, results are cached per instance, and queue capacity shrinks automatically after spikes.

### Program file digital signatures

`argus_core::signatures` determines by image path whether a program file is signed, for the marks beside names, the **Digital signature** column, and the details panel. `ProcessTracker` only looks up existing results and registers paths not yet verified; verification runs on a separate low-priority thread, `argus-signatures`. When the mark is off and the column is not shown, only the program selected in the details panel is verified.

Verification proceeds in this order:

- When the image is inside a registered app package, the publisher comes from the manifest without reading the file; Windows already verified the whole package at installation.
- The certificate table in the PE header is read. Files with a signature are verified offline by `WinVerifyTrust`, without checking revocation status or downloading missing issuer certificates.
- Files without an embedded signature are looked up in system catalog signatures by SHA-256 and then SHA-1 digest, and are recorded as unsigned only after confirming that no catalog lists them. Files larger than 16 MiB outside the Windows folder are not looked up, so the whole file is not read for this; when the catalogs cannot be queried (for example, the catalog service fails or the digest cannot be computed), no conclusion is drawn either. Both outcomes are recorded as `Unknown`, and no "Unsigned" mark appears after the name: files not looked up keep that result for the current run, while failed lookups are retried when a new process runs the file.

Verification that must read a whole file starts 15 seconds after startup and proceeds from smaller files to larger ones, pausing for as long as each check took after it; when processor usage exceeds 75%, it is deferred by up to 30 seconds. While reading, the thread is in Windows background mode, which lowers its disk and memory priority.

Results are judged still valid by the file's size, last write time, and change time (`LastWriteTime` and `ChangeTime` in `FILE_BASIC_INFO`). They are stored in `%LOCALAPPDATA%\<identifier>\signatures.json` with at most 4,096 entries, re-verified after 30 days. Expired, untrusted, and unconfirmed certificate results depend on this computer's certificates and clock, and undetermined results may differ next time; none of these are written to the file. At most 1,024 paths wait for verification.

When history is cleared, `SignatureStore::forget` empties known results and waiting and queued paths, and deletes the file along with its in-progress temporary copy `signatures.json.tmp`; the old file is not read again for the rest of the run. Verifications that started before the clear and finish after it are handed only to the caller at that time and are no longer recorded in the results or the file; processes still waiting for a result register again. When the file cannot be deleted, the clear command returns failure, and later saves overwrite the file with new results.

### New processes

When a new process appears before its full counters are available, it is marked `countersPending`: its identity is shown first while awaiting full counters. `ProcessTracker` caches an `instanceKey` once per running instance so the UI, selection, history, and process charts stay stably bound to the same row.

While the creation time is not yet confirmed, it is recorded as `ProcessBirthMs::PENDING` (`-1`), and process actions and rule applications are held off until it is verified.

History computes denominators from each process's missing-sample count, so rows with pending counters neither produce spurious zeros nor inflate other processes' averages; the file format remains compatible. System-wide thread and handle counts come directly from the existing `GetPerformanceInfo` call.

### Requests while updates are paused

While updates are paused, a refresh triggered by a process action remains pending until a native process query starts after the collector accepts the action. The request stays pending when receiving any of the following:

- Reused previous readings
- A query that started before the action and returned later
- A result that only updates the identity roster

Subsequent sampling keeps the existing interval and returns to the paused display once the new state is obtained.

## Additional process counters

Additional counters for process columns come from the same `SystemProcessInformation` call used for the process snapshot, adding no per-process system calls to sampling. `ProcessCounters` is inlined into `ProcessRow` (serialized as flat JSON fields); the UI reads it directly through the shared `Arc<Snapshot>` and matches process instances by PID and `ProcessBirthMs`.

The units for each counter are:

- User-mode and kernel-mode CPU times are converted from 100 ns units to milliseconds.
- Peak working set, virtual address space, and cumulative I/O remain in bytes.
- Page faults remain a raw count.

Virtual address space includes both reserved and committed ranges; both it and peak working set are shown per process. For structure fields and units, see [Windows process snapshots](https://learn.microsoft.com/en-us/windows/win32/api/winternl/nf-winternl-ntquerysysteminformation) and [memory counters](https://learn.microsoft.com/en-us/windows/win32/api/psapi/ns-psapi-process_memory_counters).

### Optional column counters

A second group of optional column counters comes from the same query and is stored in `ProcessExtra`:

- I/O read, write, and other operation counts and per-second rates
- Hard page faults, page faults per second, and hard faults per second
- Context switches (sum across existing threads; exited threads are excluded)
- Shared working set (working set minus private working set)
- Paged pool and non-paged pool
- Peak commit size, peak virtual address space, and peak thread count
- CPU usage split by the ratio of kernel-mode to user-mode time in the interval
- Child process count and uptime
- Cumulative disk bytes and disk read/write request counts

Per-second operation rates are rounded to the nearest integer; byte rates remain floored.

### On-demand emission

`ProcessExtra` is constructed on demand as `Option<Box<ProcessExtra>>` (`ExtraCounters`) to avoid allocating the extended struct for every process, computing child-process lineage, or inflating fixture serialization when no optional columns are shown. In historical measurements (i5-13500HX, release build, ~590 processes), attaching and serializing these fields for every process increased single-snapshot duration from ~8 ms to 11–14 ms.

Emission scope is determined as follows:

- When any of these columns is selected, emitted for every process.
- Otherwise, emitted only for the process (or members of the app group) shown in the details pane.
- When neither applies, not emitted at all.

The UI notifies the sampling thread via `Control::SetExtraCounters`. Rows without extended output have `extra` set to `None` and omit these keys when serialized to JSON; fixture deserialization likewise allocates `ProcessExtra` only when extended keys are present.

Cumulative values per instance are always maintained, so rates are immediately available on the first sample that enables emission. Adding a column or selecting a new process triggers an immediate sample subject to the minimum sampling interval; selecting a process while paused does not trigger a sample, avoiding list movement. Newly added members of an app group start emitting on the next sample.

## CPU usage

`cpu.rs` reads independent idle counters and cycle counters per processor group, validating the processor clock and native counter units, monotonicity, and denominators; on anomalies it re-establishes the baseline or falls back to time counters. Overall and per-logical-processor utilization prefer idle cycles, while per-process utilization uses cycle-count deltas. All of these queries run with standard permissions.

### Idle cycles

Overall and per-logical-processor utilization are computed from idle cycles (`cpu::cycle_usage`). Idle cycles take the idle-thread cycle delta from `SystemProcessorIdleCycleTimeInformation` and compare it against the same processor clock delta used for per-process usage. Each logical processor receives one share of the clock delta, covering the exact same interval as per-process usage.

Cycles are counted individually, so short bursts between clock ticks count as utilization. The idle loop itself (entering and exiting low-power states) counts as idle, matching Windows time counters.

Independent idle time (`SystemProcessorIdleInformation`) only counts time when the processor is halted as idle, counting the idle loop as utilization.

On a development machine (20 logical processors, Windows 11 26300) at 30–50% load, utilization from independent idle time averaged about 2 percentage points higher than Performance Monitor's `% Processor Time`, with single-second readings up to ~6 points higher—the more frequent the wakeups, the larger the over-report. After switching to idle cycles, the 30-second average matched `% Processor Time` (34.4%), and single-second readings no longer jittered with clock ticks.

When the processor clock fails the validation in [Per-process CPU usage](#per-process-cpu-usage), overall and per-logical-processor usage fall back to [Time counters](#time-counters).

### Time counters

Time counters use independent idle time together with total time deltas from `SystemProcessorPerformanceInformation`. Independent idle time avoids the issue on some systems where legacy `IdleTime` counts short bursts of work as idle.

Processors are paired by `(group, processor)`. Overall utilization sums raw times before converting to percentages, avoiding accumulation of per-core truncation error. When a source is missing, only paired readings from the same source are used; on counter resets or group changes, a new baseline is established.

If the independent idle query succeeds but its counter stops advancing while the legacy idle counter still advances, that processor falls back to the legacy idle delta for the current interval; if neither advances, it still reports 100% load. Once the independent counter resumes advancing, it is automatically used again, and fallback intervals are excluded from exact idle-ratio validation for per-process CPU.

Kernel utilization always comes from time counters, preserving the actual kernel runtime reported by Windows time counters rather than attributing the difference between new and legacy idle times to kernel work. Per-logical-processor kernel usage (`coreKernel`, in the same order as `cores`) comes from the same query and interval with no extra system calls.

Because independent idle counters and legacy counters can differ by one clock tick over short intervals, kernel utilization is capped at the final displayed utilization of that processor (or the overall total).

### Per-process CPU usage

Per-process utilization uses `SystemProcessInformation.CycleTime` deltas divided by the validated processor clock delta times the total number of logical processors in the machine. This denominator covers the entire sampling interval, including processes that started and exited during the interval.

This method is used only when all of the following conditions hold:

- Windows selects a QPC timebase without kernel transitions.
- Cycle units match either the independent idle counter or the complete native cycle total.
- Clock rate, counter monotonicity, sampling interval, and processor count pass validation.

When the timebase cannot be verified or a process's counter is invalid, CPU time deltas are used instead. Cumulative CPU time is taken directly from Windows user-mode and kernel-mode times.

## Memory

`system.rs` queries `SystemMemoryListInformation` with standard permissions to obtain modified pages, standby pages by priority, free pages, and zeroed pages. Memory composition is displayed using non-overlapping page lists, with cached equal to standby plus modified. When the query is unavailable, only the total is shown and the composition breakdown is left empty.

Compressed memory is queried with standard permissions via `MemCompressionInfoRequest` (version 3, Windows 10 and later) on `SystemStoreInformation`:

- Resident size comes from the working set of the Memory Compression process in the process list. The working set field in the response is 32-bit and wraps past 4 GiB.
- Stored data size is estimated from the store's compression ratio.

## Names, icons, and grouping

Metadata resolution is decoupled from sampling. When the resolver is busy or a shell extension hangs, pending executable paths are capped at 512 items and 4 MiB of text payload, and packaged apps at 64 items. Submissions use a non-blocking queue and are retried on subsequent samples once capacity frees up. Unresolved names and icons fall back to the process name and a generic icon.

### Image paths

`paths.rs` prefers `SystemProcessIdInformation` to retrieve image paths with standard permissions, then maps them to DOS paths. When a device mapping is missing, it queries the Win32 path with limited query access and caches drive-letter mappings verified by path suffix.

When a process refuses to be opened, a `GLOBALROOT` extended path is used for file APIs. Device-mapping query failures record the raw error code.

Paths are queried by PID. When `rates.rs` first sees a process in a snapshot, it opens that instance verified by creation time (`handles::open_instance`) and reads the path while holding the handle so the PID cannot be reassigned mid-read; if the instance has already exited (the PID no longer exists or belongs to another process), no path is read.

For processes that the current account cannot open (protected or access-denied) or whose creation time cannot be read after opening, it is impossible to confirm mid-read that the PID still belongs to that instance. Paths read by PID are staged in `path_candidates` and assigned to the instance only when a snapshot started after the read (usually the next one) still lists the same instance (same PID and creation time): because the instance existed in both snapshots, the PID could not have been reassigned during the read; if it is no longer listed, the candidate is discarded. As a result, the path, description, and icon of such processes appear one sample later.

### File descriptions and icons

`meta.rs` resolves display names, company names, and icons (PNG) on a background thread and caches them by path, avoiding repeated file reads on the sampling thread. For local unpackaged programs, it first looks up the Start menu display name in `shell:AppsFolder` through the known-folder mapping (including `Microsoft.Windows.Explorer` for `explorer.exe`), falling back to the executable's `FileDescription` when there is no match. Regular paths use shell icons; extended paths such as `GLOBALROOT` extract resources from the executable via `SHDefExtractIconW`. Windows components are identified by combining system component directories with version resources.

The cache checks for idle entries once a minute, reclaiming paths and package versions unused for more than 10 minutes along with their exclusive icons. Icons with identical content share a single PNG. Displayed snapshots hold references to their PNGs, so original icons remain visible while paused or hidden. Reclaimed icon IDs are never reused.

### Packaged apps

`package.rs` reads the AUMID, package full name, and localized display name of MSIX packages, uses the manifest's `Executable` entry to identify the app's main process, and checks `AppListEntry` under `VisualElements` to determine whether the app is listed in the Start menu; other processes keep their own file descriptions. When a new process appears, `process.rs` reads its package identity using the cached query handle (~5 µs each).

A process row's `app_id` is its AUMID, which the By app view uses to merge processes of the same app (`argus_view_logic::model::AppKeys`). AUMIDs unrecognized by the shell (dedicated identifiers used by per-package Runtime Brokers) are cleared after resolution so the process retains only `package`; until resolution completes, rows are grouped by AUMID. `listed_app` marks the main process of a Start-menu-listed app so it stays in the **Apps** section even after Windows freezes it.

Processes that cannot be opened with standard permissions—such as packaged services running as LocalSystem—cannot have their package identity read directly. When such a process's image lies under `WindowsApps\<PackageFullName>\`, that package full name is used as `package`, allowing the By app view to merge it into the sole running app of that package.

Packaged app names are resolved on a separate background thread in `meta.rs`, cached per package version and app. Shell resolution takes ~10–50 ms per app, so isolating it on its own thread keeps it from slowing down icon loading. Name resolution waits at most 3 seconds.

### WebView2 processes

`webview.rs` identifies WebView2 processes launched by other apps, grouping them by parent process, creation time, session, and runtime path, with results cached per instance. Failed launch-argument reads are retried up to three times. Snapshots carry only the host name, icon, and process role. WebView2 processes reuse the command line already read during resolution.

In the By app view, while the host is still running and is not `windows_core`, embedded WebView2 processes merge into the host app along the parent process chain, and when expanded, the child rows keep their page titles and role labels. When the host has exited or was launched by a core system host such as `explorer.exe`, WebView2 processes sharing a runtime instance are grouped into their own row. WebView2 processes hosted by a packaged app inherit the host's AUMID and merge under that package.

### Browser subprocesses

`work_units.rs` combines two standard-permission sources to identify subprocess descriptions for browsers and multi-process apps, delivering them in snapshots as `ProcessRow::subprocess`:

- **Work Unit performance counters**: queries the system `Work Unit` counterset (`{DD36A036-C923-4794-B696-70577630B5CF}`) via PerfLib V2, reading tab, extension, subframe, Service Worker, and utility names published by Microsoft Edge, WebView2, and similar hosts. Only work units within the browser type range (`1000..2000`) are accepted, sorted by user visibility and deduplicated when a single process hosts multiple tasks.
- **Command-line role fallback**: reuses the command line read asynchronously by `facts.rs`, combining the executable name with flags such as `--type=`, `--extension-process`, `--utility-sub-type=`, and `-contentproc` to identify renderer, extension, GPU, network, storage, audio, media, plugin, utility, and crashpad roles. Custom executable names must also carry Chromium or Gecko markers such as a renderer client ID, Mojo service name, or parent build ID.

The sampling thread dispatches a request after obtaining a process snapshot, spaced at least 950 ms apart with at most one query in flight. A dedicated `argus-work-units` thread opens, reads, and closes the query so even the first sample never waits. Read failures clear stale titles and reopen the query on the next request; open failures back off for 30 seconds. If the provider stops responding, readings are retained for at most 10 seconds from when the query started. Requests pause while the window is hidden or minimized, discarding pre-pause readings on resume.

Task titles are attached after merging the roster and counter snapshot. Attribution requires that a process instance with the same PID and creation time was already observed before the query started and still holds a verified handle; when no handle is available, the same instance must be confirmed again in a process snapshot started after the query completed, preventing prefetched or late snapshots from assigning new titles to a PID's previous owner.

The process table displays subprocess descriptions and matches them in search across expanded By app rows, process-tree child rows, and the list view. Browser main processes keep the application name in the tree view, while the details pane lists all subtasks hosted by a single process as well as member task names within an app group. Automatic column-width measurement skips dynamic tab titles during both full-table passes and visible-row updates, whereas manual fit-to-content sizing uses the actual displayed text.

### App windows

`app_windows.rs` uses `EnumWindows` to find processes that own taskbar windows, which the UI uses to decide whether a process belongs in the **Apps** group (~0.3–0.7 ms per call). A window counts as a taskbar window under the following rules:

- Visible and unowned, excluding tool windows, the desktop, and the taskbar.
- Excludes DWM-cloaked windows, while including windows on other virtual desktops.
- Packaged app frame windows are attributed to the process owning their core window.

On each sample, `app_windows::windows` also records these taskbar windows in front-to-back enumeration order—along with their owning PID, top-level window handle, and title—into `Snapshot::windows`. Titles are read into a fixed stack buffer (up to 512 UTF-16 code units) using `InternalGetWindowText`. `GetWindowTextW` and `GetWindowTextLengthW` are avoided because they send `WM_GETTEXT` to the window, which could deadlock the sampling thread against Argus's own UI thread or block on an unresponsive window.

The **Window** submenu in the process context menu reuses the same rules to locate the process's topmost taskbar window. When the menu opens, `app_windows::window` returns that window's handle and its normal, minimized, or maximized state from `GetWindowPlacement`, and each command carries that handle.

`app_windows::control` verifies the PID and creation time before locating the window. When a command includes a handle, it executes only if that window still exists, is still a top-level window (not reparented by the app), and still qualifies as a taskbar window of that process under the rules above; otherwise it returns `NotFound` without falling back to another window of the same process. When no handle is supplied (test control), it targets the process's current topmost taskbar window.

Actions are performed via `ShowWindowAsync`, `SetForegroundWindow`, or `PostMessageW(WM_CLOSE)`. If another app holds the foreground (for instance, focus switched before the command ran), Windows refuses to bring the window to the front without returning an error code, and Argus returns `WindowRejected`.

The process handle opened during verification is held until after the window is located, preventing PID reuse in between. For processes the current account cannot open (other accounts or protected processes), Argus instead reads a process snapshot after locating the window and proceeds only if the same instance is still listed; if reading fails, it returns `AccessDenied` without sending any action to the window.

The crosshair picker (`app_windows::pick_at`) likewise enumerates top-level windows in Z-order, skipping invisible, minimized, DWM-cloaked, and click-through layered overlay windows. Hit testing prefers `DWMWA_EXTENDED_FRAME_BOUNDS` and any custom window clip region, and resolves hung ghost windows (`HungWindowFromGhostWindow`) and `ApplicationFrameWindow` hosts to the actual owning process instance.

### Unresponsive windows

When enumerating taskbar windows, Argus calls `IsHungAppWindow` on each window to determine whether it has stopped responding, querying the core window for packaged apps. The function only reads the state recorded by the system and sends no messages to the window.

A window counts as not responding once its owning thread has not retrieved messages for more than 5 seconds, so on first detection the start time is recorded as 5 seconds earlier and stored in `TaskbarWindow::hung_since`. The collector's `HungWindows` keeps the earliest start time by PID and handle, removing the entry once the window recovers or closes.

The system may replace a window that stopped responding with a ghost window (class name `Ghost`). Enumeration uses `HungWindowFromGhostWindow` to record it as the original window it replaces and that window's process, recording it only once when both are listed. The app therefore stays in the **Apps** section.

### Classification

When sorting by name, the three-section grouping follows Windows Task Manager's rules (verified on Windows 11 26300 using the list from `Taskmgr.exe`). Each process row carries two Windows flags:

- `windows_core`: membership in the **Windows processes** section, evaluated by `process/category.rs`. A process must be critical (`IsProcessCritical`), a kernel pseudo-process, or an executable on Task Manager's fixed system-program list.
- `windows_process`: executables inside system directories carrying Windows component version info plus kernel pseudo-processes—a broader set used by **Hide system processes**, leak detection, and automation interfaces.

The fixed system-program list includes `explorer.exe` under the Windows directory, session and service binaries such as `svchost.exe`, `csrss.exe`, `lsass.exe`, `dwm.exe`, `conhost.exe`, and `sihost.exe` under `System32`, background task hosts, `WerFault.exe`, and binaries under the Internet Explorer and legacy Defender directories (see source code for the full list). Paths are compared case-insensitively against the Windows and Program Files directories.

The critical flag is read via the cached query handle (~0.3 µs per call). Because service hosts mark themselves critical only once they start their service, each instance is re-checked across its first 10 samples and cached once observed. Processes that the current account cannot open are classified solely by path and kernel pseudo-process status.

Row merging in the By app view (`model::AppKeys`) follows the priority rules of Windows Task Manager's `SemanticAggregationManager`. A `windows_core` process neither merges into its parent nor absorbs child processes (except one carrying its own package AUMID); packaged processes merge by AUMID or by the full name of a package running a single app.

Any other process whose visible parent is not `windows_core` and started earlier merges along the parent chain to the root ancestor when the parent and child have the same executable name, or when the child itself does not belong to Apps (`!ProcessRow::in_apps`). A child with a different name that owns its own taskbar window splits into its own row, and when the top of the chain is an orphaned WebView2 process, it merges by runtime instance. Whenever processes start or exit, or their path, package identity, window, or core flag changes, the UI timeline recomputes row membership across all processes.

The UI determines section placement from all members of a row (`model::SectionKind::of`). If any member owns a taskbar window or is a frozen Start-menu app main process (`ProcessRow::in_apps`), the entire row is placed in **Apps**. If all non-WebView2 members are `windows_core`, it is placed in **Windows processes**; all remaining rows go into **Background processes**. Live classification on the **History** page uses the same flags. The process table's **Type** column (`Row::column_text`) and the app indicator beneath the icon (`Row::app_mark`) evaluate each row by the same rule independently of the sort column and section headers.

## Per-process resources

Per-process GPU, VRAM, disk, network, and power readings are computed by the modules below, and leak detection reuses the same process snapshot.

### GPU usage

`gpu_process.rs` executes a single PDH query per sample, covering only adapters listed on the **Performance** page and excluding software renderers such as Microsoft Basic Render Driver; no query is created if no adapters are listed on the **Performance** page. During a cold start via a Task Manager entry point, if the PDH query is not yet ready when the first snapshot is produced, per-process GPU usage and GPU memory are filled in on subsequent samples while overall GPU readings on the **Performance** page are collected normally.

When reading the wildcard `GPU Engine` counter, `pdh::each_where` filters values for positive utilization first, skipping UTF-16 name scanning and decoding for idle engine instances. The aligned buffer shared with `GPU Process Memory` decides whether to shrink based on the peak over 16 consecutive non-growing reads (`AlignedBuf::fit_windowed`, floor 256 KiB), avoiding repeated reallocation when large and small counters alternate.

When a counter reports an LUID not returned by enumeration, `collector.rs` re-enumerates adapters at most once every 10 seconds, and both the **Performance** and **Processes** pages update starting on the next sample. This happens when a driver update restarts an adapter with a new LUID or when a GPU is connected later.

If no GPU is found at startup, the hardware collector re-enumerates roughly every 15 seconds. Once a GPU is connected, the collector creates the per-process GPU query as soon as the adapter is discovered.

In addition to the busiest engine, non-zero node contributions and their full identities are preserved for app and category aggregation.

Counters distinguish processes by PID alone, and a PID can be reassigned from an exited process to a new process before or after a read. `collector.rs` attributes readings only to process instances confirmed to hold that PID throughout the read: instances opened before the read whose query handle is still held afterward (while a handle is held, the PID cannot be reassigned), or instances listed with the same creation time in both the pre-read process snapshot and a process snapshot started after the read.

When a background thread returns late or carried-over GPU readings, the collector uses the original start timestamp of that PDH query. Instances first observed after the query started skip the reading so stale values are never attributed to a replacement process.

Rows listed for the first time, awaiting creation-time confirmation, or belonging to a replaced instance skip that cycle, recording 0 utilization and 0 readable GPU memory. When a process query times out and previous rows are reused, instances still holding a verified handle retain their readings. Attribution checks use raw NT creation timestamps so system clock adjustments do not affect confirmed instances. Total adapter utilization still includes all readings.

### GPU memory

Per-process GPU memory uses the `Local Usage` / `Non Local Usage` residency counters from `GPU Process Memory`, matching DXGI's budget usage semantics. Readings are deduplicated by PID, full LUID, and physical adapter, distinguishing missing values from zero.

On discrete GPUs, the local segment group is VRAM and the non-local group is shared system memory. Unified-memory (integrated) GPUs place shared system memory in the local group as well.

`hardware/gpu.rs` identifies unified-memory adapters by a zero non-local capacity from `KMTQAITYPE_GETSEGMENTGROUPSIZE`. On those adapters, only the portion up to `Dedicated Usage` (committed amount) is counted as dedicated, and the remainder is counted as shared.

`Dedicated Usage` / `Shared Usage` belong to a separate set of commit counters that can accumulate erratically on certain Windows/driver combinations. They are therefore never used as a fallback for residency counters, and serve only as an upper bound for the dedicated portion on unified-memory GPUs. For background, see [System Informer's GPU counter implementation](https://github.com/winsiderss/systeminformer/blob/master/plugins/ExtendedTools/counters.c) and [Microsoft's note on inaccurate GPU process memory counters](https://learn.microsoft.com/en-us/troubleshoot/windows-client/performance/gpu-process-memory-counters-report-wrong-value).

App groups sum valid readings across their members and stay unknown if any member is missing. System-wide GPU memory continues to use adapter statistics so shared resources are not double-counted in physical totals.

### Disk read and write

`disk_process.rs` prefers the disk-counter trailer in regular process information and falls back to the extended records of full process information on older systems. Full process information is queried by a background reader in an elevated host or by the privileged service. Rates are converted using PID, creation time, and the source's sample timestamp.

Parsing bounds-checks every extended thread array and disk record without reading strings or account data. The regular trailer must pass system-version, returned-length, and image-name boundary checks. On Windows 10, the full-record trailer is UTF-16-aligned and numeric fields are decoded byte-by-byte to handle subsequent records that are not 8-byte aligned.

Read and write request counts are read alongside bytes; flush counts are not read. Snapshots from the privileged service attach request counts in an optional `operations` field; when an older service omits it, request counts remain unknown, byte readings are unaffected, and the IPC protocol version stays unchanged.

Counter attribution was verified with controlled reads and writes on Windows 11 (26300):

- Unbuffered 256 MiB reads and writes match physical disk counters.
- Buffered 256 MiB writes are attributed when the write call is issued, not to System when flushed to disk.
- Cache-hit reads are not counted; cache-miss read-ahead is attributed to the reader.

### Network traffic

`net_process.rs` tracks per-process network bytes sent and received via ETW. It prefers a private system ETW session with an independent GUID enabling only `NETWORK_TCPIP`. When the system session is unavailable, it falls back to `Microsoft-Windows-Kernel-Network`. Starting a session requires appropriate privileges.

#### Source selection and retries

The sampling thread starts the local session only after delivering the first snapshot, and the host defers requesting network data from the service until the local startup result is known. Administrator windows keep empty network columns in the first snapshot, while standard-permission windows wait until a data source becomes available before showing them.

`local_network` in the snapshot records local session status, while `process_network` determines whether network columns are displayed. Once the initial attempt completes, network columns appear whenever the local session is running or the service provides valid data. Local status is not written to history or process observation files.

When `StartTraceW` on the system logger returns 1450, Argus proceeds to try a regular session. If the regular session also returns 1450, the failure is classified as total sessions full; if `EnableTraceEx2` returns 1450, it is classified as provider subscriptions full. Later failures opening the trace or starting the consumer preserve that stage's error code. Local access-denied switches to the service without retrying locally.

On the first startup failure under administrator permissions, `network ETW unavailable` logs the stage and error code of both calls along with total session count, system logger count, same-name session count, and the read-only `EtwMaxLoggers` value (`default` when unconfigured). When enabling a provider fails, it also logs how many sessions subscribe to that provider. Names of other sessions are never logged.

When ETW slots are exhausted, both the service and an elevated host back off sequentially by 30 seconds, 1 minute, 2 minutes, and 5 minutes, then retry every 10 minutes, triggered by existing reads or sampling. While the condition persists, attempt count and elapsed duration are logged at most once per hour; recovery logs once and resets the backoff.

If the local consumer stops unexpectedly, the sampling thread attempts its first restart after 10 seconds, up to 5 consecutive restarts. While the service supplies interim readings, local restarts continue on schedule. Once local collection recovers, the host stops querying the service, and the restart counter resets after 10 minutes of continuous operation.

#### Events and rates

Event IDs and opcodes are distinguished per provider. TCP/UDP and IPv4/IPv6 send/receive bytes are parsed, excluding retransmissions and copy events.

Both local and service clients convert rates over the sampling period with a minimum 0.5-second window, tolerating 50 ms of scheduling and IPC jitter and verifying process instances. The service maintains cumulative counts for multiple readers via `take_bytes`.

During fast sampling, a dedicated thread flushes events to the real-time consumer every 250 ms. After 1.5 seconds without fast reads, extra flushes stop and ETW's own one-second flush timer is used. The flush thread is stopped before closing the session.

The GUI and the service keep separate session names and each cleans up its own leftover sessions. Logs record the chosen source and check ETW lost-event counts 5 seconds after startup and every 30 seconds thereafter.

### Power usage

`power.rs` estimates each process's power usage in units of one continuously busy logical processor. The host's sampling thread computes it after filling in disk rates from the privileged service.

> [!NOTE]
> Power usage weights and levels are defined by Argus to indicate relative usage rather than watts: Windows does not publish the weights or thresholds used by Task Manager's column of the same name.

Each resource is converted as follows:

- **CPU**: utilization converted to busy logical processors.
- **GPU**: busiest engine at full load counts as 4 units.
- **Disk**: 1 unit per 512 MiB/s of read/write throughput, capped at 1.5 units, comparable to a drive at full speed. Per-process disk counters can report rates in a single interval that exceed what the drive can sustain.

The UI divides the scale into five levels from Very low to Very high at 0.1, 0.3, 0.8, and 2 units; app groups sum their members.

The trend is a sample-interval-weighted average over roughly two minutes (12 ten-second buckets), shown once a process instance has accumulated 10 seconds of data. Reused readings and a new process's first reading are excluded.

### Leak detection

`leaks.rs` reuses process snapshots to detect three classes of issues without extra system queries:

- **Handle leaks**: detected from growth in total handle count or bucket minimums.
- **Child process accumulation**: detected from growth in live child process count.
- **Long-idle instances**: long-idle instances whose parent process has exited, aggregated by path.

Detection records a sample every 30 seconds of snapshot time: it records each process's handle count, live child count, and processor time, retaining counts for the last hour and re-evaluating findings. If snapshot time moves backward, existing records and results are cleared and observation restarts. Between recordings, each sample only checks existing findings against the current process list: exited processes are removed immediately, handle counts, child counts, and lingering instance counts are updated from the list, and entries that fall below the threshold are removed.
