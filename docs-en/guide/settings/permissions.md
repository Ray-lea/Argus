# Permissions

This page describes the **Run as administrator** and **Privileged service** settings in the **Permissions** section on the Settings page. For kernel sensors and Task Manager replacement in the same section, see [Kernel sensors](kernel-sensors.md) and [Replace Task Manager](task-manager.md).

## Run as administrator

**Run as administrator** is available in release builds and is off by default.

> [!IMPORTANT]
> Running as administrator requires the current Windows account to belong to the Administrators group. Standard accounts can use the [Privileged service](#privileged-service) for the actions listed in that section.

After turning on **Allow running as administrator** and completing one Windows authorization prompt, the following entry points follow the administrator startup policy:

- Starting at sign-in
- Regular shortcuts and pinned icons
- Ctrl+Shift+Esc and the taskbar **Task Manager** entry point, when Task Manager replacement is also enabled

The global shortcut shows the running administrator instance; it does not launch Argus when it is not running.

The card displays both the authorization state and the current process permissions. Switching permissions restarts Argus while keeping settings and history; when switched during the welcome guide, the restart happens after the guide finishes or is skipped. Revoking authorization keeps the sign-in startup preference.

For administrator accounts with UAC turned off, processes use that account's default privileges. If administrator startup authorization becomes invalid, Argus opens with standard permissions and shows a repair entry here.

## Program directory permissions

Changing the owner or write permissions of Program Files or the Argus installation directory after installation can break administrator startup or the privileged service. Even then, you can still revoke administrator startup authorization, restore Windows Task Manager, or uninstall the service.

If launching the standard-permission window fails after revocation, the current window stays open and prompts to exit and reopen Argus. Before re-enabling these features, an administrator must restore the directory's security permissions; Argus does not modify system directory permissions automatically. For steps to inspect and restore them, see [Folder permissions](../troubleshooting.md#folder-permissions).

## Privileged service

The privileged service is installed manually and starts with Windows. Click **Install and enable**, review the authorization scope, and confirm the Windows administrator prompt so the background service can perform the following operations:

- Process management:
  - End processes or process trees, while still blocking critical system processes.
  - Set process priority, I/O priority, and memory priority; turn Efficiency mode on or off; suspend or resume processes.
  - Apply priority and Efficiency mode actions from automatic rules.
- Collection and queries:
  - Collect per-process network traffic when local collection is unavailable.
  - Collect per-process disk reads and writes when the system does not expose counters through standard process queries.
  - Perform read-only queries for ATA/SATA, USB-SAT, and SCSI/SAS disk identity and SMART health data on the disk details view.
  - Query file and directory locks by handle, including a process's current working directory.
- Services and connections:
  - Start, stop, restart, and delete Windows services, and change their startup type.
  - Close IPv4 TCP connections.

Each installation authorizes a single Windows account; another account must first uninstall the service with administrator permission and then install it again.

### Authorization scope

> [!CAUTION]
> Install the privileged service only for a trusted account. Authorization applies machine-wide, and any standard desktop program running under the current account can invoke the service for the operations listed above.

These operations include managing other users' processes, modifying Windows services, and querying process handles and resource counters. Critical system processes remain protected, and the service rejects calls from restricted tokens and AppContainers.

### Risks of the portable version

> [!CAUTION]
> Use the installed version if you need the privileged service. If using the portable version, place it in a folder that only administrators can write to.

When installing or updating the privileged service, enabling Task Manager replacement, or installing or starting PawnIO, Argus runs itself as administrator; installing the privileged service also copies the executable to run as SYSTEM.

The installed version defaults to Program Files. The installer checks permissions on the target folder and its parent directories, and sets administrator-only write permissions on a newly created install folder. If the chosen location cannot be protected this way (for example, another account can rename a parent folder, or the path is on a USB drive or network share), the installer explains why beforehand so another location can be chosen.

The portable version can be placed anywhere. If its folder is writable by standard users (such as Downloads or Desktop), existing malware on the PC could replace `argus.exe` beforehand and abuse the user's administrator approval to gain SYSTEM privileges.

### Starting and updating the service

When the service is stopped, click **Start service**. When the protocol version is incompatible, click **Update service** to replace the service binary in the protected directory. Until the connection is restored, manual actions and rules run with Argus's own permissions, and service-dependent readings are temporarily unavailable.

If a command disconnects or times out while executing, refresh the relevant page to verify the outcome before retrying.

### Damaged service

When the status shows "Damaged", the service is still registered in Windows, but its executable, authorization record, or service directory is missing—for example, due to power loss or a blue screen during an update or uninstallation. The service cannot start, and Windows logs a service startup failure on every boot.

The card lists the missing items. When Argus detects this state at startup, it displays a one-time notice in the bottom-right corner.

The available actions both require administrator permission:

- **Repair service**: Reinstalls the service files and starts the service. If the authorization record is missing, repair first shows the same authorization notice as installation; upon confirmation, it authorizes the service for the current account and restores any enabled Task Manager replacement to Windows Task Manager first.
- **Uninstall**: The only option available when the authorization record belongs to another account.

### Uninstalling the service

Clicking **Uninstall** removes the service, and Argus continues running with its current process permissions. The confirmation dialog explains what happens to the Task Manager entry point based on its current state: if Argus has replaced Task Manager, Windows Task Manager is restored first before the service is removed; if another program controls the entry point, its configuration is left unchanged.

If the status shows "Being removed" after uninstallation, another program still has the service open, such as the **Services** console. The service files have already been deleted, and Windows removes the service registration once those programs close or after restarting Windows; the service cannot be reinstalled until removal finishes.

When uninstalling Argus from Windows **Settings → Apps**, you can choose whether to uninstall or keep the service. The portable executable and the installed service copy are independent; before deleting a portable copy, uninstall any installed service here.

### Deleted service registration

Security software or registry cleaners may remove the service registration from the registry. After that, the service cannot start, though Windows retains its name until the next restart.

Argus shows this state as "Not installed". Clicking **Install and enable** reinstalls the service directly without needing a restart first. Before reinstalling, check the security software's quarantine or cleanup log and add Argus to the allowlist according to [Allowlist paths](task-manager.md#allowlist-paths).

### Service stopped or unable to start

When kernel sensors are enabled and the privileged service stops during use—without being installed, updated, or uninstalled from this window—Argus shows a one-time notice in the bottom-right corner; click **View** to open this card. Readings that rely exclusively on the privileged service, such as CPU core voltage, pause recording, and the corresponding history lanes note the reason.

Security software may block the service binary, causing Windows to deny starting the service. When installing, updating, repairing, or clicking **Start service** encounters this refusal, Argus retries several times over 30 seconds; if it is still denied, the card notes that security software may be blocking it and shows the service directory. Add that directory to the security software's allowlist or exclusions per [Allowlist paths](task-manager.md#allowlist-paths), then click **Start service** again.

### Process permissions and permission badge

Process details, startup item changes, and the Restart Manager portion of file-lock queries still use Argus's own permissions. Handle queries can use the service; when the service is unavailable, they fall back to the current account's permissions. Protected system processes may reject operations from the privileged service.

When the service is connected, the permission badge in the bottom-right status bar shows "Privileged service", while the UI process itself continues running as a standard user. Within about half a minute after the service stops or disconnects, the badge reverts to "Standard user".

### Per-process network traffic

Network traffic is read asynchronously in the background and typically trails local sampling by one refresh interval. When the service disconnects or collection is unavailable, network columns are hidden; upon recovery, Argus establishes a counter baseline first so accumulated bytes do not appear as an artificial spike. After 15 seconds with no client reading, the service closes the ETW session and restarts it on the next read.
