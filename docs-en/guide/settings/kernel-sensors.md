# Kernel sensors

This page describes the **Kernel sensors** switch in the **Permissions** section on the Settings page: the welcome guide step, preparing and upgrading the PawnIO driver, troubleshooting, sensor readings, turning off and uninstalling, and Comet Lake integrated graphics readings.

Kernel sensors are available on x64 systems only; ARM64 systems hide both this onboarding step and the setting.

## Welcome guide

The welcome guide offers a **Kernel sensors** step right after setting up the privileged service. Click **Set up service** to return to the previous step, or click **Next** to skip. The welcome guide and Settings page share progress and error messages, and the guide can be reopened from the [About](../README.md#about) page.

## Switch and driver setup

> [!IMPORTANT]
> Install or update and start the Argus privileged service before turning this switch on. Installing or starting PawnIO requires administrator permission; the Argus interface keeps its existing permissions.

The **Permissions** section provides the **Kernel sensors** switch, off by default. When turned on, Argus automatically checks PawnIO:

- If missing or older than 2.2.0, Argus downloads and installs the official release.
- If installed and up to date, Argus starts the driver.
- If a newer compatible version is already running, Argus reuses it directly.

Argus requests installation or administrator permission only when the switch is turned on manually, and verifies both the SHA-256 hash and the Windows signature of the official installer. If canceled, if verification fails, or if system policy blocks the driver, Argus displays the reason and leaves the switch off. You can switch pages while setup is in progress and return to check its status.

If the installer requires a reboot, restart Windows and turn the switch on again. You can also install it manually via **PawnIO website**.

When PawnIO is already running with a compatible version, Argus verifies the device and reuses it directly. Under standard permissions, the updated privileged service supplies the device version, so write permissions on the driver storage directory do not block enabling the switch. Installing, upgrading, or starting the driver still requires secure permissions on the files and parent directories; if a permission notice appears, an administrator must inspect those directories—Argus leaves system directory permissions unchanged.

Argus verifies both the service and device state before saving the enabled setting.

## Upgrading older PawnIO versions

> [!IMPORTANT]
> Close other hardware monitoring programs that use PawnIO before upgrading.

The official 2.0 release uses a different installation mechanism. After recognizing the known officially signed driver files and verifying the default install location and uninstall entry, Argus validates both the old and new installers, removes the older version with its official uninstaller, and installs the new version.

If the old service has not been removed or the installer requests a reboot, restart Windows and turn the switch on again. When installation metadata does not match, Argus stops automatic migration; uninstall the older version through Windows Apps settings and install the new version from the PawnIO website.

## Troubleshooting the driver and device

When the PawnIO device is in an abnormal state, resolve it as follows:

- If the device is disabled in Windows, enable it in Device Manager first, then retry.
- If the device configuration is marked pending restart, restart Windows and turn the switch on again.
- If the device was deleted (for example, uninstalled in Device Manager) while the driver remains installed, the driver cannot load and Kernel sensors reports the driver as unavailable. Turn the switch off and back on: Argus runs the official 2.2.0 installer to uninstall and reinstall PawnIO and restore the device. If the installed version is newer than 2.2.0, Argus does not downgrade it; reinstall it from the PawnIO website instead.

## Sensor readings

On the Performance page's CPU view, the **Internal sensors** card groups readings under Power and limits, Voltage and current, Clocks, and Temperatures, while the **Per-core readings** card displays each physical core's temperature, effective clock, power, VID, and average active time.

Platform-specific readings and labels:

- On Ryzen 7000/9000, SVI3 core supply voltage and VID are labeled separately.
- On Intel, PL1/PL2, thermal headroom, Ring clock, and limit status are reported, with active status separated from hardware history.
- Windows idle states and AMD SMU residency percentages are labeled separately.
- Supported motherboards also display fan channel speeds along with matched power rails, motherboard, and VRM temperatures.

For supported hardware, see [Consumer hardware compatibility](../hardware-data.md#consumer-hardware-compatibility).

## Turning off and uninstalling

Turning the switch off stops Argus from requesting kernel readings while built-in Windows collection continues; the service releases the module after 65 seconds without reads.

Turning off the switch or uninstalling Argus does not uninstall the shared PawnIO driver. It can be uninstalled separately through Windows Apps settings.

## Comet Lake integrated graphics

Temperature, clock, VID, GT/media activity, and limit status for Comet Lake S/H integrated graphics are controlled by this same switch, with readings shown on the corresponding GPU page where VID indicates requested voltage. The GPU page shows kernel sensor status and explains when sensors are disabled or fail to read.

Core clock and shared logic clock show raw values directly, including valid 0 MHz readings; minimum and maximum operating frequencies represent capability bounds and are listed separately. Shared memory clock is derived from controller configuration using the nominal reference, with DDR data rate at roughly twice that figure.

Integrated GPU RAPL power prefers valid PP1 energy deltas read directly by the service, falling back to Windows counters when unavailable, and is not duplicated on the CPU page.

Installing a newer version of Argus refreshes an already installed privileged service; systems without the service still need to install it first.
