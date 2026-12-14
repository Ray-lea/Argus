# Collection Layer argus-core

`crates/argus-core` is split into an unconditionally compiled domain core and a `#[cfg(windows)]` system collection and control layer; the domain models pass compilation checks against the `aarch64-apple-darwin` target. Sampling results are delivered as a `Snapshot` to the application layer, UI, and diagnostic examples. This page documents module responsibilities, diagnostics and localization, and example programs.

## Modules

The table below lists the modules in the collection layer and their responsibilities. Mechanisms and boundaries are detailed in the linked sections.

| Module | Responsibility | Details |
| --- | --- | --- |
| `collector.rs` | `CollectorWith<S, P, G, H>` generic collection source traits, `Collector`, and `SnapshotBuilder::seal` | [Process Snapshot](core/process.md#process-snapshot) |
| `identity.rs` | `NtBirthTicks`, `ProcessBirthMs`, `BirthTime`, and `UnixBirthMs` process identity value objects | [Process Snapshot](core/process.md#process-snapshot) |
| `monitors.rs` | Domain models and setting types for the desktop monitor and taskbar monitor | None |
| `units.rs` | `ByteUnit` byte and rate unit conversions and multi-base format definitions | None |
| `process.rs` | Process module entry point coordinating queries, counters, and on-demand lookups | [Process Snapshot](core/process.md#process-snapshot) |
| `process/model.rs` | `ProcessRow`, `ProcessCounters`, and `ExtraCounters` process data models | [Process Snapshot](core/process.md#process-snapshot) |
| `process/rates.rs` | `ProcessTracker` reading processes and threads and computing CPU and I/O rates | [Process Snapshot](core/process.md#process-snapshot) |
| `process/handles.rs` | Lightweight process query handles and detection of efficiency mode and frozen state | [Query Handles and On-Demand Reads](core/process.md#query-handles-and-on-demand-reads) |
| `process/on_demand.rs` | Process enumeration by image name or predicate, plus lineage and suspended-state checks | [Process Snapshot](core/process.md#process-snapshot) |
| `process/query.rs` | Time-bounded full process queries on a dedicated thread using two alternating buffers | [Query Thread and Waiting](core/process.md#query-thread-and-waiting) |
| `process/roster.rs` | Lightweight roster: identity snapshot containing only PID, parent PID, instance sequence, and name | [Lightweight Roster](core/process.md#lightweight-roster) |
| `process/facts.rs` | Off-sampling-thread reads of command line, architecture, and elevation status for optional columns | [Query Handles and On-Demand Reads](core/process.md#query-handles-and-on-demand-reads) |
| `process/priority.rs` | `IoPriority` and `MemoryPriority` value types and reading both via query handles; process actions reference them as `actions::IoPriority` and `actions::MemoryPriority` | [Query Handles and On-Demand Reads](core/process.md#query-handles-and-on-demand-reads) |
| `process/disk.rs` | `#[cfg(windows)]` writing disk counters into process rows (`fill` and `DiskRates`) | [Disk Read and Write](core/process.md#disk-read-and-write) |
| `cycles.rs` | `CycleUsage`: cycle-based CPU utilization shared by system stats, cycle reads, and process collection | [CPU Usage](core/process.md#cpu-usage) |
| `cpu.rs` | `#[cfg(windows)]` reading idle counters and cycle counters, and validating processor clocks | [CPU Usage](core/process.md#cpu-usage) |
| `system.rs` | System-wide and per-logical-processor CPU (including kernel time), memory, commit, and cache | [CPU Usage](core/process.md#cpu-usage), [Memory](core/process.md#memory) |
| `paths.rs` | `#[cfg(windows)]` obtaining process image paths and mapping them to DOS paths | [Image Paths](core/process.md#image-paths) |
| `meta.rs` | Resolving file descriptions, company names, icons, and packaged app names with metadata caching | [File Descriptions and Icons](core/process.md#file-descriptions-and-icons) |
| `package.rs` | `#[cfg(windows)]` reading MSIX package AUMID, package full name, and localized display name | [Packaged Apps](core/process.md#packaged-apps) |
| `webview.rs` | Identifying WebView2 processes launched by other applications | [WebView2 Processes](core/process.md#webview2-processes) |
| `app_windows.rs` | Finding processes with taskbar windows, and querying or controlling foreground window state | [App Windows](core/process.md#app-windows) |
| `details.rs` | On-demand single-process query: command line, user, integrity level, architecture, priority, and version | None |
| `gpu_process.rs` | Per-process GPU engine utilization and GPU memory | [GPU Usage](core/process.md#gpu-usage), [GPU Memory](core/process.md#gpu-memory) |
| `disk_process.rs` | `#[cfg(windows)]` per-process disk read/write bytes and request counts | [Disk Read and Write](core/process.md#disk-read-and-write) |
| `net_process.rs` | `#[cfg(windows)]` per-process network send/receive bytes via ETW | [Network Traffic](core/process.md#network-traffic) |
| `net_process/flush.rs` | `#[cfg(windows)]` flushing the ETW session every 250 ms on a dedicated thread during fast sampling | [Network Traffic](core/process.md#network-traffic) |
| `power.rs` | Estimating per-process power usage | [Power Usage](core/process.md#power-usage) |
| `leaks.rs` | Detecting handle leaks, piling child processes, and long-idle leftover instances | [Leak Detection](core/process.md#leak-detection) |
| `leaks/series.rs` | Counter series for leak detection: retains the last hour and checks growth by bucket minimums | [Leak Detection](core/process.md#leak-detection) |
| `actions.rs` | Process control after instance verification with `InstancePolicy` | [Process Actions](core/operations.md#process-actions) |
| `error.rs` | Structured `ActionError` and `HandleScanIssue`, re-exported by `actions` and `handles` | [Process Actions](core/operations.md#process-actions) |
| `dump.rs` | `#[cfg(windows)]` writing full memory dumps matching Windows Task Manager | [Memory Dumps](core/operations.md#memory-dumps) |
| `debugger.rs` | `#[cfg(windows)]` launching the just-in-time debugger registered under `AeDebug\Debugger` | [Just-In-Time Debugger](core/operations.md#just-in-time-debugger) |
| `rules.rs` | Rule engine: matches by executable name and applies once when a new process appears | [Automatic Rules](core/operations.md#automatic-rules) |
| `serde_intern.rs` | Static string interning and resilient numeric conversion when deserializing fixture snapshots | None |
| `services.rs` | Reading and controlling Windows services via SCM, with periodic pruning of stale configuration cache | [Services](core/operations.md#services) |
| `startup.rs`, `startup/packaged.rs`, `startup/scheduled.rs` | Reading startup items and scheduled tasks with their states, and toggling or removing entries | [Startup Items](core/operations.md#startup-items) |
| `sessions.rs` | Listing signed-in user sessions and signing out users | [User Sessions](core/operations.md#user-sessions) |
| `connections.rs` | TCP / UDP (IPv4 / IPv6) endpoints and owning processes; closing IPv4 TCP connections | None |
| `filelock.rs` | Finding processes that hold open files or loaded DLLs via Restart Manager | [File Locks](core/operations.md#file-locks) |
| `handles.rs` | On-demand enumeration of File handles, returning structured `HandleScanIssue` and `HandleFailure` | [File Locks](core/operations.md#file-locks) |
| `history/` | Recording, saving, maintaining, idle index reclamation, and querying history | [History](core/history.md#history) |
| `history/watch.rs`, `history/watch/` | Process observation: `WatchRecorder` decouples read-only queries via an `ArcSwap` directory table and chunk-shared snapshots; `watch.rs` re-exports at the original path | [Process Observation](core/history.md#process-observation) |
| `diagnostics.rs` | Diagnostic logging: raw error codes, error categories, and failing paths | [Diagnostics and Localization](#diagnostics-and-localization) |
| `diagnostics/startup.rs` | Startup tracing: records the first call of each initialization phase and device query | [Diagnostics and Localization](#diagnostics-and-localization) |
| `i18n.rs` | Embedded native string catalog and the `tr!` lookup macro for host and UI layers | [Diagnostics and Localization](#diagnostics-and-localization) |
| `pdh.rs` | `#[cfg(windows)]` thin PDH query wrapper supporting value-based wildcard instance pre-filtering and sliding-window buffer shrinking | [GPU Usage](core/process.md#gpu-usage) |
| `privilege.rs` | `#[cfg(windows)]` elevation checks, enabling `SeDebugPrivilege`, and raising self priority | None |
| `theme.rs` | System personalization color (accent color) and Windows version detection | None |
| `nt.rs` | `#[cfg(windows)]` native system structures and thread-local query buffers, laid out per phnt x64 | None |
| `util.rs` | `#[cfg(windows)]` shared handle closing, UTF-16 and time conversions, `AlignedBuf`, and WinRT activation | None |
| `hardware/` | Device data for the Performance page | [Hardware Collection](core/hardware.md) |

## Diagnostics and Localization

`diagnostics.rs` records raw error codes, fixed error categories, and paths directly involved in failures. Paths are length-capped and escaped, and repeated failures are rate-limited per cause. The privileged service and elevation helpers pass diagnostics back to the host through bounded buffers.

`diagnostics/startup.rs` provides startup tracing: the `argus_startup` log target is enabled only when the host is launched with `--startup-trace` (see [Startup Arguments](../development/gpui/verification.md#startup-arguments)) or when running the [startup diagnostics](../development/README.md#startup-diagnostics) tool. Each phase or device query logs only the start, end, and duration of its first invocation, with native calls also recording their return code. Phase names and query IDs are fixed; caller data is never logged.

`i18n.rs` embeds `locales/*/native.json` at compile time and exposes the `tr!` macro to look up text for the current locale. The process-wide locale defaults to the `ARGUS_LOCALE` value passed by the parent process, or falls back to the Windows display language before the host applies the user setting.

`os_message.rs` queries Windows system messages by error code, preferring the UI language; see [System Messages](../development/i18n.md#system-messages) for the lookup order.

Action and scanning modules inside `argus-core` do not call `tr!` directly. Instead, they return structured `ActionError`, `HandleScanIssue`, and `HandleFailure` enums. These enums provide diagnostic description methods only and are translated into localized UI text at the host and UI boundary.

## hardware/

`hardware/` reads device data for the Performance page. For module responsibilities and collection methods for CPU, sensors, disks, GPUs, and NPUs, see [Hardware Collection](core/hardware.md). Temperature queries and NVMe protocol queries are issued only to disks backed by specific built-in Windows storage drivers; see [Storage Driver Restrictions](core/hardware.md#storage-driver-restrictions).

## Disk Details Interface

Disk details are fetched via a single read-only query per physical disk index. For file responsibilities, call flow, returned fields, and units, see [Disk Details Interface](core/disk-details.md). For supported ATA/SATA models, raw counter units, and mapping references, see [ATA Health Data](core/disk-details.md#ata-health-data).

## Examples

Example programs under `crates/argus-core/examples/` and `crates/argus-service/examples/` print collected data or measure timing to verify collection behavior. For commands and arguments, see [Verifying Collected Data](../development/README.md#verifying-collected-data); for `sampling_bridge` and `handle_lockers`, see [Example Programs](privileged-service.md#example-programs) in the privileged service documentation.

`argus-core` examples:

| Example | Purpose |
| --- | --- |
| `dump` | Lists processes by CPU usage for a quick collector sanity check |
| `cpu_idle` | Compares Argus CPU usage second by second against legacy idle counters, `% Processor Time`, `% Processor Utility`, process totals, and idle cycles |
| `cpu_identity` | Prints CPU model, base frequency and its source, physical/logical processor counts, and four consecutive Windows idle-state residency readings under standard permissions |
| `process_columns` | Verifies extra process counters and measures snapshot sampling duration |
| `sampling_cadence` | Measures snapshot intervals and per-stage durations without printing process or device identities |
| `process_sources` | Performs a read-only comparison of three process collection paths: full snapshot, identity enumeration, and lightweight roster plus per-process counters |
| `process_watch` | Exercises process observation with a self-spawned helper process: memory growth/shrinkage, sampling gaps, instance exit, stop, and deletion |
| `app_windows` | Lists processes grouped under **Apps** (those owning taskbar windows) and reports lookup duration |
| `sessions` | Lists signed-in user sessions, per-session process counts, and enumeration duration, masking account names with letters by default |
| `gpu_processes` | Prints per-process GPU usage and collection duration |
| `gpu_memory` | Compares resident GPU memory of a specified process against native budget usage |
| `gpu_diagnostics` | Continuously compares GPU engine readings, overall timing, and NVIDIA core readings for a specified process |
| `gpu_compute` | Runs a bounded CUDA test workload to cross-check GPU readings (requires an NVIDIA Turing or newer GPU) |
| `hardware` | Prints CPU, sensor, memory, disk, network, GPU, NPU, and battery readings along with diagnostic lines such as `sensor sources` |
| `disk_details` | Reads details once for a specified physical disk, masking the serial number by default |
| `m3` | Prints services, startup items, connections, and the result of one file-lock query |
| `lockers` | Lists processes holding locks on the path given on the command line |
| `history` | Records live history and measures recording overhead, per-frame size, and query latency; can replay 30 days or benchmark full-day minute merging |
| `history_switch` | Benchmarks query latency when switching time ranges on the History page against a copy of a history directory |

`argus-service` examples:

| Example | Purpose |
| --- | --- |
| `sampling_bridge` | Measures the queue submission and cache read overhead added to the sampling thread without installing the service or configuring rules |
| `handle_lockers` | Prints processes locking a given absolute path through the isolated handle-query workflow |
| `network_cadence` | Compares network rates from the installed service, local snapshots, half-second flushes, and raw ETW bytes using loopback traffic only |
| `network_provider` | Compares ETW network providers, logging event metadata, loss counts, and loopback bytes of a test process |
| `sensor_cadence` | Queries sensors from a running, authorized service and prints status, readings, and request latency |
| `sensor_bridge` | Under standard permissions, measures sensor snapshot serialization time and bridge overhead with kernel sensors disabled, and prints GPU vendor library readings |
| `pawnio_package` | Verifies the digest and Windows signature of a given PawnIO installer package, or checks the official download digest with `--download-check`, without running the installer |
| `admin_startup` | Smoke-test program for the administrator startup handoff; run only in a disposable VM |
