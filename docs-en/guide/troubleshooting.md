# Common errors

This page summarizes common errors and fixes when enabling the privileged service, running as administrator, kernel sensors, or Task Manager replacement, plus recording and startup problems caused by NVIDIA driver profiles. Clicking **How to fix** below an error on the Settings page or in the welcome guide opens the corresponding section.

## Folder permissions

The privileged service and administrator startup run executables in `C:\Program Files\Argus Privileged` (the service folder) as SYSTEM or as administrator. To prevent programs under other accounts from replacing those files, Argus checks `C:\Program Files`, the service folder, and the files inside before installing, updating, repairing, or starting; kernel sensors perform the same check on the PawnIO driver folder. If a check fails, Argus stops the operation, names the folder in the error message, and never modifies its permissions automatically.

These folders may be modified only by SYSTEM, Administrators, and TrustedInstaller, and must be owned by one of them. The default settings for each folder are listed below:

| Folder | Owner | Inherits parent permissions | Users permissions |
| --- | --- | --- | --- |
| `C:\Program Files` | TrustedInstaller | No | Read & execute |
| Service folder | Administrators | No | Read & execute |
| PawnIO driver folder | Depends on install location | Depends on install location | Not writable |

Run all commands below in an administrator terminal: right-click the **Start** button and select **Terminal (Admin)**, or **Windows PowerShell (Admin)** on Windows 10. To inspect a folder's permissions and owner, replace `<folder>` with the path from the error message:

```powershell
icacls "<folder>"
(Get-Acl "<folder>").Owner
```

The default output for `C:\Program Files` on English Windows is shown below. On Windows in other languages, some account names appear in the local language:

```text
C:\Program Files NT SERVICE\TrustedInstaller:(F)
                 NT SERVICE\TrustedInstaller:(CI)(IO)(F)
                 NT AUTHORITY\SYSTEM:(M)
                 NT AUTHORITY\SYSTEM:(OI)(CI)(IO)(F)
                 BUILTIN\Administrators:(M)
                 BUILTIN\Administrators:(OI)(CI)(IO)(F)
                 BUILTIN\Users:(RX)
                 BUILTIN\Users:(OI)(CI)(IO)(GR,GE)
                 CREATOR OWNER:(OI)(CI)(IO)(F)
                 APPLICATION PACKAGE AUTHORITY\ALL APPLICATION PACKAGES:(RX)
                 APPLICATION PACKAGE AUTHORITY\ALL APPLICATION PACKAGES:(OI)(CI)(IO)(GR,GE)
                 APPLICATION PACKAGE AUTHORITY\ALL RESTRICTED APPLICATION PACKAGES:(RX)
                 APPLICATION PACKAGE AUTHORITY\ALL RESTRICTED APPLICATION PACKAGES:(OI)(CI)(IO)(GR,GE)
```

### Restore the default permissions

The commands below restore the default owner and permissions of `C:\Program Files` or the service folder, which also removes any extra access granted to other accounts. Subfolders that inherit from that folder are updated with it; subfolders with their own permissions stay unchanged.

> [!CAUTION]
> Modify only the folder named in the error: do not run `icacls /reset`, `icacls /t`, or `takeown /r`, and do not check the options in Properties to replace all child object permissions or owners. Those operations rewrite the permissions of every program inside and cannot be undone.

Run the commands in PowerShell; they do not work in Command Prompt. They save the current owner and permissions to your user folder, then write the defaults. If the error names `C:\Program Files`, run:

```powershell
$folder = "C:\Program Files"
$acl = Get-Acl $folder
$acl.Sddl | Set-Content "$HOME\Argus-permissions-$(Get-Date -Format yyyyMMdd-HHmmss).txt"
$acl.SetSecurityDescriptorSddlForm("O:S-1-5-80-956008885-3418522649-1831038044-1853292631-2271478464D:PAI(A;OICIIO;GA;;;CO)(A;OICIIO;GA;;;SY)(A;;0x1301bf;;;SY)(A;OICIIO;GA;;;BA)(A;;0x1301bf;;;BA)(A;OICIIO;GXGR;;;BU)(A;;0x1200a9;;;BU)(A;CIIO;GA;;;S-1-5-80-956008885-3418522649-1831038044-1853292631-2271478464)(A;;FA;;;S-1-5-80-956008885-3418522649-1831038044-1853292631-2271478464)(A;;0x1200a9;;;AC)(A;OICIIO;GXGR;;;AC)(A;;0x1200a9;;;S-1-15-2-2)(A;OICIIO;GXGR;;;S-1-15-2-2)", "Owner, Access")
Set-Acl $folder $acl
```

