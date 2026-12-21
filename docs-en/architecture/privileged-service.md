# Privileged Service

`crates/argus-service` provides an optional Windows service that runs in the background as LocalSystem. This page documents its modules, installation and authorization scope, protected directory, IPC boundary, request implementations, verification, and diagnostics. For the user-facing setting, see [Privileged Service](../guide/settings/permissions.md#privileged-service).

## Modules

The service executes authorized process actions, automatic rules, service control, and IPv4 TCP disconnects, and serves on-demand handle queries, per-process network and disk counters, and kernel sensor readings. Responsibilities are grouped by submodule below:

| Submodules | Responsibility |
| --- | --- |
| `lib.rs`, `server.rs`, `pe_version.rs`, `uac.rs` | Service/helper entry dispatch, dev/release isolation, SCM lifecycle, PE version parsing, and UAC helper wrapper |
| `install/`, `registration.rs`, `owner.rs`, `layout.rs`, `folder.rs`, `cleanup.rs` | Service registration and health probing, transactional and step-aside replacement, protected directory layout, authorization records, and reparse-safe cleanup |
| `pipe.rs`, `pipe_server.rs`, `verified.rs`, `protocol.rs`, `security.rs` | Local named-pipe async transport, versioned allowlist protocol, SID/ACL/token verification, and 5-second-TTL service PID cache |
| `operations.rs`, `poller/`, `snapshot.rs`, `background.rs` | Server-side operation dispatch, `HostSnapshotPoller<T>` non-blocking double-buffered polling, coalesced snapshot caches, and host rule/network threads |
| `network.rs`, `disk.rs`, `handles.rs`, `diagnostics.rs` | Server-side ETW network leases, full-process disk snapshots, isolated handle-scan helper processes, and failure diagnostic ring |
| `sensors/`, `driver/` | Fixed PawnIO modules, CPU/iGPU/memory/motherboard register reads, driver probing, installer verification, and 2.0 migration |
| `admin/`, `taskmgr/` | Protected runtime directory and scheduled task for administrator startup, plus Task Manager replacement state machine, launcher, and readiness handshake |

## Installation and Authorization

The service is named `ArgusPrivileged` (`ArgusPrivilegedDev` for development builds). The host requests administrator permission via `ShellExecuteExW` with `runas` only after an explicit action in Settings; canceling UAC neither exits the UI nor modifies the service. Helper arguments are parsed before native window and single-instance handling so an already running UI cannot swallow them.

### Service Copy and Permission Verification

The helper copies itself to `argus-service.exe` under `Argus Privileged` in the known Program Files folder (`Argus Privileged Dev` for development builds), then registers an auto-start LocalSystem service with the quoted absolute path. The service copy does not depend on the installation directory or the portable build's location.

The directory, executable, and `owner.sid` are owned by Administrators and writable only by Administrators and SYSTEM. Verification rejects directory reparse points, untrusted owners, and write access granted to any other account.

Protected paths and registry keys verify owners and writable ACEs against fixed SIDs, trusting only SYSTEM, Administrators, and TrustedInstaller. Administrator startup's protected directory shares this verification.

Program Files's TrustedInstaller owner uses the [fixed Windows Resource Protection SID](https://learn.microsoft.com/en-us/archive/msdn-magazine/2008/november/access-control-understanding-windows-file-and-registry-permissions) `S-1-5-80-956008885-3418522649-1831038044-1853292631-2271478464`. Verification compares SIDs directly so it still recognizes the owner even if account-name lookup is unavailable. Other service accounts or standard users as owner, effective write permissions granted to them, and NULL DACLs are all rejected.

If Program Files or the protected directory or its contents fail verification, the return code encodes both the directory level and specific reason so the UI can identify the top-level directory and how to recover.

The copy source is the currently elevated `argus.exe`, and write-protection on the target directory takes effect after copying. Installed builds default to Program Files, where the installer verifies target and ancestor directory permissions before writing (see [Installer](../development/release.md#installer)); portable builds do not verify their source path—for the security boundary when placed in a standard-user-writable folder, see [Risks of the portable version](../guide/settings/permissions.md#risks-of-the-portable-version).

### Authorized Account and Scope

`owner.sid` records the Windows account of the UI process that initiated installation, even if another administrator's credentials are entered in the UAC prompt. Only a user account SID (`S-1-5-21-…` or Microsoft Entra `S-1-12-1-…`) is accepted; group and built-in SIDs are rejected.

The service validates callers by account and token. Other local programs running under the same account at Medium or higher integrity can also invoke the fixed administrative operations continuously. Other accounts, Low-integrity processes, restricted tokens, and AppContainer tokens (sandboxed processes of the same account) are rejected.

These administrative operations apply machine-wide:

- End, suspend, or resume any non-critical process
- Change priority, I/O priority, memory priority, and CPU cores (CPU sets) of any process
- Start, stop, delete, or change the startup type of any service (protecting only Argus's own service)
- Close any IPv4 TCP connection
- Query file locks as SYSTEM

Authorization therefore grants that account a subset of administrator capabilities, which the installation confirmation dialog lists item by item.

The authorized account cannot use the service to execute arbitrary programs, write arbitrary files, change service binary paths, or load drivers. Registry writes are limited strictly to `Start` and `DelayedAutostart` under an MSIX packaged service's own registry key: before writing, the service confirms via SCM that the target belongs to an app package and has no Windows launch protection, then commits the configuration in a single transaction.

### Failure Recovery Actions

Installation and every service update configure Windows service failure recovery actions, backfilling services registered by older versions upon update. If the service process exits unexpectedly, SCM restarts it after 5, 15, and 60 seconds, and stops restarting from the fourth failure onward. The failure count resets after 24 hours without another failure. Clean stops do not count as failures, so services stopped during updates or uninstallation are not restarted. If writing recovery actions fails, a diagnostic is logged without aborting installation or update; if deleting recovery actions fails, the update aborts so a new binary failing at startup cannot trigger a scheduled restart that launches the rolled-back binary again.

When an error occurs during initialization or runtime, the service reports `SERVICE_STOPPED` with an error code before exiting. Because SCM runs recovery actions only on crashes by default, `SERVICE_CONFIG_FAILURE_ACTIONS_FLAG` is enabled as well so error-code exits also count as failures, while clean exits returning 0 still do not. Although Microsoft's documentation states that this flag takes effect on the next system boot, testing on Windows 11 25H2 confirmed that exiting with an error code triggers recovery actions immediately after configuration without a reboot.

## Updates, Repair, and Uninstallation

Both updates and uninstallation stop the service first, waiting for both SCM's stopped state and the service process to exit so mapped executables are never replaced or deleted while still in use.

### Replacing the Service Executable

Updates replace the service binary in this order without changing SCM registration:

1. Write the new binary completely to `argus-service.new.exe`.
2. Stop the service.
3. Hard-link `argus-service.exe` to `argus-service.old.exe` (or `.old-2.exe` upward if that file cannot be removed).
4. Atomically rename the new binary to `argus-service.exe`.
5. Stop the service once more, then start it.

If the new binary fails to start, the service is stopped, `.old` is atomically renamed back to `argus-service.exe`, and the previous running state is restored. If the original service binary was already missing, there is no version to roll back to and the new binary is kept.

The second stop in step 5 guards against a failure-recovery restart scheduled before the update began: such a timer cannot be canceled and could fire after step 2, launching the pre-rename binary. Verified on Windows 11 25H2, once step 3 creates the hard link, even a currently mapped executable can be overwritten by rename (without the hard link, rename fails with access denied 5). Because the old process keeps running its mapped image and `QueryFullProcessImageNameW` still reports the original path, "service is running" alone cannot distinguish old from new. Since the update flow itself has not started the service yet, any running instance at step 5 must be that old process; stopping it guarantees that whichever side starts the service next loads the new file.

If the service was already stopped before the update, failure recovery actions are deleted prior to replacement so an early exit during new-binary startup cannot schedule an SCM restart and leave a rolled-back binary running; recovery actions are re-applied afterward regardless of outcome. If the installer is interrupted mid-replacement, registration temporarily lacks recovery actions until the next install, update, or repair re-writes them. If an SCM restart starts the service ahead of `StartServiceW`, error 1056 is treated as already running because registration already points to the target binary.

Installation, updates, repairs, and starting from Settings all share one start helper. Because these flows hold full service access rights, `ERROR_ACCESS_DENIED` from `StartServiceW` means Windows denied launching the service binary itself (denying SYSTEM execute access in a test VM likewise makes SCM return error 5 immediately and log Event 7000). This denial often comes from security software and may be transient: in one report on a machine with Kaspersky, a denied start succeeded on reinstall 22 seconds later.

Accordingly, `ERROR_ACCESS_DENIED` on start retries every 2 seconds for up to 30 seconds before rolling back. If still denied, it returns `START_DENIED` and the UI notes that security software may be blocking it, showing the service directory so the user can add an exclusion.

If SCM still points to a 0.5 or earlier filename, the first update writes the new binary as `argus-service.exe`, switches the SCM path to the new binary first, and then stops and starts the service. Because a pre-existing failure-recovery restart can fire either before or after the stop and always launches whatever path SCM currently holds, switching the path first ensures any mid-flight restart launches the new binary—allowing the start helper to accept an already-running service—whereas stopping before switching could let SCM relaunch the legacy copy and report success while the old binary stays running. On configuration or start failure, the helper restores the old path first, then stops the service and restores the previous running state.

### Flushing Registration and Cleanup

SCM changes enter the registry immediately, but the registry flushes to disk lazily: after power loss or a blue screen, disk state could still hold the prior registration. Before deleting any service binary, the helper re-reads the binary path currently referenced by SCM and calls `RegFlushKey` on `HKLM\SYSTEM\CurrentControlSet\Services` to commit it to disk. If flushing fails, no files are deleted.

Once flushed, unreferenced binaries in the directory are cleaned up, including leftovers from earlier failed deletions or interrupted updates: `argus-service.new.exe`, `argus-service.old.exe`, and legacy `argus-service-<PID>-<timestamp>.exe`.

Once SCM points to `argus-service.exe`, `argus-service.exe` is only ever replaced atomically, so at any instant of power loss the binary referenced by the on-disk registration exists.

### Uninstallation

Uninstallation proceeds in this order:

1. Confirm that the same-named service indeed points to Argus's dedicated directory.
2. Restore Windows Task Manager.
3. Stop and delete the service.
4. Close the helper's service handle and wait for registration to disappear.
5. Flush the deletion to disk.
6. Only after flushing, delete files: remove the authorization record first, then all service binaries, [hardware probe records](#hardware-probe-records), and lock files, and remove the directory if empty.

Uninstallation never deletes directories recursively. If a file cannot be deleted, cleanup continues with the remaining files and reports the error.

If another program still holds a handle to the service, registration stays marked for deletion: SCM sets `DeleteFlag`, refuses future starts, and removes the registration once handles close or Windows restarts. Files are still deleted, and status queries return `deletePending`.

If installation finds no service registration yet sees a leftover authorization record or service binary, those files come from an incomplete uninstall or install: the authorization record is rewritten for the installing account and leftover binaries are cleaned up.

### Damaged Installations and Repair

When the service is registered, status checks inspect the service directory, authorization record, and the binary referenced by SCM in order. If the directory is missing, the authorization record is missing or does not contain an account SID, or the binary is missing, status returns `broken`.

`broken` includes the missing item (`damage`), raw error code, and available repair action (`repair`), and the diagnostic log records the missing item and path. The repair action depends on the authorization record:

- **Still points to the current account**: repair is `update`.
- **Missing**: repair is `repair`. The UI shows the same authorization confirmation as installation; after elevation, the helper recreates the service directory, restores Task Manager, writes the authorization record for the initiating account, and runs the update flow.
- **Points to another account**: no repair is offered; uninstall remains available.

`update` and `start` require the authorization record to exist and match the initiating account, stopping before modifying the service otherwise. If the service is running while its authorization record is unusable, the host treats it as disconnected.

### Services Deleted from the Registry

When SCM can still open the service by name yet its key under `HKLM\SYSTEM\CurrentControlSet\Services` no longer exists, another program (such as security software cleanup, a registry cleaner, or an uninstaller) deleted the registry key directly. SCM keeps the ghost entry until Windows restarts: querying config and starting fail with `ERROR_FILE_NOT_FOUND`, while creating a service with the same name fails with `ERROR_SERVICE_EXISTS`.

Status queries treat this as `notInstalled`—matching post-reboot state—and log the condition. The host does not connect to such a service, and the installer's service refresh skips it.

Install and uninstall delete the leftover SCM entry first; if the service is stopped, it vanishes immediately without rebooting. If the service is still running, its config cannot be checked for ownership: it is stopped only if its running process is the binary inside Argus's service directory; otherwise the operation refuses and leaves it running. Remaining steps match a clean state: install rewrites the authorization record for the current account, and uninstall deletes files in the service directory.

### Ownership or Permission Anomalies

If the directory or authorization record's owner or permissions were altered, or a same-named service does not belong to Argus, status returns `unavailable` with the error reason while keeping uninstall available.

Uninstallation verifies ownership using SCM's fixed service name, service type, account, and binary path, restores Task Manager, stops and deletes the service, and removes known files via the isolated cleanup path. Uninstall hooks always invoke the currently installed `argus.exe` for recovery checks.

Install, update, repair, start, and service connections continue enforcing owner and ACL checks. Revocation never alters system directory permissions and never executes binaries from a damaged runtime directory.

### Installing and Uninstalling Along with Argus

The service is installed separately from the GUI. When the installer's post-install hook detects the service's registry key, it runs `argus.exe --argus-service-refresh` under the installer's existing administrator rights to update the service, keeping the authorized account recorded in `owner.sid`; failures do not block installation.

If the service binary is missing while `owner.sid` is intact, this refresh repairs the service as well. If `owner.sid` is missing, the installer leaves the service untouched because it cannot know which account should be authorized; when Argus starts and sees `broken`, it shows a bottom-right notice and offers Repair and Uninstall in Settings.

This step uses the same helper as **Update service** in Settings. If Task Manager replacement is enabled, the launcher, recovery tool, and UI copy are updated to the new version first before updating the service; the IFEO value stays unchanged and replacement remains on—see [Task Manager Replacement](task-manager.md#updates-and-uninstallation). If the update fails, the GUI detects the version mismatch on first launch and asks whether to update the service.

When uninstalling the GUI, if the NSIS uninstaller detects the service's registry key, it asks whether to uninstall the service as well. If confirmed, it runs `argus.exe --argus-service-remove` through the same UAC helper as Settings, restoring Task Manager first; if authorization is canceled or fails, the user chooses whether to continue uninstalling the GUI or abort.

If no service registration exists yet the service directory still holds an authorization record or service binary (for example, after security software deleted the registry key), the uninstaller removes those files quietly via the same helper without prompting, and failures do not block uninstallation. In-place uninstalls performed during an upgrade skip this step.

## Protected Directory

All Argus executables that run as administrator or SYSTEM live in one directory with fixed filenames so security software can trust paths and identify processes reliably:

```text
Program Files\Argus Privileged\
├─ argus-service.exe            Privileged service
├─ owner.sid, install.lock
├─ argus-taskmgr-launcher.exe   Target of taskmgr.exe's IFEO Debugger
├─ argus-taskmgr-recover.exe    Standalone recovery tool
├─ argus-taskmgr-ui.exe         UI copy launched by Task Manager replacement
├─ argus-taskmgr-probe.exe      Self-test binary during enable; deleted afterward
├─ taskmgr-recovery.json, taskmgr-recovery.txt, and other replacement records
├─ sensor-probes.json           Hardware probe records for kernel sensors
├─ runtime\<AppID>\<Account SID>\   Run as administrator
│    argus-launcher.exe, argus-admin.exe, argus.ico, launch.json, grant.json
└─ setup\                       PawnIO install staging, install lock, and elevation helper failure reports
```

For administrator startup files under `runtime`, see [Administrator Startup](administrator-startup.md). PawnIO is a shared third-party driver installed in its own `Program Files\PawnIO` directory and is not listed here.

The directory may exist solely for administrator startup or kernel sensors. The service, administrator startup, and sensor setup each delete only their own files, and whichever operation empties the directory last removes it. Task Manager replacement's launcher, recovery tool, and records are deleted with service uninstallation, provided replacement has been restored and no other program has taken over the entry point (see [Updates and Uninstallation](task-manager.md#updates-and-uninstallation)).

### Replacing Running Executables

A running executable cannot be overwritten or deleted, but it can be given another name. When updating a running copy (`layout::swap_in`), Argus first creates a hard link `<name>.old.exe` (trying `.old-2.exe` through `.old-9.exe` if occupied), then atomically renames the fully written new file to the fixed name.

The fixed name points to a complete file at every instant, so power loss leaves either the old or new version intact. The old process keeps running, and the `.old` file is removed on the next maintenance pass after it exits. If renaming hits access denied or a sharing violation (security software scanning the newly written file), it retries for up to 1 second.

### Legacy Filenames

Version 0.5 and earlier generated unique names per copy:

- `argus-service-<PID>-<timestamp>.exe`
- `argus-taskmgr-ui-<GUID>.exe`
- `argus-admin-<GUID>.exe`
- `ArgusTaskmgrProbe-<GUID>.exe`

Administrator startup and sensor setup also used separate `Program Files\Argus Runtime` and `Program Files\Argus Sensor Setup` directories. Newer versions still recognize these names and directories and migrate them during post-install hooks or corresponding Settings actions:

- **Service and replacement copies**: switched to fixed names on the next service update.
- **Administrator runtime directory**: moved into `runtime` on the next maintenance or authorization.
- **Sensor setup directory**: temporary files in `Argus Sensor Setup` are deleted by the post-install hook.

The schemas of `taskmgr-recovery.json`, `grant.json`, and `launch.json` remain unchanged; `image` is rewritten to the fixed name while legacy names continue to be read. Record format versions are not bumped.

> [!IMPORTANT]
> Before downgrading to 0.5 or earlier, turn off Task Manager replacement and **Run as administrator** in the newer version first. Older versions only accept GUID-suffixed copy names and read administrator startup records only from `Argus Runtime`, so they cannot use migrated records.

## IPC Boundary

The service accepts requests only over a local named pipe: `\\.\pipe\Argus.Privileged.v1` (`\\.\pipe\Argus.Privileged.Dev.v1` for development builds), rejecting remote connections.

### Pipe Instances and Connections

The first pipe instance is created exclusively; each next listening instance is created before handing off the current connection so the pipe name can never be hijacked.

If a client disconnects before connecting completes, the server disconnects and reuses the current listening instance for subsequent requests; pipe-closed errors on connect (109, 232, 233) are treated as single-connection ends. When the connection cap is reached, the listening instance is likewise reused to keep the pipe name claimed and enforce the instance limit.

The pipe reuses 8 worker threads, deferring thread-local and DLL cleanup until service shutdown. The listener thread does not wait for threads of completed replies to exit. Connection slots return once the server-side pipe handle closes, capping queued plus active requests at 8.

### Access Control and Caller Identity

The pipe ACL grants access only to SYSTEM, elevated Administrators, and the authorized account. The authorized account receives read/write data, read attributes, and synchronize rights—never `FILE_CREATE_PIPE_INSTANCE`; see Microsoft's [Named Pipe Security and Access Rights](https://learn.microsoft.com/en-us/windows/win32/ipc/named-pipe-security-and-access-rights).

Clients verify the pipe server PID against SCM's service PID and cache the verified PID plus a `PROCESS_SYNCHRONIZE` handle in `VerifiedService` (5-second TTL, invalidated immediately if the process exits or pipe identity mismatches) to avoid hitting SCM on every poll or action. The service grants the authorized account only query and synchronize rights on its own process. Clients connect at Identification impersonation level so the server cannot borrow their token to act on their behalf.

The server impersonates the caller over the pipe to verify account SID and integrity level from the actual token, then reverts to self. If reverting fails, the service terminates.

Because impersonation requires reading a request first, after accepting a connection and before handing it to a worker thread, the server checks the client process's own token for integrity level and sandboxing (disconnecting immediately without checking if slots are full). Processes below Medium integrity (the pipe's mandatory label allows read-only opens from such processes but blocks writes) or holding restricted or AppContainer tokens are disconnected immediately without consuming a connection slot or worker thread.

If the client has already exited or its process/token cannot be queried by the service, the connection is handed off normally and decided by post-impersonation verification. Because this pre-check inspects the process token rather than a thread impersonation token, it complements rather than replaces post-impersonation verification: a restricted process is disconnected here even if it connects with a qualifying token. Argus's own clients never impersonate another token when connecting.

### Protocol Version and Limits

The protocol is version 14 (`PROTOCOL = 14`), including `Reply::ProtocolMismatch { protocol }`, I/O and memory priority and CPU set actions, service deletion, and registry startup-type writes for packaged services. The pipe name and version 1 Ping envelope stay unchanged so older services can be discovered and prompted for update. All other requests reject mismatched versions, unknown operations, and unknown fields.

Error replies carry no localized text. System call failures return an HRESULT via `ActionError::Os { code }`, and the UI looks up the Windows system message preferring the UI language and falling back to the account's display language if that language pack is not installed (see [System Messages](../development/i18n.md#system-messages)). Other server-side failures return `ActionError::Failed`, recording the cause in service diagnostics.

Requests are capped at 16 KiB and replies at 1 MiB (to accommodate cumulative network counters and handle results), with up to 8 concurrent requests. Timeouts are:

| Timeout | Duration |
| --- | --- |
| Read | 5 seconds |
| Manual action request | 30 seconds |
| Background rules, network, disk, and sensor requests | 2 seconds |
| Handle request | 20 seconds, plus a separate 1-second connect timeout |

Canceled I/O waits for completion before releasing buffers.

### Read Caching and Coalescing

Native network, disk, and sensor reads each run on their own worker thread. Valid caches return immediately. When expired or empty, at most one request per data class waits for a fresh sample (up to 1.5 seconds); other concurrent requests immediately receive a pending status or empty snapshot. Concurrent requests coalesce into a single refresh.

Refresh and cache parameters:

| Parameter | Network and Disk | Sensors |
| --- | --- | --- |
| Minimum refresh interval | 250 ms | 500 ms |
| Cache TTL | 2 seconds | 3 seconds |
| Idle release of source and cache | 15 seconds | 65 seconds, see [Readings and Counter Baselines](#readings-and-counter-baselines) |

Reading from the cache does not extend its TTL. Before idle release, refreshes happen only on demand so low-frequency background sampling keeps its cadence. Cumulative network and disk counters retain their actual collection timestamps so reading the same frame twice preserves the original rate.

### Process Action Protections

All process actions reuse `InstancePolicy` (PID plus start time) and critical/frozen process blocking rules from `argus-core` (see [Process actions](core/operations.md#process-actions)). Server-side IPC enforces these additional boundary constraints:

- Rejects ending, suspending, or acting on PIDs 0 and 4, the service itself, or the calling client; accepts no `force` parameter to bypass critical-process checks; and forbids stopping or modifying the Argus privileged service itself.
- `IoPriority` accepts only Very low, Low, and Normal; `MemoryPriority` accepts levels 1–5; and `CpuSets` accepts all cores, P-cores only, or E-cores only (rejecting read-only `custom`).

Services speaking older protocols reject requests before execution so the host falls back to local permissions via its existing compatibility path rather than letting older checks bypass new protections.

### Lost Replies and Older Protocols

If a reply is lost after sending a process action, rule, or service control request, the outcome is unknown and the host forbids replaying it.

When a non-Ping request has a mismatched protocol version, the service must reject it before executing: clients speaking version 13 or newer receive `Reply::ProtocolMismatch { protocol }` and detect incompatibility in a single round-trip, while older clients have their pipe closed so they follow up with a version 1 Ping. Only after confirming an older protocol does the host fall back to local permissions; if local permissions are insufficient, it returns `AppActionError::ServiceOutdated` (`HostActionError::ServiceOutdated` in the UI) and prompts **Update service**. Rules also fall back to local execution until that service process exits.

Periodic network, disk, and sensor reads do not send a follow-up Ping on every error. When a read disconnects (errors 109, 232, 233) and the service process's protocol is not yet determined, `VerifiedService` sends one Ping and remembers the protocol version returned in Pong for that service process; pure timeouts (1460) do not trigger a Ping. Services with a different protocol thereafter receive only Ping while other requests immediately report incompatibility, keeping the verified PID and handle cached until the process exits or the service is updated from Settings.

Once a definite conclusion is reached, no more follow-up Pings are sent. If a Ping times out or disconnects, no conclusion is recorded, and no further follow-up Pings are sent to the same service process for 10 seconds—multiple simultaneous disconnects coalesce into one Ping—retrying only if another disconnect happens after the cooldown expires.

Periodic collection, read-only handle queries, and idempotent Task Manager recovery are handled as described below. `pipe_server.rs` uses a child process to test rejection of wrong-version requests.

## Disk Details

`DiskDetails { index }` accepts only a physical disk index from 0 to 4095, from which the service constructs the `PhysicalDrive` path—accepting no arbitrary paths, IOCTLs, or write payloads. The service executes at most one disk-details request concurrently (2-second per-command timeout, 20-second total budget), running fixed read-only ATA/SAT/SCSI supplemental queries; for command scope, returned structures, and host fallback logic, see [Disk details API](core/disk-details.md).

## System Task Manager Replacement

The service exposes only a fixed restore action for Task Manager replacement; enabling goes through the administrator maintenance helper. Uninstalling the service restores the system entry point first; updating the service updates an enabled, intact replacement in place while restoring any other state first. For the state machine, standalone binaries, and verification boundaries, see [Task Manager Replacement](task-manager.md).

## Handle Queries

`FindHandles` is a read-only request using the service's account and integrity verification. When the service is unavailable or the query fails, the host retries under the current account's permissions while preserving the service error. If the protocol version is outdated, Settings offers to update the service.

### Helper Process

Each scan launches the executable in helper mode, branching before native window, single-instance, and sampler initialization. The child waits for a start byte so the parent can assign it to a kill-on-close Job capped at 1 process and 256 MiB private memory before releasing it. The child creates no window and pins its working directory to the system directory so it never locks the folder being queried.

Handle duplication, name queries, file info, and handle closing all happen inside the helper. The helper emits a progress cursor before querying and streams matches as found; the parent reads available bytes via `PeekNamedPipe` to avoid spawning a reader thread that could block indefinitely.

If a single cursor makes no progress for 500 ms, the helper is terminated, matches found so far are kept, and scanning resumes after that cursor, up to 4 restarts. Preparation is capped at 3 seconds, the controller total budget is 15 seconds, and the helper itself has a 12-second budget. Timeouts and early exits return whatever results were collected; process creation and resource cleanup time are excluded from the scan budget.

### Reading the Handle Table

`argus-core::handles` reads the handle table via `NtQuerySystemInformation(SystemExtendedHandleInformation)`. The `File` object type index is detected dynamically from the helper's own `NUL` handle. Struct layouts follow [phnt](https://github.com/winsiderss/phnt/blob/master/ntexapi.h), validating returned length and entry count before reading.

When the system handle table exceeds 64 MiB, the scan switches to opening processes individually and calling `NtQueryInformationProcess(ProcessHandleInformation)`. A process leaking millions of handles can inflate the global table to hundreds of megabytes at 40 bytes per entry. Per-process enumeration requires `PROCESS_QUERY_INFORMATION` and `PROCESS_DUP_HANDLE`; inaccessible processes are skipped and each process's table is capped at 128 MiB.

After opening a source process and verifying its creation time, each handle is duplicated with `DuplicateHandle`. After re-checking type and skipping pipes and devices, `NtQueryObject` queries the name. Only the duplicate is closed, never the source handle.

### Matching Rules

Files compare volume serial and file ID first to detect hard links, falling back to name matching when file IDs are unavailable. Directories match themselves and descendants on path-separator boundaries so `folder-other` never matches `folder`.

Results include PID, creation time, process name, first matching path, and handle count; Restart Manager results still supplement loaded modules and similar references.

### Scope and Limits

Each parent process runs at most one handle scan at a time. Checked and skipped candidates are capped at 200,000 combined, at most 128 processes are returned, and long names or paths are truncated for display.

Scans reject network paths, device paths, relative paths, alternate data streams, and path traversal. Targets must resolve to `\Device\HarddiskVolume…` and are opened with `OBJ_DONT_REPARSE` so directory junctions cannot redirect SYSTEM to a remote share. The UI merges Restart Manager and handle-scan results by PID and start time; for known scan coverage limitations, see [Known Issues](../known-issues.md).

## Automatic Rules and Network Sampling

The rule thread and network reader thread in `background.rs` run in the background on the host, handing only the latest results to the sampling thread.

### Rule Thread

The host's `RuleRunner` thread matches rules by PID, creation time, and name. When no enabled rules with actions exist, an atomic flag lets the sampling thread skip target construction and worker wakeups altogether; when enabled rules exist and the thread is busy, only the latest snapshot is retained, and RPCs run after releasing config and stats locks. When rules are edited, already-sent actions may complete while unsent legacy actions and old-version stats are discarded.

Each match sends one `ApplyRule` request: efficiency mode first, then explicit priority, verifying process instance identity on both steps. After a transport failure, remaining targets in that batch are marked failed without waiting on repeated timeouts against the same service, and uncertain actions are never replayed automatically. The next rule save or a change in service PID or availability re-evaluates existing processes and resets previous stats.

### Network Counters

On its first `NetworkSnapshot` request, the service starts its own ETW session—`Argus Service Network` in release builds and `Argus Service Network (dev)` in development builds. Startup cleans up any leftover same-named session, 15 consecutive seconds without reads closes the session, and shutdown waits for the consumer thread to exit.

If ETW fails to start or the consumer exits, the service returns unavailable. When ETW slots are exhausted, retry intervals back off from 30 seconds up to 10 minutes. The first request after an idle period attempts startup immediately, preserving the active fault's attempt count and backoff progress if it still fails. For error categories and diagnostic fields, see [Network traffic](core/process.md#network-traffic).

Network replies carry the source epoch, source clock (microseconds), cumulative sent/received bytes for up to 8192 PIDs, and counter generations. Only the service's network thread drains raw deltas from the tracker; multiple clients read the same cumulative counters without consuming each other's data. Entries idle for 30 seconds are reclaimed and get a new generation if they reappear; exceeding capacity or overflowing counters shuts down the source and returns unavailable.

The host's `NetworkClient` keeps at most one pending read and one completed result. Neither while local ETW is starting nor while it is available does the host query the service. Once local ETW is confirmed unavailable, the sampling thread reads the background cache, computes rates using the source clock, and passes them to the UI and history. A source change or a changed PID creation time resets the baseline, and reading the same snapshot twice does not double-count bytes.

Background IPC and service caching add latency, so rates preserve actual source timestamps. Host cache entries expire after two sampling intervals plus 2 seconds (using the longer of the current and previous interval). If the service disconnects and returns empty results, network columns hide, and the first sample after recovery serves only as a baseline to avoid false spikes.

## Per-Process Disk Read and Write

`DiskSnapshot {}` takes no parameters. Replies contain only the source monotonic clock plus PID, creation time, and cumulative read/write bytes for up to 8192 processes—never paths, command lines, or account fields from full process info. Query failures reply with `DiskFailed`, carrying only the failure category and NTSTATUS.

The fallback source is the disk-counter extension of `SystemFullProcessInformation`, separate from generic I/O. The service creates no trace sessions, loads no drivers, and changes no system accounting flags.

### Rate Calculation

When regular process queries already provide valid disk counters, the host uses them directly without calling the service. Otherwise, `DiskClient` reads on a dedicated thread: querying full process info directly when elevated, or through the authorized service when standard. The sampling thread reads only the cache and computes rates.

Old values are never reused when the cache exceeds two sampling intervals plus 2 seconds, the service is unavailable, counters move backward, or process identity changes. The sampling interval is the longer of the current and previous intervals, so the first tick after returning to the foreground still accepts the snapshot fetched on the last background tick.

First observations and long gaps establish a fresh baseline. A long gap is more than 35 seconds—the maximum 30-second background interval plus sampling jitter.

Processes absent from the previous snapshot whose creation time is later than that snapshot's timestamp start from a zero baseline, converting the `GetTickCount64` source clock against local wall time. New processes therefore report rates on the very next snapshot, matching regular process queries.

Header and app-group totals sum only processes with readings, showing missing only when all are missing rather than treating missing values as zero.

### Failure Logging

The host logs the failure source, NTSTATUS or Win32 error code, and categories such as record-bounds or response-type errors, once per cause per running instance (up to 8 entries). The service includes the failure reason in its reply. Without the service or administrator rights, privileged queries are marked unavailable. The service validates record bounds before reading fixed-size fields from extended records.

## CPU Kernel Sensors

`SensorSnapshot {}` uses the same protocol version and token verification and rejects extra fields. The service returns fixed-schema temperature, voltage, current, power, clock, limit status, per-core readings, fan speeds, and motherboard sensor readings. Modules, registers, and IOCTLs are fixed server-side.

### PawnIO Modules

Modules are pinned to PawnIO.Modules 0.2.12, embedding 9 signed binaries at compile time: `IntelMSR`, `IntelMCHBAR`, and `IntelPCHThermal` for Intel processors; `AMDFamily10`, `AMDFamily17`, and `RyzenSMU` for AMD processors; and `LpcIO`, `SmbusI801`, and `SmbusPIIX4` for motherboards and memory. The [PawnIO modules directory](../../crates/argus-service/vendor/pawnio) holds pinned SHA-256 digests, upstream version, full corresponding source, and LGPL license; the notices script checks file digests as well.

CPU calls are limited to register reads and fixed SMU table locate, refresh, and read operations. Although `IntelMSR` since 0.2.12 permits writes to registers such as temperature targets and turbo/uncore ratio caps, the service invokes only its read entry points. `IntelPCHThermal` is read-only with no inputs—the module selects registers by chipset model, and the service converts readings by the returned register type. SMN and SMU accesses coordinate with other monitoring tools via `Global\Access_PCI`, waiting at most 20 ms. Other entry points exposed by the modules are never opened over IPC.

AMD SMN temperatures retain the last valid reading per register. If waiting on the PCI lock times out or a read is invalid, the service may reuse that reading: readings younger than 3 seconds are reused as usual; once 3 seconds old, a reading is reused only on the first consecutive failed read and only while it is younger than the counter baseline validity window (`COUNTER_GAP`, 65 seconds). In the tray or when minimized, the host requests sensors every 5 seconds by default and at most every 30 seconds, so the previous reading is usually already 3 seconds old; a single bus contention with another monitoring tool still shows the previous reading. Package temperature is computed by subtracting the model's offset from control temperature.

### Comet Lake Integrated GPU Registers

`IntelMCHBAR` integrated GPU reads run only on single-socket Comet Lake S/H (Family 6, Model A5h) following Intel 615212-003, reading only these fixed registers:

| Register | Content |
| --- | --- |
| `5948h` | Frequency and VID |
| `5980h` | GT temperature |
| `5998h` | Frequency capabilities |
| `5918h` | Shared memory clock |
| `5848h` | GT activity counter |
| `5858h` | Media activity counter |
| `5900h` | Limit status |

The service never substitutes CPU temperature for GPU temperature, never writes registers, never clears latched flags, and never wakes the GPU. Activity counters use the 24 MHz timebase specified in sections 9.8/9.9 divided by elapsed sample time, resetting baselines after failures, counter resets, or long gaps.

Integrated GPU fields return as optional `CpuSensors.integratedGpu` data; older services omitting it are treated as unavailable without changing the request. The host matches readings by Intel vendor ID, PCI `0:2:0`, and sole matching adapter, never applying them to discrete GPUs or multi-socket systems.

### Comet Lake Integrated GPU Clocks and Power

The GPU page separates current clock fields from capability ranges. When the frequency field reads zero, both core clock and unslice clock display 0 MHz (RC6 sleep and slice gating can both produce zero). Current ratios convert using the nominal 16.666 MHz step from section 9.32, and capability ranges use the 50 MHz step from section 9.38.

In `5918h`, the QCLK ratio is `[6:0]` and reference select is bit 7. Configured memory clock displays `DCLK = QCLK / 2` per section 9.41, with DDR transfer rate at roughly twice DCLK. Because this layout has no confirmed measured base-clock source, `5F60h` is not read and other generations' `[9:2]`/bit 10 bitfields are not applied.

GT/media activity rates do not overwrite Windows engine utilization. Integrated GPU RAPL power prefers valid PP1 energy deltas read directly by the service, falling back to Windows counters when absent; valid direct readings still take precedence when Windows reports zero, while native vendor readings keep their higher priority.

### Readings and Counter Baselines

**Kernel sensors** is off by default. On the first request, the service opens an already-installed PawnIO device; the collection thread never installs or starts the driver. Module-load failures retry after 30 seconds—or immediately if driver presence or version changes—and modules are released after 65 seconds without requests.

Delta baselines for energy, APERF/MPERF, and integrated GPU activity counters stay valid across gaps up to 65 seconds. That 65-second window covers the host's longest background interval (30 seconds) missing one tick plus request jitter, so readings while minimized or in the tray still report power and effective clocks. Longer gaps (such as sleep) reset baselines.

During refreshes, a still-valid full snapshot is reused; without one, `Pending` is returned while underlying `NoData` and error states pass through unchanged. GUI reads run on a dedicated thread so the sampling thread never waits on RPC.

### Memory Sensors

Protocol version 14 adds parameterless `MemorySnapshot {}`, reusing the same account and process verification. `memorySnapshotAvailable` in the CPU snapshot indicates that the service handles this request; development services lacking the flag continue returning existing data while Memory details prompts to update. Once kernel sensors are enabled and the CPU snapshot is ready, the client requests memory readings alongside regular sampling at least 2 seconds apart, continuing across page switches and following background sampling intervals when minimized or in the tray.

A dedicated client thread collects replies. The result of each sampling request is collected on the next sample, and cached results stay valid for 5 seconds or three sampling intervals, whichever is longer; with a fixed 5 seconds, about half the results would expire at the tray's default 5-second interval. On the server, the first request spawns a dedicated reader thread that reuses snapshots within 1.5 seconds and releases modules only after 65 seconds without requests, the same as CPU sensors. At the 30-second background interval, the service therefore keeps the opened modules, the sensors already found, and the retry intervals, without reopening modules and rescanning the bus on every request. Timings and temperatures report independent statuses; the endpoint accepts only fixed requests, with modules, controllers, registers, and read/write direction fixed server-side.

Intel timings come from `IntelMCHBAR` and AMD timings from SMN reads via `AMDFamily17`, holding `Global\Access_PCI` during PCI configuration and AMD index accesses. For per-generation layouts and references, see [Memory controller](core/hardware.md#memory-controller).

`SmbusI801` and `SmbusPIIX4` transfers are restricted to identity, configuration, and temperature registers on DDR4 and DDR5 sensors, waiting at most 10 ms on `Global\Access_SMBUS.HTP.Method` before access. On AMD systems only the primary port is read, skipping secondary ports. The driver modules manage temporary bus-controller access state internally; the service never switches SPD pages, enables sensors, or writes to DIMMs.

Intel server and HEDT platforms (X99, X299, W790, and the corresponding Xeons) do not scan for DIMM sensors: on these platforms the DIMMs sit on the processor memory controller's own SMBus and cannot be found on the chipset bus.

After an initial discovery pass, only recognized addresses are polled, re-probing every 60 seconds and adding newly recognized addresses. When a full scan recognizes no sensors, the temperature status is Unsupported. When the bus is busy, the port is not the primary port, or a read fails, each address keeps its last reading from within 10 seconds; after 10 seconds of consecutive failures the bus is closed and rediscovered 60 seconds later.

### Processor Coverage

Both vendors support up to 256 logical processors per pass. The AMD collection thread sets and restores affinity per processor group within a 500 ms loop budget, reading node 0 on single-socket systems only without guessing unknown CCD or voltage layouts.

Intel package temperature, power, power limits, and Ring metrics are read by a dedicated thread pinned to logical processor 0 in group 0. Each logical processor uses its own worker thread that binds on first read and keeps its affinity across subsequent reads, covering up to 256 logical processors. Worker threads refresh on demand, release modules and affinity after 65 seconds of inactivity, and clear stale readings after 3 seconds.

Aggregation groups data by physical core; SMT effective clock and C0 activity average only when all sibling threads have valid readings. If one thread's initial affinity migration stalls, the remaining cores and package readings keep refreshing.

### Host Polling

Host sensor polling runs independently on the active sampling interval so slow regular process/device collection never pauses service requests; turning off **Kernel sensors** or exiting the client stops polling.

On the first sample after returning to the foreground, polling switches to the foreground interval and triggers an immediate request. That tick still evaluates cache staleness against the previous background interval so it displays the latest background reading, and the next tick shows the fresh reading. If lock contention occurs between sampling and cache publication, the last obtained snapshot and its original receive time are reused, still expiring on timeout.

### SMU and Motherboard Sensors

SMU tables are parsed only against the 73 embedded exact-version layouts in the [CPU layouts directory](../../crates/argus-service/vendor/cpu-layouts), never applying adjacent versions to unknown firmware. Fields are validated for finiteness and unit ranges; bus contention reuses readings up to 3 seconds old, and transient APU table-refresh rejections wait briefly and retry once. Full tables and physical addresses never cross IPC, and large Threadripper tables read only the first 4 KiB page. Per-core energy is counted per physical core while APERF/MPERF are sampled per logical processor and merged so SMT-shared power is never double-counted.

Granite Ridge `0x00620205` (dual-CCD 16 slots), `0x00620105` (single-CCD 8 slots), single-CCD Raphael `0x00540104` (8 slots), and 6-core Vermeer `0x00380905` each use their own dedicated mapping. `0x00620205` does not reuse `0x00621202`'s header and power layout, does not treat FIT as live frequency, distinguishes SoC set voltage from SVI3 telemetry voltage, and omits unconfirmed EDC/VRM/L3 candidates.

CCDs with disabled cores read the disable bitmap through existing PawnIO modules using the [ZenStates-Core fixed register layout](https://github.com/irusanov/ZenStates-Core/blob/869b7e82572337e5a673e92230edc92bddf0e44b/Cpu.cs#L251). The service validates `CoreId` and slot per CCD and skips disabled slots (zero voltage, 100% CC6); if the bitmap is missing or inconsistent, per-core fields remain unknown and retry while package-level readings continue displaying.

Nuvoton sensor access coordinates via `Global\Access_ISABUS.HTP.Method`, waiting at most 20 ms. Chip ID, BAR, vendor ID, and fixed registers are verified before reading; only configuration selectors, bank selectors, and monitoring I/O gates are temporarily adjusted and then restored. No PWM, fan-curve, or arbitrary port writes are exposed.

ITE support currently covers IT8728F only, sharing the same lock. The service first reads the chip ID without sending an entry sequence. If an ITE chip answers at this point, the firmware has left it in configuration mode: the service sends it neither the Nuvoton nor the ITE entry sequence, and does not exit configuration mode after reading. Only when the chip does not answer does the service enter configuration mode with ITE's four-byte sequence, exiting via register `02h` when done.

This matches the [Linux it87 driver](https://github.com/torvalds/linux/blob/master/drivers/hwmon/it87.c). On some motherboards, the second ITE chip (IT8790E, IT8792E/IT8795E, and early IT87952E) is placed in configuration mode by the firmware, and entering or exiting configuration mode freezes the whole machine.

The service reads the base address of the Environment Controller (logical device 4) only if already enabled, and then restores the original logical device. Each sample verifies vendor register `58h` equals `90h` before reading five 16-bit fan tachometer counts without writing configuration or monitoring registers.

Fans are reported by hardware channel index. Motherboard voltages and temperatures are reported only when board vendor, model, and chip ID match: voltages apply their divider ratios, and temperatures verify multiplexer sources before reading fixed fallback registers. Battery monitoring leaves firmware's existing enablement state untouched.

### Hardware Probe Records

Super I/O chip detection, DIMM sensor scanning, and chipset temperature reads all access shared hardware buses and can freeze the whole machine on a few motherboards. When that happens, the log has no time to reach disk, and after the next sign-in Argus starts automatically and repeats the same probe.

Before each service process runs one of these probes for the first time, the service writes the probe name to `sensor-probes.json` in the protected directory (writing and flushing `sensor-probes.new` first, then replacing the original file), and waits for the bus lock and accesses the hardware only after the write reaches disk; the file is never written while holding the bus lock. If creating, writing, or replacing fails, the probe is not run this time: motherboard Super I/O detection and chipset temperature are not tried again in this service process, DIMM sensor scanning tries again after writing the record anew on the next scan, and other sensors are read as usual.

The 3 minutes count from when the bus lock is acquired and probing actually starts. While waiting for the bus lock, each sample requests it again and the record is kept; a record no longer requested for a full 3 minutes is cleared, and the record must be written again before probing once the bus lock is acquired later. The record is cleared once the machine keeps running for 3 minutes after probing starts, or the service stops normally (including at shutdown).

If the service finds an uncleared record at startup, the previous service process ended abnormally shortly after the probe. The same version then skips that probe, and the log records `sensor probe preceded an unclean stop` followed by `sensor probe skipped`. A power loss or system crash while waiting for the bus lock or within 3 minutes after probing starts likewise causes the probe to be skipped.

Updating to another version, or uninstalling and reinstalling the privileged service, retries skipped probes. If the record cannot be written, the log records `sensor probe record` and `sensor probe not recorded`.

## Preparing the PawnIO Driver

When the user enables the switch, the host confirms the privileged service is running and authorized before checking PawnIO. If installation or startup is needed, it launches a standalone UAC helper with `--argus-sensor-driver-manage`, or `--argus-sensor-driver-replace` after the user agrees to replace another program's registration (see [Replacing Another Program's Registration](#replacing-another-programs-registration)). Neither mode accepts extra arguments, custom install paths, download URLs, or custom service names.

### Package Download and Verification

The pinned package is [PawnIO 2.2.0](https://github.com/namazso/PawnIO.Setup/releases/tag/2.2.0), with URL, size, and SHA-256 stored in the [installer manifest](../../crates/argus-service/vendor/pawnio/installer.json). Downloads allow only HTTPS on fixed GitHub release domains; after size and full digest match, WinVerifyTrust verifies the Authenticode signature and certificate revocation status.

### Installation and Startup

The installer is written into a staging folder under the protected `setup` directory writable only by Administrators and SYSTEM, holding a read-only file handle before execution to prevent tampering. Arguments are fixed to `-install -silent`.

Multiple Argus instances share an install lock. After waiting for the installer to exit, only files and folders created for this run are cleaned up without ever terminating a driver installation early; the install lock is then deleted, removing `setup` and the protected directory if empty.

Startup accepts only the `PawnIO` kernel service, verifying its protected official driver location and minimum version without overwriting a different service type of the same name. Compatible versions also verify the service's PnP device: both the service and device must be healthy to be considered ready; if the device is disabled, Argus prompts the user to enable it in Device Manager and retry.

### Repairing Device and Installation Records

Because the driver creates `\Device\PawnIO` only inside `AddDevice` for the `Root\PawnIO` device node, starting the service after that node has been deleted will not recreate the device, and the official installer exits with code 183 without recreating the node if the same version is already registered.

Therefore, when the installed driver version is not newer than the pinned installer, the helper runs `-uninstall -silent` with the pinned installer first and then `-install -silent` to rebuild the node, re-checking state once after downloading. Uninstall clears the registration while leaving the service and driver package intact, returns 0 even if unregistered, and can be retried if interrupted. Newer driver versions are never downgraded and report not ready instead.

Before installing or repairing, Argus checks `DisplayVersion` under `Uninstall\PawnIO` across both registry views. If the highest registered version exceeds the pinned installer, Argus prompts to repair using that version before requesting elevation or downloading, and checks again after downloading to avoid disturbing a newer version just installed by other software.

When another program deletes the `PawnIO` service or rewrites its driver path, the official uninstall entry may still remain. When the installer returns 183, Argus runs uninstall and then install once only if the registered version is verifiable and not newer than the pinned package; if the entry is missing, unverifiable, or still returns 183 on retry, it reports a registration conflict. When the version field alone is missing, the official installer may backfill it directly on initial install.

When the driver is stopped and its device reports Code 39, Argus checks `DEVPKEY_Device_DriverInfPath` on the service's sole present device, locates the bound `pawnio.inf` via `SetupGetInfDriverStoreLocationW`, and inspects the driver-store folder hierarchy—prompting to remove the damaged package only when the package folder exists and lacks `PawnIO.sys`. At that point the installer may already have repointed the service to `System32\drivers\PawnIO.sys`, so re-running it would keep reusing the damaged package.

Argus leaves the shared driver package in place; for manual removal steps, see [Troubleshooting the driver and device](../guide/settings/kernel-sensors.md#troubleshooting-the-driver-and-device). Whenever setup fails or the installer returns a non-zero exit code, diagnostics log each install and uninstall exit code, pre- and post-operation uninstall versions, and device and driver-package states.

Device enumeration passes `CM_GETIDLIST_DONOTGENERATE` to inspect only existing device nodes. After startup completes, a fixed version IOCTL confirms device accessibility. The enabled setting is saved only after readiness is confirmed.

Turning off the switch or uninstalling Argus leaves the shared PawnIO driver installed on the system. For sensor semantics, see [Hardware Data](../guide/hardware-data.md).

### Replacing Another Program's Registration

Because PawnIO's device name and service name are fixed, only one copy can exist on a system. Peripheral or hardware utilities may register `PawnIO` directly via `sc create` pointing to a bundled driver file (often 2.0 or 2.1) with no INF, device node, or uninstall entry. If the service type or filename does not match, or the version cannot be verified, the check reports the specific reason without touching the service.

Only when the driver resides outside supported directories (`ForeignDriverReason::ThirdPartyLocation`) does Settings explain the situation and ask whether to replace it with the official version. After user confirmation, the helper downloads and verifies the package, re-checks that the same registration is still present, requests the driver to stop (waiting up to 10 seconds), and runs the official installer. The installer repoints the service to the official driver in the driver store and creates the `Root\PawnIO` node and uninstall entry, leaving the third-party driver file untouched.

- If the driver stopped, the installer returns 0 and the driver can start immediately.
- If the driver is still held open by another app or loaded by PnP and cannot stop, the installer returns 3010 and prompts to restart Windows.
- If the other program later repoints or deletes the service again, re-enabling prompts once more and recovers via the 183 handling above.

At no point is the other program's driver file started, modified, or deleted. Official modules behave identically across PawnIO 2.0.1, 2.1.0, and 2.2.0, and 2.2.0 also exposes the legacy `\\.\PawnIO` path, so software using official modules normally keeps working after replacement.

### Reusing an Already Running Driver

An already running PawnIO driver is verified first against the live device via the fixed version IOCTL: if it meets the minimum version, its PnP device is healthy, and re-checking confirms the service is still running, it is reused directly. Standard-permission hosts obtain the optional `sensor_driver_version` from the authenticated privileged service's `Ping` reply; older services omitting that field fall back to on-disk driver pre-checks, keeping replies compatible.

Reuse neither reads nor loads driver files from disk and never changes system directory permissions; logs record device version and file version separately. Disabled devices, reboot-pending states, or services that stopped by re-check preserve their respective errors.

Upgrading an existing driver or starting it from disk validates paths across the file and every ancestor directory, holding the verified path handle open until startup completes. When a directory or file fails owner, write-permission, or reparse-point checks, the return code encodes both directory depth and specific cause so the UI can pinpoint the affected directory and recovery steps, with a separate notice when the install staging directory fails verification. Live-device reuse results apply only to readiness checks; startup flows always re-verify on-disk paths.

### Migrating from PawnIO 2.0

The signed driver in the official 2.0.1 installer lacks a `VERSIONINFO` resource. `driver/legacy.rs` identifies known official x64 and ARM64 binaries by file size and full SHA-256, rejecting any other binary without version info. Migration also requires the driver to live in the default `Program Files\PawnIO`, all uninstall entries present in both registry views to point there with a 2.0 version, and trusted registry key owners.

Default Windows uninstall-key permissions can include write access for Terminal Server User. Before running the legacy uninstaller, the helper temporarily renames the original key, creates a replacement writable only by Administrators and SYSTEM at the original path, copies and re-verifies all values, and removes the old key. Swapping key objects prevents pre-existing write handles from modifying the new copy; if copying fails, the original key is restored, and if the backup name is taken, migration stops while preserving the backup. Unexpected subkeys, registry symlinks, or a competing key created at the original path abort migration without recursively deleting unknown registry content.

Because the [official 2.2.0 installer](https://github.com/namazso/PawnIO.Setup/releases/tag/2.2.0) supports direct upgrades only from 2.1.0, migrating from 2.0 prepares and verifies both the legacy and new packages, re-checks the installation, and runs `-uninstall -silent` with the pinned 2.0.1 installer rather than executing the registry's uninstall command.

The legacy installer's URL, size, and digest are pinned in `legacy-installer.json` and likewise verified for Windows signatures. The child's `TEMP`/`TMP` point to the protected staging directory so cross-volume moves cannot fail. Legacy NTSTATUS return codes map to Win32 errors. Version 2.2.0 is installed only after uninstall succeeds and the old service is gone; if the service is still in use or pending deletion, migration stops and prompts for a restart without killing other monitoring tools or force-deleting the service.

### Enable Failure Diagnostics

When enabling fails, the host appends one read-only diagnostic snapshot to `argus.log` containing:

- Current privilege level, privileged service status, and authorization result
- PawnIO service type, state, and startup type
- Driver path category and permission-check depth
- Numeric version, version resource size and language/codepage, and whether the original filename matches
- Whether the binary matches an official legacy digest, plus file size and SHA-256 when version resources are missing
- PnP device count, started count, problem code, and reboot-pending flag
- Failing verification stage and error code

When version resources are missing, digests are computed only for files up to 1 MiB (larger files are rejected), and matching digests must still pass path and uninstall checks. If a device is marked reboot-pending, a reboot is required even if the service is still running.

The snapshot never loads or starts drivers. It records the actual driver path, rejected parent directory or file, failing API, owner class, and ACE index, type, flags, and access mask, omitting device instance IDs, account names, and free-form resource strings. Paths are length-capped and escaped.

The failure captured during the operation and the state queried afterward are logged separately so re-querying never masks the root cause.

While the switch stays on, if live readings transition to driver-unavailable or module-rejected (for example, the shared driver was stopped, uninstalled, or lost its PnP device), the host's sensor thread appends this snapshot once as well, logging again only after readings recover so background retries never spam the log.

## Verification

Service tests run in isolated environments without modifying the real service registry.

### Unit Tests

`cargo test -p argus-service` uses temporary named pipes and self-spawned child processes to verify IPC, identity and parameter validation, process-instance protection, rule execution, and concurrent caches. Installation, update, repair, and uninstallation use in-memory doubles in `install/{scm,tx,health}.rs` to verify that binaries referenced by on-disk registrations always exist, while step-aside replacement, damaged-installation classification, `DeleteFlag`, and `RegFlushKey` are tested in temporary directories and temporary keys under `HKCU`.

### Example Programs

`cargo run -p argus-service --example sampling_bridge --release` measures the queue submission and cache read overhead added on top of real sampling without configuring rules or installing the service.

`cargo run -p argus-service --example handle_lockers --release -- <absolute path>` prints handle-query results through the same isolated workflow without installing the service or requesting elevation. Regression tests cover helper termination, timeout resume, partial result retention, and per-instance merging.

`cargo run -p argus-service --example inspect_process --release` launches the standard-permission helper process that inspects handles, files, modules, and threads, querying the example itself and verifying the output.

`cargo run -p argus-service --example network_provider --release` compares ETW network sources, logging event metadata, drop counts, and loopback byte counts for a test process without logging payload contents.

`admin_startup` is a smoke-test binary for the administrator startup handoff (built with `--release`) that registers a scheduled task and writes to the protected directory.

> [!CAUTION]
> Run `admin_startup` only in a disposable VM, never on a development machine.

## Diagnostic Propagation

The host logs abnormal service stops and exit codes as observed state transitions. Repeated queries of the same stop keep the recorded state, logging the next fault only after the service restarts, stops cleanly, or is removed. Falling back from local network ETW to the privileged service under standard permissions due to insufficient privileges logs at `INFO`, while ETW startup failures in the service or elevated sessions log as warnings.

### Service Failure Records

The service keeps the latest 32 failure records in memory, up to 4096 characters each. `Ping` replies carry these records in an optional field, and the host deduplicates them by service process identity and sequence number before writing them to `argus.log`. Older services may omit the field and older hosts ignore it without bumping the protocol version.

When network or sensor reads fail, background clients poll diagnostics at most once per minute; normal sampling adds no extra requests. Driver open, module load, and ETW failures preserve raw error codes, and optional module register reads log only their first failure.

### Elevation Helper Failure Reports

Because elevation helpers run before GUI logging initializes, failure details are written to administrator-protected reports under `setup` in the protected directory (creating the protected directory if absent). Using the process handle obtained at launch, the host verifies PID, creation time, and exit code, checks directory and file permissions, and reads the report; if the report is unavailable, both the helper exit code and the report read error are preserved. Reports are capped at 256 KiB, keeping at most the latest 16.

When uninstalling Argus, the uninstall hook runs `argus.exe --argus-sensor-setup-remove` after other helpers to delete these reports, the install lock, and leftover staging folders by name, then removes empty `setup` and protected directories. Legacy `Program Files\Argus Sensor Setup` from 0.5 and earlier is cleaned up under the same rules, as well as by the post-install hook `--argus-admin-refresh` and the PawnIO setup helper.

Cleanup preserves unknown files, makes no changes if a PawnIO installation in another session still holds the install lock, and never blocks uninstallation on failure. Cleanup never creates an install lock, opens the lock file directly as itself, and skips changes if the lock file is a reparse point or hard link.

Settings and the main app still require only the regular diagnostic log. Diagnostic reports and operation outcomes are handled independently, and drivers and directories always undergo the same verification rules.
