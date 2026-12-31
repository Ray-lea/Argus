# System operations

This page describes system operations in the collection layer: ending, suspending, and resuming processes, setting priority and efficiency mode, writing memory dumps, launching the just-in-time debugger, applying automatic rules, reading and managing services, startup items, and logon sessions, and finding processes locking files.

## Process actions

Process actions in `actions.rs` uniformly verify PID and `ProcessBirthMs` through `InstancePolicy` (`open_verified` and `open_with_policy`). Handles always request `PROCESS_QUERY_LIMITED_INFORMATION` and verify `GetProcessTimes`: pending timestamps (`Pending`) are rejected outright, and a `0` timestamp for real kernel-boot processes matches only `KernelBoot` rather than acting as a wildcard that bypasses verification.

Failures are returned as unlocalized structured `ActionError` values and translated to UI strings at the host boundary in `src-gpui/src/errors.rs`. They carry no text: system call failures carry only error codes (`Os { code }` is an HRESULT; `Shell { code }` is `SHFileOperationW`'s own code), logs record the error code, and the UI looks up the system message by code. Supported operations are:

- End a process or process tree
- Set priority
- Set I/O priority (`ProcessIoPriority`, very low, low, and normal only) and memory priority (`ProcessMemoryPriority`)
- Set [available cores](#available-cores) with CPU Sets and CPU affinity
- Toggle efficiency mode (EcoQoS plus low priority, matching Windows Task Manager)
- Suspend and resume a process (calling `NtSuspendProcess` / `NtResumeProcess` once and waiting up to 250 ms to confirm thread state)

Operations are rejected in the following cases:

- Ending and suspending block critical system processes.
- Suspending also rejects `dwm.exe` and the Argus privileged service.
- Processes frozen by Windows (`IsFrozen` in `PROCESS_EXTENDED_BASIC_INFORMATION`, such as background packaged apps) are rejected for both suspend and resume.

### Available cores

`set_cores` applies `CoreChange` to the process's default CPU Sets (`SetProcessDefaultCpuSets`) and affinity, then reads back the resulting `CoreLimits`. Omitting an item leaves that setting unchanged. An explicit empty item removes the restriction. `Processors` represents the selection with one mask per processor group. An empty selection means unrestricted.

Validation rejects affinity spanning multiple groups and requests for nonexistent logical processors. Windows reports success even for nonexistent CPU Set IDs, so Argus validates the request before applying it.

- Single-group systems use `SetProcessAffinityMask`. On multi-group systems `NtSetInformationProcess(ProcessAffinityMask)` receives a `GROUP_AFFINITY` to allow choosing another group.
- Setting affinity confines the process to one group. Removing that restriction restores all processors in that group. Other groups become available again on process restart.
- A job object's restrictions can leave affinity unchanged even when `SetProcessAffinityMask` succeeds. The UI compares the requested and actual cores to report the effective limits.
- When both restrictions apply, threads run on their intersection. An empty intersection gives affinity precedence.

Setting CPU Sets requires `PROCESS_SET_LIMITED_INFORMATION`. Affinity requires `PROCESS_SET_INFORMATION`.

### Memory dumps

`dump.rs` writes full memory dumps identical to Windows Task Manager, including all memory and its layout, threads, and unloaded modules. Files are written to `<image>.DMP` in the temporary folder without overwriting existing files.

Dumping first clones the address space and captures threads and handles via `PssCaptureSnapshot`, then writes from the snapshot so the process is paused only while taking the snapshot. If snapshot capture is denied or fails, it dumps directly, pausing the process while writing.

Neither path reads handle names: querying a file handle's name can wait indefinitely on pending synchronous I/O on that file. `dbghelp.dll` is loaded from System32 on the first dump, and calls are serialized.

`lsass.exe` is rejected before opening a handle with memory-read access, because security software treats reading its memory as credential theft.

### Just-in-time debugger

`debugger.rs` reads the just-in-time debugger registered under `AeDebug\Debugger` and launches it with the caller's permissions. Launch arguments substitute the PID, event handle, and 0 (`JIT_DEBUG_INFO` address) according to its printf format string. The child process inherits only that event handle (`PROC_THREAD_ATTRIBUTE_HANDLE_LIST`).

Before launching, the target process instance is opened and verified with full access; critical system processes and images blocked from suspension are rejected.

### Automatic rules

`rules.rs` matches executable names, applies rules once to each new process and shrinks the set of seen instances after process bursts. `apply_with` lets the host's background thread choose the local or service executor. When no valid rules are enabled, an atomic flag skips per-cycle target construction and worker wakeups. Changes to rules or privilege sources trigger re-evaluation. The engine counts successful, constrained, access-denied and other failed operations separately.

Rules apply efficiency mode, CPU priority, I/O priority, memory priority and CPU cores in that order. Each step verifies the process instance. A failed step leaves subsequent actions eligible.

`rules/cores.rs` records selections in `CoreChoice` by meaning. These include performance, efficiency or low-power efficiency cores, a large cache, an L3 cache by ordinal or a processor group. At execution time they resolve to logical processors on the current CPU. Individual selections also store the processor name and logical processor count. Both must match. If the target group is absent, the rule skips only the core setting. An unrecognized value, such as one from a newer version, means “No change” and leaves the other settings in the file usable.

## Services, startup items, and sessions

`services.rs`, `startup.rs`, and `sessions.rs` read and manage services, startup items, and logon sessions respectively.

### Services

`services.rs` reads and controls services through the Service Control Manager (SCM). A single `EnumServicesStatusExW` call retrieves the status of all services. Startup type, path, and description are cached in `ServiceCatalog` with a 60-second TTL, reading localized names and descriptions from MUI according to the UI language. `services::sweep_caches` periodically evicts expired entries so a single query does not retain hundreds of service descriptions indefinitely.

Service actions include starting and stopping services, changing startup types, and deleting services. When deleting a running service, Windows removes it after the service stops.

When the Windows SCM refuses to change the startup type of an MSIX packaged service, Argus can update the registry after user confirmation. Before writing, it re-verifies the service type and Windows launch protection while holding a handle to the same service. It writes only to unprotected packaged services, updating `Start` and, for automatic startup, `DelayedAutostart` in the same transaction.

When the registry value differs from the SCM's current value, the list shows the pending startup type.

### Startup items

`startup.rs`, `startup/packaged.rs`, and `startup/scheduled.rs` read four kinds of startup items: registry Run keys, Startup folders (resolving `.lnk` shortcuts), current-account packaged app startup tasks, and non-system scheduled tasks with logon, boot, or time triggers. The list displays the program name, packaged app localized name, or script task name while preserving the original entry identifier or task path; a scheduled task's `triggers` keeps the trigger types (boot, logon, time, daily, weekly, monthly) for display in the UI and AI access.

A Run command retains up to the Windows command-line limit of 32,767 characters. Values larger than 4 MiB display only their name. For unquoted commands Argus follows `CreateProcess` by trying each prefix ending before a space as the executable name, up to 260 characters.

`startup/scheduled.rs` traverses the Task Scheduler folder tree via `ITaskService` with standard permissions, skipping the `\Microsoft\Windows` tree and tasks under `\Microsoft` that run Windows system components. It keeps only tasks with at least one enabled logon (`TASK_TRIGGER_LOGON`), boot (`TASK_TRIGGER_BOOT`), or time (`TASK_TRIGGER_TIME`, `TASK_TRIGGER_DAILY`, and so on) trigger and an executable action. Current user, all users, SYSTEM, and other users are distinguished by principal and trigger scope.

Classic entries determine enabled state from `StartupApproved`, packaged apps combine AppModel registration state, first-activation state, and user-consent flags, and scheduled tasks read and write `IRegisteredTask` enabled state directly:

- **Classic entries**: writes the enabled or disabled flag to `StartupApproved`, along with the current timestamp (FILETIME) when disabling.
- **Packaged app startup tasks**: writes `State`; when disabling, also writes `LastDisabledTime` (Unix time in seconds), and when enabling, also writes `UserEnabledStartupOnce`.
- **Scheduled tasks**: calls `IRegisteredTask::SetEnabled` to toggle state; elevated, all-users, other-account, and SYSTEM tasks require administrator permissions.

Deleting removes the registry Run value, moves Startup folder files to the Recycle Bin (and clears their `StartupApproved` entry), or calls `ITaskFolder::DeleteTask` to remove a scheduled task without displaying extra system UI. Packaged app startup tasks are not deleted.

### User sessions

`sessions.rs` uses `WTSEnumerateSessionsExW` to list sessions with a signed-in user. Each session includes its session ID, account name and domain, whether it is the session running Argus, and whether it is disconnected. The Local Session Manager returns all sessions with standard permissions.

The session list is read once at startup and then approximately every 2 seconds on a separate thread. Because the call has no timeout, sampling reads the latest cached result without waiting. The session list is included in snapshots so the UI can attribute processes to users by session ID.

`sign_out` signs out a user's sessions. It re-reads the session list first and acts only on sessions that still belong to that account, since session IDs can be reused.

> [!IMPORTANT]
> Signing out sessions other than the one running Argus requires administrator permissions.

Argus's own session is signed out last using `ExitWindowsEx`; other sessions are signed out using `WTSLogoffSession`.

## File locks

`filelock.rs` uses Restart Manager under the current account's permissions to find processes that have a file open or a DLL loaded. When a batch query is denied, it bisects and retries to isolate files that cannot be inspected.

`handles.rs` enumerates system File handles on demand, duplicating each handle and querying its type and name via `NtQueryObject`. Files are matched by file ID (including hard links), and directories and their descendants are matched on path boundaries. Enumeration runs only in a helper process and streams progress and matches; `HandleSummary` returns structured `HandleScanIssue` and `HandleFailure` values rather than pre-translating text in the collector or service process.
