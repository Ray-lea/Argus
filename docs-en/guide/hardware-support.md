# Hardware support

When readings are missing for a processor, motherboard, memory controller, SSD, or USB enclosure, a hardware report can help add support. Check [Supported hardware](hardware-support/supported.md) for current coverage.

## Unsupported hardware notices

When Argus cannot interpret a device, its view on Performance lists the missing readings and offers **Submit hardware data**. **About → Hardware support** lists the corresponding hardware codes.

Detection depends on the device.

- Processors, motherboards, and memory are checked after [kernel sensors](settings/kernel-sensors.md) are enabled.
- Disks and USB enclosures are checked when opening [disk details](performance.md#disk-details). The privileged service must read SMART data. Argus does not query a disk solely to check for support.

A hardware code identifies a type of hardware. Devices of the same model share the same code.

| Condition | Missing readings | Example code |
| --- | --- | --- |
| Unknown AMD extended sensor (SMU table) version | Power limits, supply rails, memory clocks | `amd-smu:004C0007` |
| Known SMU version verified only on other models | Power limits, supply rails, memory clocks | `amd-smu:00540104:19-74` |
| Unknown motherboard sensor chip | Motherboard fan speeds | `superio:8689` |
| Unsupported processor vendor, family, or socket count | Temperature, voltage, and related readings | `cpu:GenuineIntel:06-3F:2S` |
| Unsupported memory controller or memory type | Live timings | `memory:GenuineIntel:06-55:DDR4` |
| Unknown SATA SSD model | Remaining life, total reads and writes, power-on time | `disk:Contoso-S500-1TB` |
| Unknown USB bridge with no response to standard queries | Drive health | `usb-bridge:152D:0580` |

For Hygon processors, Argus explains the limitation and omits **Submit hardware data**. The required PawnIO module currently supports AMD processors only. Support in PawnIO is needed first.

Laptop fans use embedded controllers, so Argus skips motherboard sensor chip notices on laptops. See [Features outside the roadmap](../not-planned.md) for other exclusions.

## Submit hardware data

Update Argus and the privileged service first. A newer release may already support the hardware. The report dialog flags a version mismatch or an available update.

1. Click **Submit hardware data** on Performance for just the selected device, or **View** under **About → Hardware support** for all unsupported devices.
2. For unsupported extended CPU sensors, take two samples.
   1. Keep the processor idle until the first sample finishes. Argus tries to read three raw frames in about two seconds.
   2. Keep the processor under high load and click **Sample again**. Allow at least 10 seconds between samples. The report keeps the first and most recent successful sets for comparison.
3. Click **Copy report**.
4. Click **Open the GitHub form** and paste the text in **Hardware support report**.

The dialog lists the number of raw samples and frames per sample. A failed retry leaves successful samples intact. **Clear samples** removes the data from the report and leaves the clipboard untouched. If the report changes after copying, check the preview and copy again before opening the form.

The form includes a title and hardware code. If an issue already exists for that code, reply there with the report. Disconnecting or replacing a disk clears its details. To include the new disk, open its details first.

Screenshots from other tools can help verify the data. Hide serial numbers before sharing.

- For CPUs and motherboards, include idle and high-load readings from a tool such as HWiNFO.
- For memory, show current timings in CPU-Z or ZenTimings.
- For SSDs and USB enclosures, use the vendor's utility or CrystalDiskInfo. Include remaining life and total reads and writes for SSDs to help identify SMART units.

## Report contents

The dialog shows the entire report. Argus never uploads it automatically. The form URL includes only the title and hardware codes.

- Argus, privileged service, and Windows versions.
- CPU name, family, model, stepping, microcode, core count, and processor count.
- Motherboard vendor and model, BIOS version, and memory type and speed.
- Codes and reasons for unsupported hardware.
- For unsupported disks, model, firmware version, capacity, bus, and query results. SSD reports include SMART attributes such as power-on time and total reads and writes. USB reports include vendor ID, product ID, and revision.
- For unsupported AMD extended sensors, raw samples for that version alongside nearby readings of package power, temperature, per-core power, and frequency. The report includes time differences between readings and samples and the package power measurement interval.
- Estimates based on public documentation carry the label `unverified` for maintainers.

Reports exclude serial numbers, motherboard UUIDs, MAC and IP addresses, computer and account names, file paths, drive letters, volume labels, process information, and supported disks.

## Other hardware

Missing readings for the following devices usually have other causes, so they do not trigger unsupported hardware notices.

- GPU drivers supply the available readings. Missing fields show “—”.
- NVMe disks use a standard interface. The driver or firmware may reject requests.
- For disks managed by vendor drivers such as Intel RST/VMD or Samsung NVMe, Argus skips some queries. Disk details show the driver and the reason. See [Disk temperature](hardware-data.md#disk-temperature).
- Mechanical drives, USB flash drives, and card readers also have no notice.

If another tool shows the missing value, use the **Hardware support** issue form on GitHub. Paste [diagnostic info](README.md#diagnostic-info) from **About** and include the full model, firmware version, and missing readings.

Use **Incorrect reading** for values that appear but are wrong.
