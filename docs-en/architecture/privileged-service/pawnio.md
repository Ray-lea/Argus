# Preparing the PawnIO driver

This page covers downloading, verifying, installing and repairing the PawnIO driver, replacing another program's registration and migrating earlier versions. User instructions are in [Kernel sensors](../../guide/settings/kernel-sensors.md).

When the user enables the switch, the host confirms the privileged service is running and authorized before checking PawnIO. If installation or startup is needed, it launches a standalone UAC helper with `--argus-sensor-driver-manage`, or `--argus-sensor-driver-replace` after the user agrees to replace another program's registration (see [Replacing Another Program's Registration](#replacing-another-programs-registration)). Neither mode accepts extra arguments, custom install paths, download URLs, or custom service names.

## Package Download and Verification

The pinned package is [PawnIO 2.2.0](https://github.com/namazso/PawnIO.Setup/releases/tag/2.2.0), with URL, size, and SHA-256 stored in the [installer manifest](../../../crates/argus-service/vendor/pawnio/installer.json). Downloads allow only HTTPS on fixed GitHub release domains. After size and full digest match, WinVerifyTrust verifies the Authenticode signature and certificate revocation status.

## Installation and Startup

The installer is written into a staging folder under the protected `setup` directory writable only by Administrators and SYSTEM, holding a read-only file handle before execution to prevent tampering. Arguments are fixed to `-install -silent`.

Multiple Argus instances share an install lock. After waiting for the installer to exit, only files and folders created for this run are cleaned up without ever terminating a driver installation early. The install lock is then deleted, removing `setup` and the protected directory if empty.

Startup accepts only the `PawnIO` kernel service and verifies its protected official driver location and minimum version. A different service type with the same name is left intact. For compatible versions, readiness requires both a healthy service and a healthy PnP device. If the device is disabled, Argus prompts the user to enable it in Device Manager and retry.

## Repairing Device and Installation Records

Because the driver creates `\Device\PawnIO` only inside `AddDevice` for the `Root\PawnIO` device node, starting the service after that node has been deleted will not recreate the device, and the official installer exits with code 183 without recreating the node if the same version is already registered.

Therefore, when the installed driver version is not newer than the pinned installer, the helper runs `-uninstall -silent` with the pinned installer first and then `-install -silent` to rebuild the node, re-checking state once after downloading. Uninstall clears the registration while leaving the service and driver package intact, returns 0 even if unregistered, and can be retried if interrupted. Newer driver versions are never downgraded and report not ready instead.

Before installing or repairing, Argus checks `DisplayVersion` under `Uninstall\PawnIO` across both registry views. If the highest registered version exceeds the pinned installer, Argus prompts to repair using that version before requesting elevation or downloading, and checks again after downloading to avoid disturbing a newer version just installed by other software.

When another program deletes the `PawnIO` service or rewrites its driver path, the official uninstall entry may still remain. When the installer returns 183, Argus runs uninstall and then install once only if the registered version is verifiable and not newer than the pinned package. If the entry is missing, unverifiable, or still returns 183 on retry, it reports a registration conflict. When the version field alone is missing, the official installer may backfill it directly on initial install.

When the driver is stopped and its device reports Code 39, Argus checks `DEVPKEY_Device_DriverInfPath` on the service's sole present device, locates the bound `pawnio.inf` via `SetupGetInfDriverStoreLocationW`, and inspects the driver-store folder hierarchy—prompting to remove the damaged package only when the package folder exists and lacks `PawnIO.sys`. At that point the installer may already have repointed the service to `System32\drivers\PawnIO.sys`, so re-running it would keep reusing the damaged package.

Argus leaves the shared driver package in place. For manual removal steps, see [Troubleshooting the driver and device](../../guide/settings/kernel-sensors.md#troubleshooting-the-driver-and-device). Whenever setup fails or the installer returns a non-zero exit code, diagnostics log each install and uninstall exit code, pre- and post-operation uninstall versions, and device and driver-package states.

Device enumeration passes `CM_GETIDLIST_DONOTGENERATE` to inspect only existing device nodes. After startup completes, a fixed version IOCTL confirms device accessibility. The enabled setting is saved only after readiness is confirmed.

Turning off the switch or uninstalling Argus leaves the shared PawnIO driver installed. See [Hardware data sources and limitations](../../guide/hardware-data.md) for the meaning of each reading.

## Replacing Another Program's Registration

Because PawnIO's device name and service name are fixed, only one copy can exist on a system. Peripheral or hardware utilities may register `PawnIO` directly via `sc create` pointing to a bundled driver file (often 2.0 or 2.1) with no INF, device node, or uninstall entry. If the service type or filename does not match, or the version cannot be verified, the check reports the specific reason without touching the service.

Only when the driver resides outside supported directories (`ForeignDriverReason::ThirdPartyLocation`) does Settings explain the situation and ask whether to replace it with the official version. After user confirmation, the helper downloads and verifies the package, re-checks that the same registration is still present, requests the driver to stop (waiting up to 10 seconds), and runs the official installer. The installer repoints the service to the official driver in the driver store and creates the `Root\PawnIO` node and uninstall entry, leaving the third-party driver file untouched.

- If the driver stopped, the installer returns 0 and the driver can start immediately.
- If the driver is still held open by another app or loaded by PnP and cannot stop, the installer returns 3010 and prompts to restart Windows.
- If the other program later repoints or deletes the service again, re-enabling prompts once more and recovers via the 183 handling above.

At no point is the other program's driver file started, modified, or deleted. Official modules behave identically across PawnIO 2.0.1, 2.1.0, and 2.2.0, and 2.2.0 also exposes the legacy `\\.\PawnIO` path, so software using official modules normally keeps working after replacement.

## Reusing an Already Running Driver

Argus checks a running PawnIO device with the fixed version IOCTL. It reuses the device if it meets the minimum version, the PnP device is healthy, and the service is still running on recheck. A standard-permission host reads `sensor_driver_version` from the authenticated privileged service's `Ping` reply. If the reply omits the driver version, the host checks the driver file on disk.

Reuse neither reads nor loads driver files from disk and never changes system directory permissions. Logs record device version and file version separately. Disabled devices, reboot-pending states, or services that stopped by re-check preserve their respective errors.

Upgrading an existing driver or starting it from disk validates paths across the file and every ancestor directory, holding the verified path handle open until startup completes. When a directory or file fails owner, write-permission, or reparse-point checks, the return code encodes both directory depth and specific cause so the UI can pinpoint the affected directory and recovery steps, with a separate notice when the install staging directory fails verification. Live-device reuse results apply only to readiness checks. Startup flows always re-verify on-disk paths.

## Migrating from PawnIO 2.0

The signed driver in the official 2.0.1 installer lacks a `VERSIONINFO` resource. `driver/legacy.rs` identifies known official x64 and ARM64 binaries by file size and full SHA-256, rejecting any other binary without version info. Migration also requires the driver to live in the default `Program Files\PawnIO`, all uninstall entries present in both registry views to point there with a 2.0 version, and trusted registry key owners.

Default Windows uninstall-key permissions can include write access for Terminal Server User. Before running the legacy uninstaller, the helper temporarily renames the original key, creates a replacement writable only by Administrators and SYSTEM at the original path, copies and re-verifies all values, and removes the old key. Swapping key objects prevents pre-existing write handles from modifying the new copy. If copying fails, the original key is restored, and if the backup name is taken, migration stops while preserving the backup. Unexpected subkeys, registry symlinks, or a competing key created at the original path abort migration without recursively deleting unknown registry content.

Because the [official 2.2.0 installer](https://github.com/namazso/PawnIO.Setup/releases/tag/2.2.0) supports direct upgrades only from 2.1.0, migrating from 2.0 prepares and verifies both the legacy and new packages, re-checks the installation, and runs `-uninstall -silent` with the pinned 2.0.1 installer rather than executing the registry's uninstall command.

The legacy installer's URL, size, and digest are pinned in `legacy-installer.json` and likewise verified for Windows signatures. The child's `TEMP`/`TMP` point to the protected staging directory so cross-volume moves cannot fail. Legacy NTSTATUS return codes map to Win32 errors. Version 2.2.0 is installed only after uninstall succeeds and the old service is gone. If the service is still in use or pending deletion, migration stops and prompts for a restart without killing other monitoring tools or force-deleting the service.

## Enable Failure Diagnostics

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
