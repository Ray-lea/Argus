# Administrator Startup

This page explains how **Run as administrator** works: the protected launch channel and scheduled task, permission handoff and failure handling, settings and maintenance, and migration from version 0.5 and earlier. For user-facing instructions, see [Run as Administrator](../guide/settings/permissions.md#run-as-administrator).

**Run as administrator** is off by default. A Windows account with administrator identity can establish launch authorization after a single UAC confirmation. The privileged service, PawnIO, and Task Manager replacement are each authorized separately. Persistent administrator startup tasks are available in release builds only.

## Launch Channel

The launch channel consists of executables and records in the runtime directory plus a scheduled task bound to the account. Administrator startup does not depend on whether the privileged service is running and is not revoked when the service is uninstalled.

### Runtime Directory

`argus-service::admin` manages `Program Files\Argus Privileged\runtime\<AppID>\<Account SID>` inside the protected directory; see [Protected Directory](privileged-service.md#protected-directory). The directory holds the stable `argus-launcher.exe`, the UI executable `argus-admin.exe`, the standard launch record `launch.json`, and the administrator grant record `grant.json`. Standard accounts cannot replace these files.

Because the UI executable uses a fixed filename, the scheduled task action does not change across updates. If the UI executable is running during an update, the existing file steps aside as `argus-admin.old.exe` and is deleted on the next maintenance pass after it exits. The launcher follows the same pattern, stepping aside as `argus-launcher.old.exe` when running.

The UI executable, launcher, icon, and both records are written to temporary files first and then renamed into place. Because security software can scan a newly written multi-tens-of-megabytes executable in Program Files for several seconds, renames that hit access denied or sharing violations are retried for up to 10 seconds—longer than the 1-second window used for [Replacing Running Executables](privileged-service.md#replacing-running-executables) in the privileged service. If the rename is still denied, the diagnostic log records the failing step and file, lists image names of processes holding the file via Restart Manager, and logs the target file attributes. Security software filesystem filter drivers do not appear in that list.

If writing, flushing, or renaming fails, temporary files created during that attempt are deleted. Known-format temporary files left behind by unexpected interruptions or older versions are cleaned up by filename during subsequent maintenance, authorization revocation, and uninstallation.

### Scheduled Task

The scheduled task is bound to the current account and runs with `InteractiveToken` and `HighestAvailable`; see [Security Contexts for Running Tasks](https://learn.microsoft.com/en-us/windows/win32/taskschd/security-contexts-for-running-tasks). The launcher specifies the interactive session through `RunEx`; see [IRegisteredTask::RunEx](https://learn.microsoft.com/en-us/windows/win32/api/taskschd/nf-taskschd-iregisteredtask-runex).

The account has read and execute permissions on the task, while Administrators and SYSTEM can modify it. The task action points to the protected Argus executable, and helper arguments encode only window visibility, update flags, and the Task Manager readiness handshake.

The launch task uses priority 1 so the launch helper runs at `HIGH_PRIORITY_CLASS` with normal I/O and memory priorities, preventing startup from stalling under heavy CPU load; verification remains compatible with existing priority 4 tasks. For the numeric mapping, see [Task Scheduler Priority Element](https://learn.microsoft.com/en-us/windows/win32/taskschd/taskschedulerschema-priority-settingstype-element).

Although the scheduled task normalizes the user SID to an account name, verification is still performed by user SID. If a bare account name collides with a computer or domain object of the same name, it is re-resolved using the domain-qualified account name returned by the lookup and verified to be a user account.

Only when account-name resolution returns `ERROR_NONE_MAPPED` (1332) does verification read the principal's `UserId` from the registered task's XML. That value must be a single canonical user SID matching the authorized account's SID exactly. Other resolution errors still return their original error codes, and any resolved different account is still rejected.

### Registration and Verification Diagnostics

The authorization helper initializes COM security before resolving Shell folders, using Packet Privacy and Impersonate in line with the [Task Scheduler Initialization Example](https://learn.microsoft.com/en-us/windows/win32/taskschd/time-trigger-example--c---).

When registration fails, the helper appends read-only diagnostics while preserving the original registration error code and omitting task XML, arguments, and account names:

- HRESULTs for XML validation and existing-task lookup
- Task state and supported schema version
- COM initialization result, elevation state, and session
- Whether the caller identity matches
- Directly involved executable paths, with the account SID directory redacted as `<SID>`

When a task's cache entry or task file is missing, looking up the task by name fails even though the name remains occupied, causing re-registration to fail with `ERROR_FILE_NOT_FOUND`. When registration fails and no existing task is found, the helper deletes the leftover registration under that name and retries once, without risking loss of a working task. If it still fails, the Settings page explains that Task Scheduler could not create the startup task and that security software task protection may be blocking it, while writing the raw error code only to the diagnostic log.

Verification failures on an existing task record the specific stage: enabled state, account SID, logon type, run level, action count, executable path, or arguments. Failures reading properties or resolving accounts preserve the raw error code, while verification mismatches return `ERROR_INVALID_DATA (13)`. Logs record only the failing stage and error code, never account names, SIDs, task XML, or action arguments.

### Sign-In Startup and Shortcuts

Sign-in startup continues to use the existing `Run` entry and the Windows **Startup Apps** toggle, with the target updated to the stable launcher plus `--hidden`. Normal shortcuts and pinned icons follow the same strategy, and the window's AppUserModelID remains the application identifier.

System Task Manager replacement first creates a standard-permission entry point, which routes through administrator authorization before creating the single-instance lock and main window. The resident shortcut brings up the already running administrator instance.

Only these programs route through the authorization (`admin::routes_this`): the source program in the authorization record (the same normalized path, ignoring case), the administrator copy, and the Task Manager replacement's interface copy. A copy of Argus elsewhere (for example, a separate portable copy) runs with the permissions it was started with and does not open the authorized build.

Once the authorized task and records are committed, shortcut migration failures leave the active authorization intact; inaccessible Desktop or Start Menu folders are recorded in the diagnostic log by step.

## Permission Handoff and Failure Handling

Launch requests use a randomly named event and bounded data. The helper verifies the requester's PID, creation time, account, session, and integrity level, and rejects restricted tokens. After the original process confirms and exits, the helper starts the UI at the target privilege level. Visible launch requests also pass the foreground activation right through a pipe named after the request's random name and limited to connections from the same account: the original process grants it to the helper before exiting, and the helper grants it to the newly created UI process so the new window can take the foreground (see [Activation and always on top](../design/window.md#activation-and-always-on-top)).

When a standard-permission window is already running, the administrator copy requests handoff via a single-instance message. The receiver verifies the sender's administrator token, account, session, creation time, and protected executable path before exiting. The new process acquires the single-instance lock, then loads settings, starts sampling and history recording, and creates the window. If an administrator window is already running, only show and readiness requests are forwarded.

Startup is confirmed after the first frame is painted. If preparation fails, the original UI remains open; if launching the target fails, the newly started process is cleaned up and the standard-permission UI is restored. If automatic startup detects a broken task, Settings prompts to repair it by re-requesting authorization. Launches originating from Task Manager replacement can fall back to Windows Task Manager.

## Settings, Onboarding, and Maintenance

Revoking authorization shares `install.lock` in the runtime directory with enabling and post-install maintenance. If another operation holds the lock, revocation reports failure so the user can retry later.

### Settings and Onboarding

Settings displays authorization state and current process permissions separately. Whether authorization exists is determined by the scheduled task, so authorization can still be turned off even if the runtime directory or grant record is damaged. When the account has no runtime directory, Task Scheduler is not contacted; when no grant record exists, an unavailable Task Scheduler is not shown as an error. Authorization and switching failures return unlocalized structured `AdminError` values from `argus-service::admin`, which are translated into UI messages at the host boundary in `src-gpui/src/errors.rs`.

When a privilege switch is needed, Argus restarts after preparation completes in Settings. Authorization granted during onboarding is saved first, and the switch takes place after onboarding finishes or is skipped and its completion state is saved.

### Turning Off Authorization

Revocation pins each real directory level in sequence and rejects directory links without relying on directory ownership or ACLs. The lock file is opened directly as itself. If an administrator cannot open the lock file, or if the lock file has been replaced by a reparse point or hard link, the directory has been modified externally: revocation does not proceed past the lock and never opens the link target.

Revocation deletes the scheduled task first, then cleans up the grant record and old UI copies while keeping the executable referenced by the standard launch record; if that record is untrusted, all copies are kept. Sign-in startup preferences, settings, and history are preserved. If preparing the standard-permission window fails, revocation still takes effect, and the current window stays open with a prompt to exit and reopen.

Administrator accounts without a split token (such as when UAC is disabled) have no standard token to switch to. After revoking authorization on such accounts, Argus keeps the account's default permissions without waiting for the standard-permission launch helper, and the UI continues to show the current process's actual permissions.

### Post-Install Maintenance and Uninstallation

The post-install hook updates existing protected records and task actions without adding authorization for other accounts.

Uninstallation closes UI copies first, enumerates and revokes tasks in Task Scheduler matching the current application identifier and valid account SIDs, and then removes administrator startup files; tasks can be revoked even if the runtime directory is missing.

Cleanup uses a dedicated deletion path: it pins each real directory level, rejects directory links and concurrent replacements, deletes executables, records, and GUID-suffixed temporary files only by known filenames, ignores grant contents, and never modifies owners or ACLs. Files still in use leave a failure state that can be retried once released; unknown files are preserved, and directories are never deleted recursively.

The shared `runtime` directory is removed once empty, and the protected directory is removed if that leaves it empty; deletion failures do not block uninstallation. The 0.5 and earlier `Argus Runtime` directory is cleaned up under the same rules. The standard launcher and task action paths do not depend on the portable build's original location.

### Updating Protected Copies

When manually updating a portable build, turn off **Run as administrator** and exit first, replace the files, and re-enable it from the new version. If a newer version detects an older protected copy, it starts with standard permissions and updates the protected copy after user authorization.

Rebuilds with the same version number are detected by binary content comparison. Comparison results are cached by file path, size, and modification time and re-evaluated when the source executable changes.

## Migration from 0.5 and Earlier

Version 0.5 and earlier placed account directories under `Program Files\Argus Runtime\<AppID>\<Account SID>` and named the UI executable `argus-admin-<GUID>.exe`. When the new directory has no records, newer versions continue reading the legacy directory for status, launcher, shortcut, and single-instance handoff verification; new records are written only to the new directory.

The post-install hook `--argus-admin-refresh` runs maintenance for every account with records, as does enabling or repairing authorization. Migration proceeds in this order:

1. Create the account directory under `runtime` and write `argus-admin.exe`, the launcher, the icon, and the pending grant record.
2. Update the scheduled task to launch `argus-admin.exe` in the new directory, write `launch.json`, and then commit `grant.json`.
   - If any step fails, the task is reverted to the previous executable, the newly written `launch.json` is deleted, and records remain in the legacy directory. The new UI executable is kept because an unflushed task registration on disk may still reference it.
   - If `grant.json` exists in the legacy directory but not in the new one (migration interrupted before committing the grant), the legacy directory is still read so power loss cannot lose authorization, and the next maintenance pass migrates again. Turning off authorization deletes `grant.json` from both locations.
3. Call `RegFlushKey` on `HKLM\SOFTWARE` to flush the entire hive—including `Schedule\TaskCache` task registrations—to disk; if flushing fails, the legacy directory is kept until the next maintenance pass. Task files stored by Task Scheduler under `System32\Tasks` are not flushed by Argus.
4. When the account running maintenance is the authorized account itself, update entries pointing to the legacy launcher so they point to the new launcher, preserving names, arguments, and the **Startup Apps** toggle state.
   - Covered entries include shortcuts on the Desktop, Start Menu, and Taskbar pinned items pointing to the legacy launcher (with `--argus-launch <AppID>`), plus the current user's `Run` sign-in entry pointing to the legacy launcher.
   - Once all entries are repointed, known files and empty directories in the legacy directory are deleted by filename; if any entry cannot be updated, the forwarding launcher is kept per step 5.
5. When the installer runs under another administrator account or SYSTEM, it cannot modify the authorized account's shortcuts or sign-in entry. In this case, the legacy directory keeps only the updated launcher, icon, and an empty `install.lock`. This forwarding launcher reads records from the new directory so old shortcuts and sign-in startup keep working. If the legacy directory's owner or permissions are no longer trusted, nothing is written and it is left untouched.
   - The next time the authorized account opens Argus, it repoints its own shortcuts and sign-in entry to the new launcher in the background without requiring administrator permission.
   - `--argus-close-copies` closes only the administrator copies belonging to the account running the installer. If an older copy belonging to the authorized account is still running during an upgrade, it keeps the single-instance lock: opening Argus continues showing its window until it exits, and entries are repointed on the next launch after it exits.
   - The legacy directory is deleted the next time the authorized account enables, disables, or repairs **Run as administrator**, or when Argus is uninstalled; when turning off authorization, task deletion is flushed to disk before deleting the legacy directory.

Shortcuts pointing to the legacy launcher outside the Desktop, Start Menu, and Taskbar pinned items are not rewritten; they stop working once the legacy directory is removed and must be recreated.
