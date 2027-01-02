# Privileged Service

`crates/argus-service` provides an optional Windows service that runs in the background as LocalSystem. This page documents its modules, installation and authorization scope, protected directory, IPC boundary, request implementations, verification, and diagnostics. For the user-facing setting, see [Privileged Service](../guide/settings/permissions.md#privileged-service).

## Modules

The service handles authorized process actions, automatic rules, service control and IPv4 TCP disconnects. On demand it queries process user names, handles, per-process network and disk counters and kernel sensors. The following table lists the responsible submodules.

| Submodules | Responsibility |
| --- | --- |
| `lib.rs`, `server.rs`, `pe_version.rs`, `uac.rs` | Service/helper entry dispatch, dev/release isolation, SCM lifecycle, PE version parsing, and UAC helper wrapper |
| `install/`, `registration.rs`, `owner.rs`, `layout.rs`, `folder.rs`, `cleanup.rs` | Service registration and health probing, transactional and step-aside replacement, protected directory layout, authorization records, and reparse-safe cleanup |
| `pipe.rs`, `pipe_server.rs`, `verified.rs`, `protocol.rs`, `security.rs` | Local named-pipe async transport, versioned allowlist protocol, SID/ACL/token verification, and 5-second-TTL service PID cache |
| `operations.rs`, `poller/`, `snapshot.rs`, `background.rs` | Server-side operation dispatch, `HostSnapshotPoller<T>` non-blocking double-buffered polling, coalesced snapshot caches, and host rule/network threads |
| `network.rs`, `disk.rs`, `handles.rs`, `diagnostics.rs` | Server-side ETW network leases, full-process disk snapshots, isolated handle-scan helper processes, and failure diagnostic ring |
| `process_users.rs` | Batched lookup of process user names by PID and session ID |
| `sensors/`, `driver/` | Fixed PawnIO modules (x64), CPU/iGPU/memory/motherboard register reads, driver probing, installer verification, and 2.0 migration; whitelisted Qualcomm ACPI thermal-zone temperature reads on ARM64 |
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

The service verifies the account, token and calling executable. Release builds accept only Argus copies running under the authorized account whose contents match the service executable. Development builds support [development session signatures](#development-session-signatures). The service rejects other accounts, Low-integrity processes, restricted tokens and AppContainer tokens. Programs launched through Argus do not inherit permission to call it.

These administrative operations apply machine-wide:

- End, suspend, or resume any non-critical process
- Change any process's priority, I/O priority, memory priority and CPU cores (CPU Sets and CPU affinity)
- Start, stop, delete, or change the startup type of any service (protecting only Argus's own service)
- Close any IPv4 TCP connection
- Query process user names and file locks as SYSTEM

Once authorized, Argus under that account can perform these administrative operations on an ongoing basis. The installation confirmation dialog lists them individually.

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

### Flushing Registration and Cleanup

SCM changes enter the registry immediately, but the registry flushes to disk lazily: after power loss or a blue screen, disk state could still hold the prior registration. Before deleting any service binary, the helper re-reads the binary path currently referenced by SCM and calls `RegFlushKey` on `HKLM\SYSTEM\CurrentControlSet\Services` to commit it to disk. If flushing fails, no files are deleted.

After flushing the registration, Argus removes unreferenced `argus-service.new.exe` and `argus-service.old.exe` files left by failed deletions or interrupted updates.

Argus replaces `argus-service.exe` atomically, so the binary referenced by the on-disk registration remains in place even during a power loss.

### Uninstallation

Uninstallation proceeds in this order:

1. Confirm that the same-named service indeed points to Argus's dedicated directory.
2. Restore Windows Task Manager.
3. Stop and delete the service.
4. Close the helper's service handle and wait for registration to disappear.
5. Flush the deletion to disk.
6. After flushing, delete the authorization record, then all service binaries, [hardware probe records](privileged-service/sensors.md#hardware-probe-records) and lock files. Remove the directory if empty.

Uninstallation never deletes directories recursively. If a file cannot be deleted, cleanup continues with the remaining files and reports the error.

Cleanup opens directory handles level by level from the volume root, checks for reparse points, and looks up each item relative to its open parent directory. No handle allows shared deletion, so a directory cannot be renamed or moved during cleanup. Parent directories allow shared writes, so cleanup can continue while other programs create or rename files next to them. The directory being cleaned allows only shared reads, and the install lock is still opened exclusively.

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

## Replacing Running Executables

A running executable cannot be overwritten or deleted, but it can be given another name. When updating a running copy (`layout::swap_in`), Argus first creates a hard link `<name>.old.exe` (trying `.old-2.exe` through `.old-9.exe` if occupied), then atomically renames the fully written new file to the fixed name.

The fixed name points to a complete file at every instant, so power loss leaves either the old or new version intact. The old process keeps running, and the `.old` file is removed on the next maintenance pass after it exits. If renaming hits access denied or a sharing violation (security software scanning the newly written file), it retries for up to 1 second.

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

Impersonation requires reading a request first. On connection the service obtains the client PID from the pipe, opens and holds a process handle and checks the process token's account, integrity and sandbox status. A failed query, an invalid token or a full set of connections causes an immediate disconnect without occupying a worker. After reading the request, the worker rechecks the pipe token and PID to prevent a restricted process from borrowing a different token.

### Client verification

At startup a release service reads the file length and whole-file SHA-256 of its own process image. The installed and portable executables, administrator copy and Task Manager UI copy derive from [the same program](../development/signing.md#signing-scope-and-derived-executables). A file name or version alone conveys no identity.

`pipe_server/client.rs` queries the native image path through the process handle. It opens only local executables under `\Device\HarddiskVolume…`, using `OBJ_DONT_REPARSE` and disallowing shared writes. It checks the opened file against the process's loaded image via `ProcessImageFileMapping` and verifies content using that same handle.

The service caches up to 32 verified process instances. Each connection confirms the process object by PID and `CompareObjectHandles` and checks that it is still running before execution. Concurrent first requests share one file verification. The cache lock is released during file checks. Subsequent requests evict exited processes. Service restart requires fresh verification. Every request still checks account and token.

Queries and Ping also require executable verification. The service returns `ProtocolMismatch` before execution for a mismatch and withholds diagnostic content. The client logs a caller identity mismatch when the returned protocol number matches its own, or a protocol incompatibility when the numbers differ. Both paths retain local-permission fallback and access to service maintenance.

This check limits direct calls by other programs. It verifies the process image on disk. Its scope excludes dynamically running code and user intent. Protect the program source and user configuration. The read-only MCP interface retains its own caller checks.

### Development session signatures

Only development services built with `debug_assertions` include session signature verification. In watch mode, `scripts/desktop.mjs` generates an ephemeral ECDSA P-256 key pair per script process. Web Crypto creates a nonexportable private key that stays in the watcher. Only a separate runtime copy receives a signature. Cargo output remains unchanged.

The copy ends with 144 bytes containing the 16-byte marker `Argus.Dev.IPC.v1`, public key coordinates and signature, in that order. Both the public key and signature consist of two 32-byte big-endian integers. The signed message concatenates the marker, public key and SHA-256 digest of the original executable. Signing uses ECDSA with SHA-256.

Administrator installation or update places the entire runtime copy in the protected directory. The development service reads the public key from its own image, verifies its own signature through Windows CNG, then uses that key to check the client signature. Without a signature marker the service requires identical files. A marker with an invalid signature prevents service startup.

Authorization covers builds signed by the same key. The private key is released when the script exits and signed copies remain valid. After a session change or changes to the service logic, follow [Development privileged service](../development/README.md#development-privileged-service) to update. Release builds always verify the entire file.

### Protocol Version and Limits

The service uses protocol version 16 (`PROTOCOL = 16`). It supports `Reply::ProtocolMismatch { protocol }`, I/O and memory priority, available cores (`Cores`), service deletion and registry startup-type writes for packaged services. The unchanged pipe name and version 1 Ping envelope allow the host to discover older services and prompt for updates. Other requests reject mismatched versions, unknown operations and unknown fields.

Version 16 adds the `packageSource` field, the `smn` and `acpi` values of `CpuSensorSource`, and the `criticalTripCelsius` metric to distinguish Intel/AMD package temperatures from ARM64 ACPI thermal-zone readings. Older services leave `packageSource` unset, and older clients never parse the new enum values.

Error replies carry no localized text. System call failures return an HRESULT via `ActionError::Os { code }`, and the UI looks up the Windows system message preferring the UI language and falling back to the account's display language if that language pack is not installed (see [System Messages](../development/i18n.md#system-messages)). Other server-side failures return `ActionError::Failed`, recording the cause in service diagnostics.

Requests are capped at 16 KiB and replies at 1 MiB (to accommodate cumulative network counters and handle results), with up to 8 concurrent requests. Timeouts are:

| Timeout | Duration |
| --- | --- |
| Read | 5 seconds |
| Manual action request | 30 seconds |
| Background rules, network, disk, and sensor requests | 2 seconds |
| Process user names | Batches share the remaining 2-second request and reply budget for the round. Each connection has a separate 1-second timeout. |
| Handle request | 20 seconds, plus a separate 1-second connect timeout |

Canceled I/O waits for completion before releasing buffers.

### Read Caching and Coalescing

Native network, disk, and sensor reads each run on their own worker thread. Valid caches return immediately. When expired or empty, at most one request per data class waits for a fresh sample (up to 1.5 seconds); other concurrent requests immediately receive a pending status or empty snapshot. Concurrent requests coalesce into a single refresh.

Refresh and cache parameters:

| Parameter | Network and Disk | Sensors |
| --- | --- | --- |
| Minimum refresh interval | 250 ms | 500 ms |
| Cache TTL | 2 seconds | 3 seconds |
| Idle release of source and cache | 15 seconds | 65 seconds, see [Readings and counter baselines](privileged-service/sensors.md#readings-and-counter-baselines) |

Reading from the cache does not extend its TTL. Before idle release, refreshes happen only on demand so low-frequency background sampling keeps its cadence. Cumulative network and disk counters retain their actual collection timestamps so reading the same frame twice preserves the original rate.

### Process user names

With **User name** enabled, the host's account worker sorts and deduplicates PID and session ID pairs missing from the local lookup. A `ProcessUsers` request carries 1–256 pairs. As SYSTEM, the service calls `WTSEnumerateProcessesW` and resolves only matching accounts. It returns PID, session ID, user name and domain. SIDs remain inside the service.

The service processes one account batch at a time. The host rejects results outside the request and checks [process instances](core/process.md) in snapshots before and after the lookup. If a request fails or the service is unavailable, local results and batches already completed in this round remain available.

### Process Action Protections

All process actions reuse `InstancePolicy` (PID plus start time) and critical/frozen process blocking rules from `argus-core` (see [Process actions](core/operations.md#process-actions)). Server-side IPC enforces these additional boundary constraints:

- Rejects ending, suspending, or acting on PIDs 0 and 4, the service itself, or the calling client; accepts no `force` parameter to bypass critical-process checks; and forbids stopping or modifying the Argus privileged service itself.
- `IoPriority` accepts only Very low, Low and Normal. `MemoryPriority` accepts levels 1–5. `Cores` rejects an empty change set, more than 64 processor groups or affinity spanning multiple groups.

Services speaking older protocols reject requests before execution so the host falls back to local permissions via its existing compatibility path rather than letting older checks bypass new protections.

### Lost Replies and Older Protocols

If a reply is lost after sending a process action, rule, or service control request, the outcome is unknown and the host forbids replaying it.

For a non-Ping request with a mismatched protocol version, the service returns `Reply::ProtocolMismatch { protocol }` before execution. The client identifies the incompatibility in one round trip. The host can then try the action with local permissions. If those permissions are insufficient, it returns `AppActionError::ServiceOutdated` (`HostActionError::ServiceOutdated` in the UI) and prompts the user to **Update service**. Rules also run locally until that service process exits.

`VerifiedService` remembers the rejection for that service process and keeps the verified PID and handle. Only Ping requests reach the service until it exits or is updated from Settings. A disconnect (errors 109, 232, or 233) or timeout (1460) fails that request and leaves the protocol assessment unchanged.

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

Each match sends one `ApplyRule` request. See [Automatic rules](core/operations.md#automatic-rules) for ordering and checks. The host resolves core selections to logical processors before sending. I/O priority, memory priority and cores are optional. After a transport failure, remaining targets in the batch are marked failed to avoid repeated timeouts. Uncertain actions are never replayed automatically. Saving rules or a change in service PID or availability triggers a fresh evaluation of existing processes and resets previous statistics.

### Network Counters

On its first `NetworkSnapshot` request, the service starts its own ETW session—`Argus Service Network` in release builds and `Argus Service Network (dev)` in development builds. Startup cleans up any leftover same-named session, 15 consecutive seconds without reads closes the session, and shutdown waits for the consumer thread to exit.

If ETW fails to start or the consumer exits, the service returns unavailable. When ETW slots are exhausted, retry intervals back off from 30 seconds up to 10 minutes. The first request after an idle period attempts startup immediately, preserving the active fault's attempt count and backoff progress if it still fails. For error categories and diagnostic fields, see [Network traffic](core/process.md#network-traffic).

Network replies include the source epoch, source clock in microseconds, cumulative bytes sent and received and counter generations for up to 7,168 PIDs. This keeps replies within 1 MiB even at maximum counter values. Optional `loopback` counters follow the same order. Older services omit that field and include loopback in the traffic totals, so the host reports loopback as unknown. This addition keeps the same IPC version. Only the service network thread drains raw tracker deltas. All clients read the same cumulative counters independently. Entries idle for 30 seconds are reclaimed and get a new generation on reappearance. Capacity or counter overflow shuts down the source and returns unavailable.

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

On x64, the service reads processor, integrated GPU, memory and motherboard sensors through fixed PawnIO modules. Clients cannot select modules, registers or IOCTLs. On ARM64, PawnIO is never installed or accessed: the service reads only whitelisted Qualcomm ACPI thermal zones and provides CPU/SoC temperature and the ACPI critical trip point, without per-core temperatures, voltage, or effective clocks. See [Reading kernel sensors](privileged-service/sensors.md) for supported modules, caches, SMU tables and hardware probe safeguards.

## Preparing the PawnIO Driver

A separate UAC helper installs or starts the driver. The service and collection threads leave installation to that helper. [Preparing the PawnIO driver](privileged-service/pawnio.md) covers download, verification, installation, repair, replacement of another program's registration and migration from older versions.

## Verification

Service tests run in isolated environments without modifying the real service registry.

### Unit Tests

`cargo test -p argus-service` uses temporary named pipes and self-spawned child processes to verify IPC, identity and parameter validation, process-instance protection, rule execution, and concurrent caches. Installation, update, repair, and uninstallation use in-memory doubles in `install/{scm,tx,health}.rs` to verify that binaries referenced by on-disk registrations always exist, while step-aside replacement, damaged-installation classification, `DeleteFlag`, and `RegFlushKey` are tested in temporary directories and temporary keys under `HKCU`.

### Example Programs

Standalone examples have different executable contents from Argus and cannot directly use the installed privileged service. Handle queries can fall back to local permissions. Service-only readings remain unavailable.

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

The service keeps the latest 32 failure records in memory, up to 4096 characters each. `Ping` replies include `diagnostics` when records are available. The host deduplicates records by service process identity and sequence number before writing them to `argus.log`.

When network or sensor reads fail, background clients poll diagnostics at most once per minute; normal sampling adds no extra requests. Driver open, module load, and ETW failures preserve raw error codes, and optional module register reads log only their first failure.

### Elevation Helper Failure Reports

Because elevation helpers run before GUI logging initializes, failure details are written to administrator-protected reports under `setup` in the protected directory (creating the protected directory if absent). Using the process handle obtained at launch, the host verifies PID, creation time, and exit code, checks directory and file permissions, and reads the report; if the report is unavailable, both the helper exit code and the report read error are preserved. Reports are capped at 256 KiB, keeping at most the latest 16.

During uninstallation, the uninstall hook runs `argus.exe --argus-sensor-setup-remove` after the other helpers. It deletes these reports, the install lock, and leftover staging folders by name, then removes the `setup` and protected directories if empty.

Cleanup preserves unknown files, makes no changes if a PawnIO installation in another session still holds the install lock, and never blocks uninstallation on failure. Cleanup never creates an install lock, opens the lock file directly as itself, and skips changes if the lock file is a reparse point or hard link.

Settings and the main app still require only the regular diagnostic log. Diagnostic reports and operation outcomes are handled independently, and drivers and directories always undergo the same verification rules.