If the error names the service folder, run:

```powershell
$folder = "C:\Program Files\Argus Privileged"
$acl = Get-Acl $folder
$acl.Sddl | Set-Content "$HOME\Argus-permissions-$(Get-Date -Format yyyyMMdd-HHmmss).txt"
$acl.SetSecurityDescriptorSddlForm("O:BAG:BAD:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;FRFX;;;BU)", "Owner, Access")
Set-Acl $folder $acl
```

This takes longer when the folder holds many files; keep the terminal open until it finishes. Then inspect the folder's permissions and owner again to confirm that the defaults are back, and retry in Argus. To undo the change, run the following commands, replacing `<folder>` with the folder you changed and `<backup file>` with the saved file in your user folder, whose name starts with `Argus-permissions-`:

```powershell
$acl = Get-Acl "<folder>"
$acl.SetSecurityDescriptorSddlForm((Get-Content "<backup file>"), "Owner, Access")
Set-Acl "<folder>" $acl
```

### Programs no longer open or install after a permission change

After `icacls /inheritance:r` was run on `C:\Program Files`, programs may report that access is denied and installers may fail to write files. To fix this, [restore the default permissions](#restore-the-default-permissions) of `C:\Program Files`.

When that folder inherits its permissions from `C:\`, this option removes the access of SYSTEM and Administrators. From then on, `icacls` cannot update subfolders owned by SYSTEM or TrustedInstaller, yet still reports success.

### A folder is writable by other accounts

The check fails if the `icacls` output grants write permissions (`F`, `M`, `W`, `WD`, `AD`, `D`, `DC`, `WDAC`, `WO`, etc.) to any account or group other than TrustedInstaller, SYSTEM, or Administrators. Entries marked `(I)` on `C:\Program Files` or the service folder indicate that permission inheritance is enabled, which is also non-default. Common causes are granting "Full control" to Users or the current account in folder Properties, or enabling inheritance.

If the error names `C:\Program Files` or the service folder, [restore the default permissions](#restore-the-default-permissions).

For other folders, remove each of these accounts or groups with the command below, replacing `<account or group>` with the name before the colon in `icacls` output. Entries marked `(I)` come from the parent folder and must be removed there. Run `icacls` again to confirm, then retry in Argus:

```powershell
icacls "<folder>" /remove:g "<account or group>"
```

### The folder has the wrong owner

The check fails if `(Get-Acl "<folder>").Owner` is not SYSTEM, the Administrators group, or TrustedInstaller. This commonly happens when the owner was changed to the current account in folder Properties under **Advanced**. The individual account named Administrator is a single user, not the Administrators group.

If the error names `C:\Program Files` or the service folder, [restore the default permissions](#restore-the-default-permissions), which also restores the owner.

> [!WARNING]
> Pass `/a` to `takeown` and do not pass `/r`: omitting `/a` sets the owner to the current account, and adding `/r` rewrites the owner of every file inside the folder.

For other folders, run the following command to set the owner to the Administrators group, then retry:

```powershell
takeown /f "<folder>" /a
```

### The folder is a symbolic link or junction

When the path named in the error is a symbolic link or directory junction, the actual files live elsewhere and Argus cannot verify their permissions, so the operation stops. This commonly occurs after moving folders to another drive with a disk-migration tool.

If the path is `C:\Program Files`, restore it using the original migration tool first. If the path is the service folder, run the following command to remove only the junction itself; the files at the migration target are kept. Then click **Repair service** in the **Privileged service** card (**Install and enable** if the service is not installed), and Argus recreates the service folder. If **Run as administrator** is on, also click **Repair authorization** in its card:

```powershell
cmd /c rmdir "C:\Program Files\Argus Privileged"
```

Do not pass `/s` to `rmdir`, and do not use `Remove-Item`: either may delete the files at the target location as well.

### The folder has no valid permissions

The check fails if the folder has no permission list (granting every account full control) or contains entries Argus cannot evaluate, such as conditional access entries. Third-party permission managers or security tools typically write these settings.

Undo the change to this folder in that tool. If that is not possible, [restore the default permissions](#restore-the-default-permissions) of `C:\Program Files` or the service folder; for other folders, remove the unusual entries in folder Properties under **Security → Advanced**. If the source cannot be identified, attach the `icacls` output and the [diagnostic log](README.md#logs) to a bug report.

### Files or subfolders have unsafe permissions

The folder named in the error passed the check itself, but a file or subfolder inside has an invalid owner or permissions, or contains a symbolic link or directory junction.

If the error names the service folder, click **Uninstall** in the **Privileged service** card, then click **Install and enable**: uninstalling deletes the service files and authorization record, and reinstalling writes them back with the correct permissions. For other folders, run the following commands to list their files and links, then resolve them using the sections above:

```powershell
icacls "<folder>\*"
cmd /c dir /al /s "<folder>"
```

## Privileged service and Run as administrator

The errors below appear in the **Privileged service** and **Run as administrator** cards and are either unrelated to folder permissions or require ruling out other causes first.

### Access denied

Windows may return "Access is denied" when installing, updating, or uninstalling the privileged service. Common causes include:

- The Administrators group lost Modify permission on `C:\Program Files`, typically after changing that folder's permissions through another method.
- Security software blocked writes to Program Files or service creation. Check the security software's block log and add Argus to its allowlist using [Allowlist paths](settings/task-manager.md#allowlist-paths).

The output of `icacls "C:\Program Files"` should include a `BUILTIN\Administrators` line with `(M)` or `(F)` and without `(IO)`; entries with `(IO)` apply only to subfolders. If there is no such line, [restore the default permissions](#restore-the-default-permissions) and retry.

### The account is not an administrator

**Run as administrator** requires the current Windows account to belong to the Administrators group and cannot be enabled on a standard account. Use the [Privileged service](settings/permissions.md#privileged-service) instead: enter an administrator account's password once during installation to authorize the current account for process and service management through the service.

### The administrator startup task cannot be created

When Windows Task Scheduler cannot create the administrator startup task, **Run as administrator** remains off. A common cause is scheduled-task protection in security software such as 360: locate the blocked Argus action in the security software's block log, allow it, and retry. If no matching entry exists, attach the [diagnostic log](README.md#logs) to a bug report.

### Administrator startup needs repair

When **Run as administrator** is enabled but Argus did not start elevated, the **Run as administrator** card prompts for repair. Common situations include:

- After updating Argus, the administrator startup copy is still an older version: exit Argus, open the new executable, and click **Repair authorization**.
- Automatic administrator startup did not complete and Argus is running with standard permissions: click **Repair authorization** and complete the Windows authorization prompt.

If repair reports a folder issue, follow [Folder permissions](#folder-permissions).

### The service is authorized for another account

The privileged service authorizes only one Windows account at a time. When the service was installed by another account, the current account cannot use, update, or repair it.

To switch it to the current account, click **Uninstall**, complete the administrator prompt, and then click **Install and enable**. After uninstallation, the previous account can no longer use the service, and any enabled Task Manager replacement is restored to Windows Task Manager first.

### A service with the same name is not from Argus

Windows already has a service named `ArgusPrivileged`, but its service type, logon account, or executable path does not match a service installed by Argus—for example, its logon identity was changed in the **Services** console, or another tool rewrote its executable path. Argus does not update, uninstall, or overwrite such a service. Run the following command to inspect its configuration:

```powershell
sc.exe qc ArgusPrivileged
```

For a service installed by Argus, `TYPE` is `WIN32_OWN_PROCESS` and `SERVICE_START_NAME` is `LocalSystem`. `BINARY_PATH_NAME` points to `argus-service.exe` in the service folder with the `--argus-service` argument; if it points to another program, the service belongs to that software and must not be deleted.

> [!CAUTION]
> Confirm that the executable path is inside the service folder before deleting: a deleted service registration cannot be restored.

If the executable path is inside the service folder, run the following commands to stop and delete the service registration, then click **Install and enable** in Argus. While the service is still running, Windows only marks it for deletion and it cannot be installed again; if the service is not running, the first command reports that the service has not been started, which can be ignored:

```powershell
sc.exe stop ArgusPrivileged
sc.exe delete ArgusPrivileged
```

## Slow Task Manager startup or unresponsive window

If Argus starts slowly, fails to show its window, or stops responding after appearing, note the trigger time and how it was opened, locate `argus.log` in the [diagnostic logs](README.md#logs), and attach `taskmgr.log` from the same folder (if present) to your bug report. For the meaning of startup and stall diagnostic fields in the log, see [Native host](../architecture/host.md).

## NVIDIA Instant Replay records automatically or Argus crashes on launch

The NVIDIA display driver ships an application profile, "GOM - Optical Measuring Techniques", that identifies GOM's measurement software of the same name only by the file name `argus.exe` without checking its folder, so the Argus main program is treated as that software wherever it is. NVIDIA App then treats Argus as a game, which may cause the following:

- With **Instant Replay** on, an Instant Replay indicator appears in a corner of the screen once the Argus window gets focus, and saved replays go to a folder named "GOM - Optical Measuring Techniques". Recording stops when `argus.exe` exits.
- Versions before 0.9.0 exit immediately after launch; the Application Error entry in Windows Event Viewer lists `NvPresent64.dll` as the faulting module with exception code `0x80000003`.

This profile matches only the main program `argus.exe`. `argus-taskmgr-ui.exe`, opened through Task Manager replacement, and `argus-admin.exe`, used when running as administrator, are unaffected, so recording on the same computer may appear or disappear depending on how Argus was opened.

With an NVIDIA GPU, `argus.log` in the [diagnostic logs](README.md#logs) records at startup the application profile the driver chose for Argus, on a line beginning with `NVIDIA application profile`. If it names "GOM - Optical Measuring Techniques", this section applies.

### Stopping automatic recording

The following steps take place in NVIDIA App and must be done by you; Argus does not change driver profiles. After turning off **Instant Replay** in the NVIDIA App overlay (Alt+Z by default), showing the Argus window no longer starts recording; turn it back on when you want to record games.

Do not work around this by renaming `argus.exe`: the installer and in-app updates replace only `argus.exe`, so a renamed program no longer updates with them, and Start menu shortcuts still point to the original file.

### Crashing on launch

The same crash record has also appeared when NVIDIA Smooth Motion (AI frame generation) took effect for Argus, and turning off Smooth Motion resolved it. Version 0.9.0 and later, on detecting that Smooth Motion is in effect, first test the GPU's rendering in a separate process and temporarily switch to another GPU or CPU rendering if the test fails; see [Hardware acceleration](settings/animation.md#hardware-acceleration).

If you still use a version before 0.9.0, update to the latest version. If you cannot update for now, turn off Smooth Motion in NVIDIA App before launching Argus. If the same crash still occurs after updating, note the time of the crash and submit a bug report with `argus.log` from the [diagnostic logs](README.md#logs).

## Errors covered on other pages

Fixes for the following errors are documented on their respective feature pages:

- Service stopped, or Windows refuses to start the service: see [Service stopped or unable to start](settings/permissions.md#service-stopped-or-unable-to-start).
- Service shows "Damaged": see [Damaged service](settings/permissions.md#damaged-service).
- Incompatible service version: see [Starting and updating the service](settings/permissions.md#starting-and-updating-the-service).
- PawnIO device disabled, pending restart, failing to load, missing files in the driver package, or conflicting with installation records: see [Troubleshooting the driver and device](settings/kernel-sensors.md#troubleshooting-the-driver-and-device).
- Task Manager replacement conflict, registry operation denied, or program file in use: see [Replace Task Manager](settings/task-manager.md#enabling-replacement) and [Antivirus interference](settings/task-manager.md#antivirus-interference).
