# Kernel sensors

This page describes the **Kernel sensors** switch in the **Permissions** section on the Settings page: the welcome guide step, preparing and upgrading the PawnIO driver on x64, ARM64 thermal-zone readings, troubleshooting, hints when readings are missing, and turning off or uninstalling.

Kernel sensors are provided by the privileged service on both x64 and ARM64. On x64, PawnIO modules read internal processor sensors; on ARM64, the privileged service reads whitelisted Qualcomm ACPI thermal-zone temperatures without installing PawnIO, so there are no driver preparation, repair, or uninstall steps.

## Welcome guide

The welcome guide offers a **Kernel sensors** step right after setting up the privileged service. Click **Set up service** to return to the previous step, or click **Next** to skip. The welcome guide and Settings page share progress and error messages, and the guide can be reopened from the [About](../README.md#about) page.

## Switch and driver setup

> [!IMPORTANT]
> Install or update and start the Argus privileged service before turning this switch on. On x64, installing or starting PawnIO requires administrator permission while the Argus interface keeps its existing permissions; on ARM64, PawnIO is not installed.

The **Permissions** section provides the **Kernel sensors** switch, off by default. On x64, turning it on makes Argus automatically check PawnIO; on ARM64, Argus only checks whether the privileged service is running and downloads or installs no driver.

On x64:

- If missing or older than 2.2.0, Argus downloads and installs the official release.
- If installed and up to date, Argus starts the driver.
- If a newer compatible version is already running, Argus reuses it directly.

Argus requests installation or administrator permission only when the switch is turned on manually, and verifies both the SHA-256 hash and the Windows signature of the official installer. If canceled, if verification fails, or if system policy blocks the driver, Argus displays the reason and leaves the switch off. You can switch pages while setup is in progress and return to check its status, or click **PawnIO website**; **Repair driver** is unavailable until setup finishes.

If the installer requires a reboot, restart Windows and turn the switch on again. You can also install it manually via **PawnIO website**. On x64, if a driver upgrade was interrupted, Argus shows a one-time recovery reminder on the next normal launch without installing the driver automatically; on ARM64, Argus only checks the privileged service and shows no PawnIO recovery prompt.

On x64, when PawnIO is already running with a compatible version, Argus reuses it directly; installing, upgrading, or starting the driver requires secure permissions on the files and parent directories, and if a notice appears an administrator must inspect those folders (see [Folder permissions](../troubleshooting.md#folder-permissions)). Argus saves the enabled state once all checks pass.

## Upgrading older PawnIO versions

The PawnIO driver preparation, upgrade, and troubleshooting sections apply to x64 only; ARM64 installs no PawnIO.

> [!IMPORTANT]
> Close other hardware monitoring programs that use PawnIO before upgrading.

The official 2.0 release uses a different installation mechanism. After recognizing the known officially signed driver files and verifying the default install location and uninstall entry, Argus validates both the old and new installers, removes the older version with its official uninstaller, and installs the new version.

If the old service has not been removed or the installer requests a reboot, restart Windows and turn the switch on again. When installation metadata does not match, Argus stops automatic migration; uninstall the older version through Windows Apps settings and install the new version from the PawnIO website.

## Troubleshooting the driver and device

When enabling fails, resolve the issue according to the reason reported by Argus:

- **Device disabled or pending restart**: Enable the PawnIO device in Device Manager, or restart Windows first and try again.
- **Device deleted while the driver remains installed**: Click **Repair driver** (or toggle the switch off and back on) so Argus reinstalls 2.2.0 to restore the device; if a newer version is installed, reinstall it from the PawnIO website instead.
- **Missing driver file or load failure (Code 39)**: Check your security software's quarantine log and inspect PawnIO's **Events** tab in **Device Manager**; follow the expandable steps below to remove a damaged driver package only when Argus specifically reports that `PawnIO.sys` is missing from the driver store package.
- **Conflicting installation records**: Close other programs using PawnIO, uninstall PawnIO under Windows **Settings → Apps → Installed apps**, and install the same or a newer version from the PawnIO website.
- **PawnIO registered by other software**: When an existing `PawnIO` service points to a driver outside the official install directory, Argus asks whether to replace that registration with the officially signed release. Replacement leaves the original driver file untouched, and software using official PawnIO modules typically continues working normally; hardware readings in that software may pause briefly during replacement, and if the driver cannot stop immediately Windows must be restarted.

<details>
<summary>Steps to remove a PawnIO package missing files from the Windows driver store</summary>

Removing the shared driver package interrupts other software relying on PawnIO, so close those programs first and keep the official installer ready; the commands below require an administrator terminal:

1. In **Device Manager**, open PawnIO Properties, choose **Inf name** under **Details**, and note the `oem<number>.inf` filename.
2. In an administrator PowerShell window, run the command below and verify the entry whose `Driver` matches that Inf name and whose `OriginalFileName` points to `pawnio.inf`:

   ```powershell
   Get-WindowsDriver -Online |
       Where-Object { (Split-Path -Leaf $_.OriginalFileName) -eq 'pawnio.inf' } |
       Format-List Driver, OriginalFileName, Version
   ```

3. After confirming the match, replace `<InfName>` with the verified filename and run (restart Windows first if prompted), then turn **Kernel sensors** back on in Argus:

   ```powershell
   pnputil.exe /delete-driver <InfName> /uninstall
   ```

Do not manually delete files in the driver store, service registry keys, or uninstall registry keys; if the issue persists, keep the command output and latest diagnostic log.

</details>

## Sensor readings

Once enabled, on x64 the CPU, Memory, Motherboard, and supported integrated GPU views on Performance include internal temperatures, power, voltages, per-core readings, and motherboard fan speeds. On ARM64, only CPU/SoC temperature and the ACPI critical trip point from whitelisted Qualcomm thermal zones are added (currently `QCOM0C5A` devices); per-core temperature, voltage, effective clock, and motherboard sensors are not provided, and PawnIO is not installed. See [Kernel sensor readings](../hardware-data.md#kernel-sensor-readings) for sources and [Supported hardware](../hardware-support/supported.md) for models.

## Hints When Readings Are Missing

When a reading provided exclusively by kernel sensors cannot be obtained, Argus displays a status word instead of a bare "—". These readings include CPU temperature, memory temperature, motherboard fans, temperature on select Intel integrated GPUs, and CPU power when Windows provides no energy meter:

- **Off**: The switch is turned off.
- **Unavailable**: The switch is on, but the privileged service is disconnected, the driver is unavailable, the module was rejected, or no valid reading has arrived yet. On ARM64 there is no PawnIO, so this state only reflects a disconnected privileged service or no valid thermal-zone reading yet.
- **Unsupported**: The processor or model is not supported (on ARM64 only whitelisted `QCOM0C5A` devices are currently supported), so no action button is shown. The CPU view on Performance explains why and offers [hardware reporting](../hardware-support.md).

While kernel sensors are reading normally, memory temperature reflects the state of the DIMM temperature sensors. It shows "Unsupported" when no temperature sensor is found or the privileged service is too old, and "—" when a reading has not arrived yet or a read fails temporarily.

Where each hint appears:

- The Taskbar monitor, Desktop monitor, and Detail cards display the status word in place of the value (with a dashed empty bar in the Desktop monitor's List style), while Detail cards explain the reason beneath the three stats and offer **Turn on** (or **Fix** when reading fails).
- **Temperature** on the Performance page's CPU view shows the status word with a hover explanation and jumps to Settings on click. In **Overall utilization** view, a dismissible banner at the bottom of the page also explains what turning it on adds; once dismissed, it stays hidden for the same cause and reappears only if the cause changes (such as from Off to a read failure). **Logical processors** view shows no banner, leaving the height to the per-processor mini-charts.
- In the [monitor editor](../resident-mode.md#monitor-editor) for either monitor, readings that require kernel sensors carry the toggle icon. A note above the device list explains how they appear.
- Unrecorded kernel-sensor lanes on the History page likewise offer **Turn on** or **Fix**.

**Turn on** opens the **Permissions** section in Settings and highlights the **Kernel sensors** card; when the privileged service is disconnected, **Fix** highlights the **Privileged service** card instead. If the privileged service is not installed, the **Kernel sensors** card prompts you to install it first with **Install and enable**; on x64, if the switch is on while the driver is unavailable or a module is rejected, the card displays an explanation alongside **Repair driver** and **How to fix**. ARM64 installs no PawnIO, so recovery prompts point only to the privileged service.

## Hardware probes skipped after a system hang

A few motherboards may hang the whole system while Argus detects motherboard sensors, scans DIMM temperature sensors, or reads chipset temperature. To avoid hanging again after the next sign-in, the privileged service records the probe in progress on disk before running each of these probes for the first time after it starts. If the record cannot be written, the probe is not run this time until the service restarts (memory temperature retries on the next scan), and other readings are unaffected.

If the service is interrupted within 3 minutes after a probe starts without stopping normally, such as a forced restart after a hang, a power loss, or a system crash, the same version of Argus skips that probe from then on. When other monitoring software holds the hardware bus, the probe starts only once it acquires the bus, and the 3 minutes count from then. While skipped, motherboard fans and chipset temperature are no longer shown and memory temperature shows "Unsupported"; other readings are unaffected.

Updating Argus retries skipped probes. To retry immediately, click **Uninstall** on the **Privileged service** card under **Settings → Permissions**, then click **Install and enable**. For the mechanism, see [Hardware probe records](../../architecture/privileged-service/sensors.md#hardware-probe-records).

## Turning off and uninstalling

Turning the switch off stops Argus from requesting kernel readings while built-in Windows collection continues; on x64, the service releases the module after 65 seconds without reads, while ARM64 holds no PawnIO module.

Turning off the switch or uninstalling Argus does not uninstall the shared PawnIO driver. It can be uninstalled separately through Windows Apps settings. When the PawnIO driver is installed on the computer, the installed version's uninstaller completion page notes that the driver was kept and where to uninstall it separately. ARM64 installs no PawnIO.
