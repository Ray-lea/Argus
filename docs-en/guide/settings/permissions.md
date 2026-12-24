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

The authorization applies only to the program file that was running when it was turned on. A copy of Argus elsewhere, such as a portable copy kept apart from the installed one, runs with the permissions it was started with and does not open the authorized build instead; to run it with administrator permissions, run it as administrator.

The global shortcut shows the running administrator instance; it does not launch Argus when it is not running.

The card displays both the authorization state and the current process permissions. Switching permissions restarts Argus while keeping settings and history; when switched during the welcome guide, the restart happens after the guide finishes or is skipped. Revoking authorization keeps the sign-in startup preference.

For administrator accounts with UAC turned off, processes use that account's default privileges. If administrator startup authorization becomes invalid, Argus opens with standard permissions and shows a repair entry here.

## Program directory permissions

Changing the owner or write permissions of Program Files or the Argus runtime directory can break administrator startup or the privileged service; even then, you can still revoke authorization, restore Task Manager, or uninstall the service. For steps to restore folder permissions, see [Folder permissions](../troubleshooting.md#folder-permissions).

## Privileged service

The privileged service is installed manually and starts with Windows. Click **Install and enable**, review the authorization scope, and confirm the Windows administrator prompt so the background service can perform the following operations:

- Process management:
  - End processes or process trees, while still blocking critical system processes.
  - Set process priority, I/O priority, memory priority, and CPU cores (CPU Sets); turn Efficiency mode on or off; suspend or resume processes.
  - Apply priority and Efficiency mode actions from automatic rules.
- Collection and queries:
  - Collect per-process network traffic when local collection is unavailable.
  - Collect per-process disk reads and writes when the system does not expose counters through standard process queries.
  - Perform read-only queries for ATA/SATA, USB-SAT, NVMe drives in USB enclosures, and SCSI/SAS disk identity and SMART health data on the disk details view.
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

The portable version can be placed anywhere. If its folder is writable by standard users (such as Downloads, Desktop, or the default Scoop directory), existing malware on the PC could replace `argus.exe` beforehand and abuse administrator approval to gain SYSTEM privileges. Before you enable the privileged service, running as administrator, kernel sensors, or Task Manager replacement in the portable version, Argus notes that the portable version has no Windows uninstall entry. After updating, click **Update service** manually.

Before deleting the portable version's program file, run **Clean up system components** under **Settings → Permissions** or on the **About** page (or uninstall the service and turn off running as administrator and starting at sign-in one by one). The cleanup removes running as administrator only for the current account; the privileged service and Task Manager replacement apply to the whole computer, so they are removed even if another account turned them on. For the full scope of the cleanup, see [Removing the portable version](../../start/install.md#removing-the-portable-version); for the differences from the installed version, see [Install and update](../../start/install.md).

### Starting and updating the service

When the service is stopped, click **Start service**. When the protocol version is incompatible, click **Update service** to replace the service binary in the protected directory. Until the connection is restored, manual actions and rules run with Argus's own permissions, and service-dependent readings are temporarily unavailable.

If a command disconnects or times out while executing, refresh the relevant page to verify the outcome before retrying.

### Damaged service

When the status shows "Damaged", the service is still registered in Windows, but its executable, authorization record, or service directory is missing (for example, after a power loss during an update or uninstallation). The card lists the missing items and—depending on authorization ownership—offers **Repair service** (reinstalling and starting the service, or re-authorizing it for the current account after restoring Windows Task Manager if the authorization record was lost) or **Uninstall** (the only option when the authorization record belongs to another account).

### Uninstalling the service

Clicking **Uninstall** removes the service, restoring any replaced Task Manager entry point to Windows Task Manager first. If the status shows "Being removed", another program such as the **Services** console still has the service open; closing it or restarting Windows finishes removal automatically. When uninstalling Argus from Windows **Settings → Apps**, you can choose whether to uninstall or keep the service.

### Service stopped or unable to start

The service configures automatic failure recovery: after an unexpected exit, Windows attempts to restart it after 5, 15, and 60 seconds, stopping after three consecutive failures. If the privileged service stops while kernel sensors are enabled, Argus shows a one-time notice in the bottom-right corner and pauses recording sensor readings that depend on the service.

If security software blocks the binary and Windows refuses to start the service, Argus retries for up to 30 seconds; if still denied, add the service directory to your allowlist per [Allowlist paths](task-manager.md#allowlist-paths) and click **Start service** again. If the service registration was deleted from the registry by security software or a cleaner tool, the card shows "Not installed"—add the allowlist exclusion and click **Install and enable** directly without restarting Windows.

### Process permissions and permission badge

Process details, startup item changes, and the Restart Manager portion of file-lock queries still use Argus's own permissions. Handle queries can use the service; when the service is unavailable, they fall back to the current account's permissions. Protected system processes may reject operations from the privileged service.

When the service is connected, the permission badge in the bottom-right status bar shows "Privileged service", while the UI process itself continues running as a standard user. Within about half a minute after the service stops or disconnects, the badge reverts to "Standard user".

### Per-process network traffic

Argus starts local network collection after completing its first sample. When local collection is unavailable, Argus reads network traffic from the privileged service in the background, typically trailing local sampling by one refresh cycle. After 15 consecutive seconds with no client reading, the service closes its Event Tracing for Windows (ETW) session.

When Windows runs out of ETW logger sessions or network provider subscriptions, the Network column may remain hidden temporarily even while the privileged service is connected. Leftover sessions from exited third-party programs still consume slots; restarting the computer frees them.

When slots run out, both the privileged service and an elevated Argus instance retry automatically. Once collection recovers, Argus establishes a counter baseline first so accumulated bytes do not appear as an artificial spike.
