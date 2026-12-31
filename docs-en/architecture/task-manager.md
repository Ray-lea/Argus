# System Task Manager Replacement

Argus provides an opt-in system Task Manager replacement (off by default) under **Settings → Permissions**. This page describes the launch path, enabling and recovery records, native fallback and emergency recovery, updates and uninstallation, and code, verification, and error logging.

Replacement can be enabled only in release builds when the privileged service is authorized for the current account. Enabling requires administrator permission; turning it off prefers the privileged service and falls back to the administrator maintenance helper if the service is unavailable.

## Launch Path

Replacement uses IFEO: IFEO prepends a debugger command to launches targeting `taskmgr.exe`, covering every entry point machine-wide including keyboard shortcuts and direct execution. Windows 11 shares this registry branch across WOW64 views. See [How IFEO Launches Work](https://devblogs.microsoft.com/oldnewthing/20070702-00/?p=26193/) and [Shared Registry Keys](https://learn.microsoft.com/en-us/windows/win32/winprog64/shared-registry-keys).

### The IFEO Debugger Value

Replacement modifies only the `Debugger` value under `HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Image File Execution Options\taskmgr.exe`. The value is `REG_SZ`, containing the quoted absolute path to the standalone launcher followed by `--task-manager`. No other values, key permissions, or system binaries are modified.

If an existing `Debugger` (including an empty string), `UseFilter`, or any subkey is found, enabling is refused. The status description states what was found: the `Debugger` value, `UseFilter`, or the first few subkey names and total count.

Diagnostic logs record only categories, never raw values:

- Whether `Debugger` points to Argus's launcher, points to another program, is empty, or has a non-string type
- Presence of `UseFilter`
- Subkey count and whether `PerfOptions` is among them

### Launcher and UI Copy

The launcher and standalone recovery tool are extracted from the Argus release binary and installed into `Argus Privileged`, writable only by Administrators and SYSTEM. After passing the IFEO self-test, the UI executable is copied to `argus-taskmgr-ui.exe` in the same directory. On enable failure, that copy is removed; later maintenance removes only exited copies not referenced by the recovery record. For file locations, see [Protected Directory](privileged-service.md#protected-directory).

At entry, the launcher raises its own process priority to `HIGH_PRIORITY_CLASS` so it responds promptly under high CPU load. When Windows is running in Safe Mode (`GetSystemMetrics(SM_CLEANBOOT) != 0`), the launcher does not invoke Argus and falls back directly to native Task Manager.

The sign-in startup entry continues pointing to the installed `argus.exe`. When Argus is running in the background, the launcher first asks that instance to show its main window. This avoids starting `argus-taskmgr-ui.exe` to forward the request. The self-test when enabling replacement still launches the UI copy.

### UI Process Token

The launcher attempts to start Argus only for the authorized account. For other accounts it tries Windows Task Manager directly. When a new UI process is needed, the entry point starts in the caller's session with standard permissions. If [Run as administrator](administrator-startup.md) is enabled, it hands off to the administrator task for the same account and session before creating the single-instance lock and main window.

When **Run as administrator** is off, standard permissions are preserved:

- An unelevated launcher creates the UI directly.
- An elevated launcher (for example, running `taskmgr` from an administrator Command Prompt) creates the UI as a child of the desktop shell (Explorer) via `PROC_THREAD_ATTRIBUTE_PARENT_PROCESS` so the UI inherits the shell's standard token. If no shell is found, the shell belongs to a different account, or the shell is elevated, the launcher falls back to the native path.

Elevation is checked via the token itself (`TokenElevation`), not just the token elevation type. When an elevated program starts a task with standard permissions without a desktop shell, it uses a token filtered from its own token (`LUA_TOKEN` from `CreateRestrictedToken`, as Argus's **Run new task** does). That token still reports `TokenElevationTypeFull`, yet is not elevated. A launcher carrying such a token creates the UI directly, and an elevated launcher accepts a shell carrying such a token so the UI runs with the same filtered token as other apps started from that desktop.

After Explorer starts with a filtered token, it normally swaps itself via a scheduled task using `/NoUACCheck` for a standard-token copy; if it does not, it runs as the shell with the filtered token, and Task Manager opened from its menu carries that token as well. Ctrl+Shift+Esc is launched by `winlogon` through `LaunchTM.exe` using the account's standard token, unaffected by the shell's token.

Accounts without a split token (UAC disabled or built-in Administrator) have only one token, and the UI runs under that token as usual. The UI's environment variables are rebuilt for the current account rather than inherited from the creator.

Fetching an elevated token's linked token (`TokenLinkedToken`) is gated by `SeTcbPrivilege`. Without that privilege, Windows returns an Identification-level token and refuses to create a primary token from it (`ERROR_BAD_IMPERSONATION_LEVEL`), verified under standard permissions against a restricted token's linked token. Accounts without split tokens have no linked token at all.

The UI self-test verifies the initiating process by PID, creation time, account, and session, then spawns the self-test instance parented to that process to inherit its token. Even if UAC used another account's credentials, the interactive UI runs under the original account. The maintenance helper enables `SeDebugPrivilege` as needed to open the initiating process and inspect its token for account verification.

### Readiness Handshake and Single-Instance Handoff

The launcher finds the single-instance message window, checks that another thread still holds the lock and verifies the receiving process's account, session and privileges. It sends the handshake parameters via `WM_COPYDATA`. After the receiver acknowledges delivery, the launcher allows up to 10 seconds for the running instance to complete its readiness check.

The launcher starts a UI copy when no instance is available, a standard instance needs elevation, the window disappears before delivery, the receiver refuses the request during shutdown or Windows rejects delivery. A timed-out message may still arrive, so the launcher avoids sending it again.

After receiving its first snapshot, the UI verifies the launcher's identity in the background and waits for permission to display. For a new UI process the readiness timeout is 7 seconds. The enable-time self-test and a successful handoff process exit allow 10 seconds, measured from UI process creation. Both paths wait another 2 seconds after granting display permission. The handshake uses a random name, an account ACL, the launcher process creation time and a fixed launcher path. Late requests cannot show the window after the launcher exits.

On an actual activation, the UI by default shows the main window opaque immediately, interrupting any in-progress fade transition. When the `motion.taskManager` preference (**Fade in from Task Manager shortcuts**) is on and window transition animations are enabled, the main window instead fades in from transparent; if the fade clock is blocked and the fade does not finish within 500 ms, a timer on the window thread ends the fade directly so the window is fully shown.

The UI confirms display to the launcher only after completing a repaint while the window is visible and not minimized; a window that is fading in also counts as visible. The self-test verifies only the handshake and keeps the window hidden. On timeout, the launcher attempts to open Windows Task Manager while leaving any existing Argus process running. A UI instance spawned solely for the request that never finishes displaying exits after 15 seconds, forcing termination after another 2 seconds if shutdown blocks.

Single-instance handoff allows a standard-permission process to reach an already running administrator instance: the mutex requests only `SYNCHRONIZE`, and the dedicated message window allows only `WM_COPYDATA` across UIPI while still validating argument length, format, and handshake identity. Once the handoff process exits with 0, the launcher keeps waiting for confirmation from the original window; a non-zero exit reports the exit code immediately, and a handshake process whose handoff fails logs the reason and exits without popping up a dialog that would block the self-test.

## Enabling and Recovery Records

Registry values and record files are written in stages, bridging recovery with `Prepared` / `Restoring` records so that after power loss at any stage, the next service startup or recovery run can finish restoring.

### Steps to Enable

Enabling follows this sequence:

1. Lock the dedicated install directory and verify the authorized account and current IFEO state.
2. Delete unused UI copies and prepare the launcher and recovery tool.
3. Inside the administrator maintenance helper, create a windowless launcher copy `argus-taskmgr-probe.exe` and verify both normal launch and launching with debug flags, detaching, and resuming to clean exit.
4. Once cleanup finishes, copy the UI binary and the `taskmgr-recovery.txt` emergency guide, then run the UI readiness check under the initiator's standard permissions.
5. Write the `Prepared` record for `taskmgr-recovery.json` to a new protected file, sync, and rename into place. It records whether an original value existed, its type and raw bytes, the value being written, the account, and the UI copy name. Version 1 refuses to take over an existing `Debugger`, so the valid original value is absent.
6. Re-read current state, write `Debugger`, flush the registry and read back to verify, and finally update the record to `Active`.

The self-test never creates or writes a temporary IFEO entry: permission to redirect a random executable does not imply permission to modify `taskmgr.exe`. Any launch or cleanup failure aborts before writing `taskmgr.exe`'s `Debugger`; self-test failures and cleanup failures are reported separately with their raw errors preserved.

Security software may open a newly written binary with write access while scanning it, causing Windows to reject launching it (`ERROR_SHARING_VIOLATION`). Because the launcher, self-test copy, and UI copy are all launched immediately after writing, process creation retries every 250 ms for up to 10 seconds on that error (`launch::BUSY_WAIT`), extending the UI readiness wait accordingly; if still busy, Argus notes that security software may be scanning it. Unchanged launcher and recovery binaries with valid permissions are not rewritten, so retrying after a failure reuses already-scanned files.

### Recovery

Recovery first checks that the current value still matches what Argus wrote, then records `Restoring`, restores the original state, flushes and verifies, and finally records `Restored`. If the registry is already in its original state, recovery is idempotent.

If directory permissions changed, the directory is missing, or the recovery record is corrupted, explicit recovery uses the launcher path compiled into the binary and verifies the current `REG_SZ` `Debugger` value: it deletes the value only on an exact match with Argus's launch command and reads back to confirm. This path never reads commands from untrusted records and never alters directory permissions. Any third-party `Debugger`, `UseFilter`, subkeys, or other values stay untouched; leaving an empty key does not affect Windows launch behavior.

Settings still offers **Restore Windows Task Manager** when the directory or record is damaged, executed with administrator permission. Normal maintenance serializes on the install lock; standalone recovery checks the registry directly, verifying the value before and after deletion and leaving values owned by other programs untouched.

### Unusable Recovery Records

A recovery record is not used if it is too long, cannot be parsed, or does not match the current installation. Replacement can be enabled only when the entry point is empty. If IFEO has no `Debugger`, `UseFilter` or subkeys, there is therefore no configuration to restore. Status queries treat this case as having no record. The next enable, restore or service maintenance logs a diagnostic entry and deletes the record. Service installation, updates and starts as administrator continue as usual. If the entry point is not empty, or the record cannot be read because of permissions or because it is in use, the record is still treated as faulty.

Version 0.5 and earlier gave each UI copy its own name (`argus-taskmgr-ui-<GUID>.exe`). Versions 0.6 to 0.9.2 changed the record to `argus-taskmgr-ui.exe` only while replacement was enabled, so the records of disabled replacements kept the old name. Both names are valid. Recovery and service maintenance change them to the fixed name.

### Revoked Replacement

When the recovery record is still `Active` yet the actual registry state has returned to the saved original state, the status is `revoked` ("Replacement removed"), distinct from `disabled` (never enabled or explicitly restored). Status queries remain read-only, Settings and diagnostic summaries show the revoked state, and the record stays until the next explicit enable, restore, or service maintenance. Third-party `Debugger` or filter entries are still treated as conflicts. Neither service startup nor status refreshes re-write a revoked replacement.

### Self-Test Temporary Files

Before the self-test, Argus records the test binary's name in `taskmgr-probe.txt`. Recovery, the next self-test, or service startup removes temporary files left by interrupted runs. The self-test creates only a file and leaves IFEO entries and the replacement value for `taskmgr.exe` unchanged.

### Registry Access Permissions

Registry access requests only the rights needed for each operation: reading status requests query value and enumerate subkeys, while writing requests set value and the query right needed to flush, never unrelated rights such as notify.

When a call on the self-test or `taskmgr.exe` key fails with `ERROR_ACCESS_DENIED`, the maintenance helper runs a read-only `AccessCheck` against the current token and the exact rights requested; when creating a non-existent key, it checks create-subkey permission on the parent IFEO key.

`AccessCheck` provides read-only permission diagnostics only; Argus never modifies registry permissions or bypasses access controls.

## Native Fallback and Emergency Recovery

**Open Windows Task Manager once** in Settings invokes the local `open_native_task_manager` command, reusing the native launch path to start Windows' built-in Task Manager in the current user session. It runs on a background thread, leaves replacement configuration and recovery records untouched, and works regardless of privileged service installation or authorization; errors appear on the Settings card.

### Native Launch Path

The native path targets the fixed `taskmgr.exe` in the system directory, never executing arbitrary paths passed via IFEO or forwarding attached arguments to Argus. It creates the process with `DEBUG_ONLY_THIS_PROCESS | CREATE_SUSPENDED`, disables kill-on-exit, detaches debugging, and resumes the thread so IFEO is bypassed. If detaching fails, only the newly created process is cleaned up and an error is reported, leaving other processes alone. See [DebugActiveProcessStop](https://learn.microsoft.com/en-us/windows/win32/api/debugapi/nf-debugapi-debugactiveprocessstop) and [DebugSetProcessKillOnExit](https://learn.microsoft.com/en-us/windows/win32/api/winbase/nf-winbase-debugsetprocesskillonexit).

The native path does not depend on the service or Argus's UI. If native launch fails due to system policy, token restrictions, or file corruption, the launcher displays an error.

### Elevated Copy on Windows 11

On Windows 11, `taskmgr.exe`'s manifest specifies `asInvoker` with `autoElevate`. When started with an administrator account's standard token (the restricted half of a split token), `taskmgr.exe` asks Windows to launch an elevated copy of itself and then exits with `E_ABORT`. Because Windows creates that elevated copy parented to the first Task Manager without debug flags, IFEO routes it back to Argus's launcher.

To handle this, before resuming the thread, the native path creates a session-local event `Local\Argus.Taskmgr.Native.<PID>` named after the new process's PID and holds the process handle open so the PID cannot be recycled during handoff.

In a test VM (Windows 11 26H2 build 26300), the first Task Manager exits after ~0.2 seconds—before the IFEO-launched process even starts. Because an exited process's image path cannot be queried, the launcher cannot identify it from the parent process alone.

The launcher reads its parent PID; if it finds the matching event and that parent was created earlier than itself, it signals the event and opens native Task Manager directly instead of invoking Argus. Because the launcher is now elevated, the newly started Task Manager inherits the elevated token and does not relaunch again.

The creator releases the event and handle once the event is signaled, 15 seconds after Task Manager exits, or after 60 seconds of running (in case a UAC consent prompt is waiting for the user). Settings runs this wait on a background thread and returns immediately, while the launcher waits until it completes before exiting.

Launches under an elevated token or an account without a split token do not spawn a second copy and create no event. If an event with that name already exists, it is ignored and the copy invokes Argus normally.

Any process in the session could create an event with that name, but its only effect is letting fixed-path, argument-free Windows Task Manager open instead of Argus; whether it elevates is still decided solely by Windows' UAC rules for Task Manager.

### Elevation on Windows 10

On Windows 10, `taskmgr.exe`'s manifest specifies `highestAvailable` with `autoElevate`. Calling `CreateProcessW` directly with a restricted token returns `ERROR_ELEVATION_REQUIRED` (740).

If no IFEO debugger is set, Argus launches `taskmgr.exe` via the shell's default open verb so system `autoElevate` applies. If IFEO is active or execution is in the launcher fallback path, Argus elevates itself via UAC (`--argus-taskmgr-native` for the UI, `--native` for the launcher) so the elevated child can bypass IFEO with debug flags and start native Task Manager. If the user cancels UAC (`ERROR_CANCELLED`) or the elevated child launcher already reported an error, the launcher does not show a second dialog.

### Standalone Recovery Tool

If the launcher itself is damaged or deleted, follow the emergency instructions to recover. The standalone recovery tool is `argus-taskmgr-recover.exe` in the protected directory; running it directly requests administrator permission and requires neither the Argus UI nor the service to work.

### Manually Deleting the Debugger Value

> [!CAUTION]
> Never delete an existing third-party value. If the backup is missing, verify ownership manually first.

If the standalone recovery tool is also damaged, recover manually:

1. Press Win+R and open Registry Editor as administrator.
2. Verify that `Debugger` points to this installation's launcher and that the trusted recovery record shows no original value.
3. Delete only that `Debugger` value.

## Updates and Uninstallation

Before uninstalling the privileged service, any Task Manager replacement written by Argus must be undone while leaving other programs' configurations intact. The uninstall check runs via the currently installed `argus.exe`, falling back to the standalone recovery path if the directory or recovery record is damaged; if registry deletion or verification fails, uninstallation stops.

After unregistering the service, uninstallation still holds the install lock and re-reads the recovery record and IFEO state. When the record is `Restored` or confirmed absent and IFEO has no `Debugger`, `UseFilter`, or subkeys, it deletes the launcher, recovery tool, and emergency guide, and finally `taskmgr-recovery.json`. If another program took over the entry point, recovery is incomplete, or state cannot be verified, all of these files are preserved. If any file is in use, uninstallation reports an error and keeps the recovery record.

### Handling During Service Updates

When updating or repairing the service, `prepare_task_manager_update` in `install/tx.rs` acts according to the recovery record and IFEO state:

| State | Action |
| --- | --- |
| Record is `Active`, `Debugger` matches Argus's written value, no filter set | Update the UI copy first, then update the service, keeping replacement enabled and IFEO unchanged |
| Other incomplete states | Run recovery first |
| Third-party conflict (`TASK_MANAGER_CONFLICT`) | Preserve third-party IFEO config and replacement recovery files, and continue updating or repairing the service |
| Record is unusable and the entry point is empty | Delete the record and continue updating or repairing the service (see [Unusable Recovery Records](#unusable-recovery-records)) |
| Argus replacement not restored, record unusable with a non-empty entry point, or write failed | Abort the update |
| Record is already `Restored` | Replacement was already restored; any later third-party `Debugger`, `UseFilter`, or subkeys belong to that tool |

Initial service installation still rejects third-party conflicts; only updating or repairing an existing service preserves third-party IFEO config and recovery files without touching third-party entries.

### Keeping Replacement Up to Date

When the installer updates Argus, the newly installed `argus.exe --argus-close-copies` first closes any running Task Manager replacement UI copy, then updates the service the same way (post-install hook; see [Privileged Service](privileged-service.md)). These copies are closed even if the service has been uninstalled so post-upgrade launches do not hand off to an older version.

Replacement updates to the new version in this order:

1. Write the initiating `argus.exe` to `argus-taskmgr-ui.exe` (during an installer upgrade, this is the newly installed binary).
2. Replace the launcher and recovery tool in place.
3. If the recovery record still points to a copy from version 0.5 or earlier, change it to `argus-taskmgr-ui.exe`.
4. Update the emergency guide and delete unused copies.

Because the IFEO value points only to the launcher, it stays unchanged—neither touching the system entry point nor re-running the self-test. The UI readiness check is not re-run either: if the new UI fails to become ready, the launcher falls back to Windows Task Manager as usual and logs the reason in `taskmgr.log`.

A running UI copy cannot be overwritten or deleted: the existing file steps aside as `argus-taskmgr-ui.old.exe` (see [Protected Directory](privileged-service.md#protected-directory)), continues running until it exits, and is deleted on the next cleanup pass.

If the launcher itself is running, replacement fails: the UI copy is swapped back to the original file, records stay unchanged, the service is not updated, and the user is prompted to retry later or restore before updating.

When replacement is disabled, incomplete, or overwritten by another program, this step makes no changes and follows [Handling During Service Updates](#handling-during-service-updates).

### Portable Builds and Older Copies

If a portable executable is replaced directly or service update fails during installation, Ctrl+Shift+Esc continues opening the existing copy. Settings compares copies by major, minor, and patch version and prompts **Update service**. After a manual update, exit any running old instance from the tray so the next launch uses the new copy.

### Uninstalling Argus

[`installer-hooks.nsh`](../../packaging/windows/installer-hooks.nsh) runs `argus.exe --argus-close-copies` before uninstalling to release UI copies, revokes administrator startup authorization, and asks whether to uninstall the privileged service as well. It then invokes the currently installed `argus.exe --argus-taskmgr-uninstall` for the recovery check so it never runs a recovery tool from an older or permission-compromised directory. Canceling authorization or failing recovery stops uninstallation.

The hook detects in-place uninstalls during upgrades and keeps replacement files in the service directory. Cleanup removes only exited UI copies while keeping the recovery tool and backup.

## Code and Verification

[`crates/argus-service/src/taskmgr/`](../../crates/argus-service/src/taskmgr) is split by responsibility into:

- `status.rs`: read-only status probing and `Status::summary`.
- `follow.rs`: keeping replacement in sync during service updates and `maintenance_error`.
- `entrypoints.rs`: `manage`, `restore`, `open_native`, `reconcile`, `launcher_main`, and `recover_main`.
- `errors.rs`: `TaskmgrState`, `ManageTaskmgrAction`, `TaskmgrDetail`, and `TaskmgrError`, translated to UI copy by `src-gpui/src/errors.rs`.
- `state.rs`, `registry.rs`, `probe.rs`, `launch.rs`, `ready.rs`: recovery record state machine, registry adapter, self-test, launcher, and UI handshake.
- `ready/resident.rs` forwards display requests to a resident instance. It shares the [single-instance messages and sender](../../crates/argus-service/src/instance.rs) with the host.

Release builds compile the two `argus-taskmgr-*` helper binaries first and embed them into Argus. Replacement entry points are enabled in release builds only.

The service protocol (currently `PROTOCOL = 15`) exposes a single parameterless action for this feature, `RestoreTaskManager`, introduced in version 4. It accepts no general registry writes, commands or paths. Enabling replacement always requires the explicitly authorized administrator maintenance helper. If restoration fails, the standalone helper can repeat verification and retry. Restoration is idempotent for a given record.

Regular unit tests use an in-memory registry double, self-spawned child processes, and temporary registry keys under `HKCU`—without touching real IFEO keys or running Windows Task Manager—to cover the recovery state machine, conflicts and rollbacks, binary replacement, debug detaching, native-launch handoff events and token inheritance, and self-test and permission-check logic.

## Error Recording and Logs

When the maintenance helper encounters an error, it writes the failing step (`Step`), structured error (`TaskmgrError`), cause category (`Cause`), and registry call details to `taskmgr-error.json` in the service directory. The initiating host reads it back and translates it to UI text via `src-gpui/src/errors.rs` for display in Settings. Diagnostic logs record only fixed step names, error categories, API names, access masks, Win32 error codes, and DACL check results—never UI text or paths.

When both the self-test and cleanup fail, both failures' API calls and permission check results are preserved so cleanup errors never overwrite the original error. The helper clears any previous record before each run and falls back to a message box only if the file cannot be written.

The launcher has no window. It appends the reason to `taskmgr.log` in the current account's log folder (rolling over once the file exceeds 256 KB) whenever:

- It fails to open Argus and falls back to Windows Task Manager
- Windows is in Safe Mode, so it opens Windows Task Manager directly
- It hands off an elevated copy of native Task Manager
- The UI self-test fails during enable

`taskmgr.log` also records failing APIs, HRESULTs, both sides' integrity levels, and durations for early single-instance handoffs, as well as the specific UI handshake stage, launcher privilege level, whether the child process is still running, and its exit code. When the receiver rejects a parent process, launcher image, or event, it logs the failing check; the log never records process paths, account names, or startup arguments.
