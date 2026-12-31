# Collection Layer argus-core

`crates/argus-core` is split into an unconditionally compiled domain core and a `#[cfg(windows)]` system collection and control layer; the domain models pass compilation checks against the `aarch64-apple-darwin` target. Sampling results are delivered as a `Snapshot` to the application layer, UI, and diagnostic examples. This page documents module responsibilities, diagnostics and localization, and example programs.

## Modules

`inspector.rs` defines per-process-instance handle, file, module, and thread models, while `inspector/native.rs` reads them on demand on Windows. The host command `inspect_process` spawns a helper process under the current permissions via `argus-service::inspector`, reusing the handle-scan Job object and bounded pipe reader without going through privileged service IPC. Object name queries, handle closing, and module enumeration all run inside the helper process; on timeout, the helper process is reclaimed and partial results are preserved. Query results are never written into periodic snapshots or history.

`inspector/native/files.rs` provides a dedicated scan for the Files tab: it obtains the File object type index via an in-process `NUL` probe, pre-filters File entries in the target handle table, and then verifies object type and disk category on duplicated handles. Pipes and character devices skip name queries, and path conversion reuses `PathResolver`. Results are returned as file entries, reusing the main query's time budget, continuation cursor, target-instance verification, and partial-result status.

The table below lists collection-layer responsibilities grouped by submodule. Mechanisms and boundaries are detailed in the linked sections.

| Submodules | Responsibility | Details |
| --- | --- | --- |
| `collector.rs`, `identity.rs`, `units.rs`, `monitors.rs` | `CollectorWith` collection source traits, process identity value objects, unit conversions, and monitor domain models | [Process Snapshot](core/process.md#process-snapshot) |
| `process.rs`, `process/`, `cycles.rs`, `cpu.rs`, `system.rs` | Full snapshots, lightweight roster, async queries and cached handles, cycle-based CPU usage, memory, and optional column reads | [Process and system collection](core/process.md) |
| `paths.rs`, `meta.rs`, `package.rs`, `webview.rs`, `work_units.rs`, `app_windows.rs`, `details.rs` | Image paths, file descriptions and icons, MSIX packages, WebView2, browser subprocess tasks and roles, taskbar windows, and single-process details | [Process and system collection](core/process.md) |
| `gpu_process.rs`, `disk_process.rs`, `net_process.rs`, `power.rs`, `leaks.rs` | Per-process GPU, disk, ETW network send/receive (with fast flush), power estimation, and leak detection | [Process and system collection](core/process.md) |
| `actions.rs`, `error.rs`, `dump.rs`, `debugger.rs`, `command_line.rs`, `rules.rs` | Process control checked by `InstancePolicy`, structured errors, memory dumps, just-in-time debugging, command-line argument quoting and the rule engine | [System operations](core/operations.md) |
| `services.rs`, `startup.rs`, `sessions.rs`, `connections.rs`, `filelock.rs`, `handles.rs` | Services, startup items and scheduled tasks, logon sessions, network connections, Restart Manager, and File handle enumeration | [System operations](core/operations.md) |
| `history/`, `history/watch/`, `watch.rs` | Daily 5-second frame and minute-merged history recording, idle index reclamation, and `WatchRecorder` process observation | [History and process observation](core/history.md) |
| `hardware/` | CPU, sensors, memory, disks (including on-demand details), network, GPUs, and NPU device collection | [Hardware collection](core/hardware.md) |
| `diagnostics.rs`, `diagnostics/`, `i18n.rs`, `packed.rs`, `os_message.rs` | Diagnostic logging, startup tracing and collection memory estimation, embedded native strings and Windows system message lookup | [Diagnostics and Localization](#diagnostics-and-localization) |
| `pdh.rs`, `nt.rs`, `bounded_worker.rs`, `privilege.rs`, `theme.rs`, `serde_intern.rs`, `util.rs` | Thin PDH/NT native wrappers, bounded background worker threads, elevation checks, system theme and version detection, fixture interning, and shared utilities | None |

## Diagnostics and Localization

`diagnostics.rs` records raw error codes, fixed error categories, and paths directly involved in failures. Paths are length-capped and escaped, and repeated failures are rate-limited per cause. The privileged service and elevation helpers pass diagnostics back to the host through bounded buffers.

`diagnostics/startup.rs` provides startup tracing: the `argus_startup` log target is enabled only when the host is launched with `--startup-trace` (see [Startup Arguments](../development/gpui/verification.md#startup-arguments)) or when running the [startup diagnostics](../development/README.md#startup-diagnostics) tool. Each phase or device query logs only the start, end, and duration of its first invocation, with native calls also recording their return code. Phase names and query IDs are fixed; caller data is never logged.

`diagnostics/memory.rs` summarizes only entry counts and estimated byte sizes of caches and containers without reading keys or payload contents.

`i18n.rs` embeds `locales/*/native.json` compressed at build time. The first lookup for each language decompresses it through `packed.rs`. The `tr!` macro looks up text for the current locale. The process-wide locale defaults to `ARGUS_LOCALE` from the parent process or the Windows display language. The host then applies the user setting.

The host can call `i18n::set_language` to put a language plugin's translations (`Overlay`) ahead of built-in strings. Without a plugin, each lookup adds a single atomic read. The privileged service and elevation helper never load plugins. See [Language plugins](host.md#language-plugins).

`os_message.rs` queries Windows system messages by error code, preferring the UI language; see [System Messages](../development/i18n.md#system-messages) for the lookup order.

Action and scanning modules inside `argus-core` do not call `tr!` directly. Instead, they return structured `ActionError`, `HandleScanIssue`, and `HandleFailure` enums. These enums provide diagnostic description methods only and are translated into localized UI text at the host and UI boundary.

## hardware/

`hardware/` reads device data for the Performance page. For module responsibilities and collection methods for CPU, sensors, disks, GPUs, and NPUs, see [Hardware Collection](core/hardware.md). Temperature queries and NVMe protocol queries are issued only to disks backed by specific built-in Windows storage drivers; see [Storage Driver Restrictions](core/hardware.md#storage-driver-restrictions).

## Disk Details Interface

Disk details are fetched via a single read-only query per physical disk index. For file responsibilities, call flow, returned fields, and units, see [Disk Details Interface](core/disk-details.md). For supported ATA/SATA models, raw counter units, and mapping references, see [ATA Health Data](core/disk-details.md#ata-health-data).

## Examples

Example programs under `crates/argus-core/examples/` and `crates/argus-service/examples/` are used to verify collection behavior and timing. For commands and arguments, see [Verifying Collected Data](../development/README.md#verifying-collected-data); for examples related to the privileged service, see [Example Programs](privileged-service.md#example-programs).
