# Replace Task Manager

This page describes Task Manager replacement in the **Permissions** section on the Settings page: enabling replacement, opening Windows Task Manager temporarily and restoring it, handling security software blocks, and behavior during updates and uninstallation.

The **Replace Task Manager** card in the **Permissions** section shows the current replacement status, and replacement can also be enabled directly in the welcome guide. The feature is off by default; in release builds, **Enable replacement** becomes available only after the privileged service is installed and authorized for the current account.

> [!IMPORTANT]
> Replacement affects `taskmgr.exe` launch entry points across the whole PC, including Ctrl+Shift+Esc. The authorized account opens Argus, while other accounts still attempt to open Windows Task Manager.

## Enabling replacement

Enabling requires administrator permission. Argus verifies the launcher, debugger detachment, and UI readiness; once those checks pass, it saves a recovery record and updates the `taskmgr.exe` configuration. If Argus does not respond, the standalone launcher attempts to open Windows Task Manager instead.

> [!TIP]
> With replacement enabled, running `taskmgr` or pressing Ctrl+Shift+Esc starts `argus-taskmgr-launcher.exe` first. If Argus is already in the background, use its [global shortcut](shortcuts.md#global-shortcut) (Ctrl+Alt+Esc by default) or click the tray icon to open the main window directly. Bind mouse gestures to the shortcut to skip the launcher.

When Argus is opened through a Task Manager entry point, the main window appears immediately by default without a fade-in animation; to fade it in, turn on [Fade in from Task Manager shortcuts](animation.md#fade-in-from-task-manager-shortcuts) under **Settings → Animations**. If a newly launched UI takes too long to become ready or an existing window fails to complete redrawing after activation, the launcher attempts to open Windows Task Manager instead.

If another replacement or path-filter configuration is already present, Argus refuses to enable replacement and does not overwrite it automatically. The card shows "Configured by something else" and lists what was found under the `taskmgr.exe` IFEO key:

- A `Debugger` value that does not match the current Argus configuration
- A `UseFilter` value
- Subkeys such as `PerfOptions`

Check which program created those entries, restore Task Manager through that program, and then click **Refresh status**.

## Opening temporarily and restoring

Click **Open Windows Task Manager once** to launch the built-in Windows Task Manager while keeping the current replacement setting intact. This button works even when replacement is disabled or the privileged service is not installed; if launching fails, the card shows the reason.

**Restore Windows Task Manager** restores the entry point through the privileged service first, and requests administrator permission if the service is unavailable.

If the Argus interface cannot run, launch `argus-taskmgr-recover.exe` at the path shown at the bottom of the card; it does not depend on the Argus UI or background service. If the standalone recovery tool itself is damaged, follow `taskmgr-recovery.txt` in the same folder: verify ownership and remove only the `Debugger` value without deleting the entire key.

## Antivirus interference

Security software may block the registry change required for replacement or clear the configuration afterward.

### Registry operation denied

If Argus reports that registry permission checks passed yet the operation was still denied, inspect the registry or system protection log of security software such as 360:

- If an entry matches the Argus Task Manager replacement attempt, allow the change and retry.
- If no matching entry appears, provide the Argus diagnostic log containing the failing API and error code for further troubleshooting.

Argus never adds security software exclusions automatically, never disables protection, and never forces registry permission changes. Persistent false positives can be appealed through the [360 Software Open Platform](https://open.soft.360.cn/guide/guide_1.php?i=3) using the exact build that was blocked.

### Program file in use

If enabling reports that the program file remains in use (error code 0x80070020), security software may still be scanning the newly written launcher or UI copy. Argus has already waited 10 seconds; wait a moment and click **Enable replacement** again—an unchanged launcher is not rewritten. If it still fails, check the security software's block log.

### Replacement revoked

When an enabled replacement is cleared externally, the card shows "Replacement removed", and the diagnostic summary reflects the same state. Argus retains its original enable record and leaves the current system entry point untouched on startup and status refresh; after reviewing the security software log, you can re-enable replacement manually.

### Kaspersky detections

Kaspersky's `HEUR:Trojan.Multi.Ifeodeb.a` may flag and remove the `taskmgr.exe:Debugger` entry written by this feature. Kaspersky defines [Ifeodeb](https://threats.kaspersky.com/en/threat/Trojan.Multi.Ifeodeb/) as a detection for non-standard debugger configurations on Windows system executables.

When submitting a false-positive report, follow the [official false-positive procedure](https://support.kaspersky.com/kaspersky-for-windows/21.27/troubleshooting/other/1870) and include the detected object, detection name, product and database versions, Argus version, and steps to enable. If the logged object is a registry entry, note that it implements user-enabled Task Manager replacement. While investigating, you can keep the Windows Task Manager entry point and open Argus with its global shortcut.

Installing the privileged service or running the replacement self-test may also trigger `PDM:Trojan.Win32.Generic` (including `.nblk` variants) behavioral detections: the maintenance helper is terminated, and related files or shortcuts may be removed. If Task Manager replacement has not yet been written, the native Windows entry point remains active.

When the maintenance helper leaves no error report behind, Argus displays the actual exit code and records it in the diagnostic log; match the timestamp against the security software's event log. For PDM false-positive reviews, attach a GSI system report as described in the official procedure above.

### Allowlist paths

All Argus binaries that run as administrator or SYSTEM reside under `C:\Program Files\Argus Privileged` with fixed filenames that do not change across updates or self-tests:

- `argus-service.exe`: privileged service
- `argus-taskmgr-launcher.exe`: launcher
- `argus-taskmgr-ui.exe`: UI opened by replacement
- `argus-taskmgr-probe.exe`: self-test run when enabling replacement
- `runtime\<app-id>\<account-SID>\argus-admin.exe`: Run as administrator

You can add these individual paths or the entire folder to your security software's allowlist.

> [!NOTE]
> Allowlisting Argus binaries or folders does not suppress the `taskmgr.exe:Debugger` detection above: it targets the registry value itself and must be appealed or explicitly allowed in the security software.

## Updates and uninstallation

While replacement is enabled, uninstalling the privileged service turns off replacement first, as noted in the **Uninstall** confirmation dialog. Once replacement has been restored, a Task Manager replacement configured by another tool does not block updating or uninstalling the service, and its configuration is preserved during uninstallation, which the confirmation dialog also notes.

Updating the privileged service keeps replacement enabled and updates the replacement UI and launcher to the new version; upgrading Argus with the installer does the same, preserving the Task Manager replacement configuration across in-place upgrades.

In the following situations, Ctrl+Shift+Esc or **Task Manager** on the taskbar's context menu continues opening an older version, and the card displays that version number:

- Replacing files manually in the portable version.
- The installer could not finish updating the files, for example because the launcher was running at the time.

In that case, open the new version directly instead of through the replacement entry point: run the replaced program file for the portable version, or open it from the Start menu for the installed version. The old copy opened through the replacement entry point does not know the program file has changed, so it keeps showing and checking for updates as the old version. Click **Update service** in the new version's privileged service card to switch it to the current version.

> [!TIP]
> Before upgrading, exit any older Argus instance opened through replacement, such as one running in the tray. While it remains running, opening Argus continues showing that instance; exiting it from the tray switches to the new version.

Uninstalling Argus also requires passing the restoration check. If restoration fails, files are kept and uninstallation is blocked, while configurations created by other tools remain untouched. For the detailed flow, see [Task Manager replacement](../../architecture/task-manager.md).
