# Installation and updates

This page covers system requirements for Argus, the differences between the installed and portable versions, how to download, install, update, and uninstall Argus, and where data is stored.

## System requirements

Argus requires the following system and hardware environment:

- Operating system: Windows 10 22H2 (build 19045) or later, including Windows 11; supports both x64 and ARM64 architectures.
- Graphics: DirectX 11–capable graphics device and driver.

See [System compatibility](../guide/hardware-data.md#system-compatibility) for feature differences and permission requirements across Windows versions.

## Choosing a version

> [!IMPORTANT]
> On v0.7.0 or earlier, manually download and run [v0.9.2](https://github.com/Ray-lea/Argus/releases/tag/v0.9.2) before upgrading to the latest release, even if Argus offers a newer version. For an installed copy, complete the v0.9.2 installation and launch it once.

Each release provides an installed version and a portable version, both available for x64 and ARM64:

| Edition | Files | Highlights |
| --- | --- | --- |
| Installed (recommended) | `Argus_<version>_x64-setup.exe`, `Argus_<version>_arm64-setup.exe` | Installs to Program Files for all users and supports in-app updates |
| Portable | `Argus_<version>_x64.exe`, `Argus_<version>_arm64.exe` | Single executable that runs directly |

Both editions share the same settings and history data, so switching from the portable version to the installed version requires no reconfiguration. Compared with the installed version, the portable version lacks:

- In-app updates
- Start menu shortcut and uninstall entry
- Automatic updates for the privileged service and Task Manager replacement alongside new releases

> [!WARNING]
> Installing the privileged service when the portable executable is placed in a folder writable by standard users introduces a privilege-escalation risk via binary replacement. Use the installed version when you need the privileged service; see [Risks of the portable version](../guide/settings/permissions.md#risks-of-the-portable-version).

## Download and verification

Download the latest stable release from the [official download page](https://argustask.com/download/) or any release from [GitHub Releases](https://github.com/Ray-lea/Argus/releases). Every release includes a `SHA256SUMS.txt` file listing the SHA-256 checksums for all published files.

Depending on whether you downloaded the x64 or ARM64 installer, run the corresponding command in PowerShell to compute its SHA-256 hash and compare it with `SHA256SUMS.txt`:

```powershell tab="x64"
Get-FileHash .\Argus_<version>_x64-setup.exe -Algorithm SHA256
```

```powershell tab="ARM64"
Get-FileHash .\Argus_<version>_arm64-setup.exe -Algorithm SHA256
```

## Installing

Installing and upgrading require administrator approval. Follow these steps to install:

1. Run the installer and approve the Windows administrator prompt.
2. Confirm the install location on the setup page and click **Install**.
3. Once installation completes, click **Launch Argus**, or open Argus later from the Start menu.

When an older version is already installed, the setup page shows the version upgrade path and changes the button to **Upgrade**, updating in place without uninstalling first. Installing an older version over a newer one is not supported directly; uninstall the newer version first.

During a fresh install, if the chosen location is not on a local fixed drive or the folder permissions are unsafe, Setup explains why and lets you either install anyway or choose another folder. See [Install location permissions](../development/release.md#install-location-permissions) for the validation rules.

## Updating

The installed version upgrades through in-app updates:

- Automatic checks run about 1 minute after startup and once per day thereafter; you can also check manually in **Settings → Updates**.
- Choose Stable or Beta. **Automatic** prefers a recent successful source, either GitHub or the official mirror. It tries a proxy if both fail. **Official mirror only** limits requests to the mirror. The installed version can resume downloads.
- Argus checks both signatures on installers and release notes separately. Installation requires valid Minisign and ML-DSA-65 signatures on the installer.

See [Updates](../guide/settings/updates.md) for update settings and download sources. [Upgrading from older versions and data](../guide/settings/updates.md#upgrading-from-older-versions-and-data) explains which versions support direct upgrades and what data is preserved.

The portable version does not support in-app updates; download the new version from the website or GitHub and replace the existing executable. When Argus is not installed on the computer, the Task Manager replacement entry point opens a copy of the portable version, which likewise offers only a download link. If Task Manager replacement was turned on in the portable version, after replacing the executable, run the new version directly once and update the privileged service so the replacement entry point opens the new version; see [Task Manager replacement: Updates and uninstallation](../guide/settings/task-manager.md#updates-and-uninstallation).

## Uninstalling

Uninstall the installed version through the Windows apps list. The uninstaller's confirmation page offers an option to also delete application data. The portable version has no Windows uninstall entry: clean up system components in Argus first, then delete the executable.

> [!CAUTION]
> Deleted application data cannot be recovered. Back up the history folder first if you want to keep your usage history.

Turning off kernel sensors or uninstalling Argus does not uninstall the shared PawnIO driver; if no other software uses it, uninstall it separately from the Windows apps list. When the PawnIO driver is installed on the computer, the installed version's uninstaller completion page also notes this. Data folders not chosen for automatic deletion remain in the locations listed below and can be deleted manually.

### Uninstalling the installed version

Follow these steps to uninstall:

1. Open **Settings → Apps → Installed apps** on Windows 11 (or **Settings → Apps → Apps & features** on Windows 10), find Argus, and select Uninstall.
2. On the uninstaller's confirmation page, choose whether to also delete application data, then confirm.

If the privileged service is installed, the uninstaller also asks whether to remove it; removing the service restores Windows Task Manager first.

### Removing the portable version

How to remove the portable version depends on which system components were turned on:

- If the privileged service, running as administrator, Task Manager replacement, and starting at sign-in are all off, exit Argus and delete the executable.
- If any of these features are on, keep the executable and `C:\Program Files\Argus Privileged` in place until cleanup finishes. In the portable version, click **Clean up system components** under **Settings → Permissions** or **About**. Follow the prompts to restore Task Manager, uninstall the privileged service, and remove the administrator scheduled task and sign-in startup entry. If app data is also deleted, Argus stops saving further settings changes for this session. Exit and delete the executable.
- If you already deleted the executable after turning on Task Manager replacement, run `C:\Program Files\Argus Privileged\argus-taskmgr-recover.exe` to restore Windows Task Manager, or download the portable version again and clean up from Settings.

**Clean up system components** covers the following:

- Task Manager replacement and the privileged service apply to the whole computer, so they are removed even if another account or the installed version turned them on.
- Running as administrator and starting at sign-in are cleaned up only for the current account; other accounts' running as administrator stays unchanged.
- When you choose to delete application data, the current account's settings, diagnostic logs, and history are deleted. If history is stored in another location, only the files Argus wrote to that folder are deleted; any other files in the folder, and the folder itself, are kept.
- Until every item's status has been checked, the wizard does not say the executable can be deleted directly; if some status cannot be read, starting the cleanup checks again and removes the items still turned on.

## Data locations

Both the installed and portable versions store their data in the same folders:

| Data | Location |
| --- | --- |
| Settings and UI preferences | `%APPDATA%\dev.argus.taskmanager` |
| History records | `%LOCALAPPDATA%\dev.argus.taskmanager\history` (changeable in Settings) |
| Language plugins | `%LOCALAPPDATA%\dev.argus.taskmanager\plugins\language` |
| Digital signature verification results | `%LOCALAPPDATA%\dev.argus.taskmanager\signatures.json` |
| Diagnostic logs | `%LOCALAPPDATA%\dev.argus.taskmanager\logs\diagnostics` |

You can open the diagnostic logs folder from the **About** page and attach the relevant logs when reporting an issue.
