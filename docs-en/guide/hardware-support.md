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
2. If the report lists several items, choose the **Primary issue**. The hardware code in the title and form follows this choice, and the preview still lists the other items.
3. If AMD extended sensors need samples, keep the processor idle first. Argus tries to read three raw frames in about two seconds. Wait at least 10 seconds, keep the processor under high load, and then click **Sample again**.
4. Check the preview and click **Copy and open form**. On GitHub, paste the full report once in **Hardware support report**. You can also use **Copy report** and **Open the GitHub form** separately.

The dialog lists the number of sample sets, the total number of frames and the number of frames usable for power comparison. The report keeps the first and most recent successful samples, and a failed retry leaves them intact. **Clear samples** removes the raw data from the report. The clipboard keeps its content. If the report changes after copying, check the preview and copy it again.

If the table size is unknown, submit the report as it is. Sampling again adds no data. If the bus is busy, pause other monitoring tools, wait 10 seconds and try again. If the driver is unavailable, click **Repair driver** in **Settings → Permissions**.

The form includes a title and hardware code. If an issue already exists for that code, reply there with the report. Disconnecting or replacing a disk clears its details. To include the new disk, open its details first.

Crop comparison screenshots to the relevant readings, and hide serial numbers, device names and paths. Give the name and version of the tool and the load at that time.

- For CPUs and motherboards, use idle and high-load readings from a tool such as HWiNFO.
- For brand-name computers, add the computer model and case size. If an embedded controller manages the fans, give the fan names and speeds shown by the manufacturer's tool. There is no need to read registers.
- For memory timings, compare with CPU-Z or ZenTimings. On X99, the existing module cannot reach the timing registers of Xeon E5 v3, so sampling again adds no data.
- For SSDs and USB enclosures, use the vendor's utility or CrystalDiskInfo. Read the remaining life, total host reads and total host writes at the same time, and keep the units.

## Report incorrect readings

If a device already has readings and one of them is wrong or missing, click **Report incorrect readings** under **About → Hardware support**. For disks with decoded ATA health data, you can also report from the Details page. Disk data comes from the Details page that is already open. To check newer values, refresh the details first.

1. Choose the **Reading**. The report uses the readings from the moment the window opened, and choosing another reading uses the same data. To update the readings, close the window and open it again.
2. Check the device, value, unit and source. Host totals that the firmware is confirmed to omit are marked “Not provided by device”. Other missing values show “—”.
3. Click **Copy and open form** and paste the report in **Incorrect value** on the **Incorrect reading** form. Add a reference value from the same moment, diagnostic information and logs. Crop screenshots to the readings and hide serial numbers.

## Report contents

The dialog shows the entire report. Argus never uploads it automatically. The form URL includes only the title and hardware codes.

Both kinds of reports include versions and a hardware summary.

- Argus, privileged service, and Windows versions.
- CPU name, family, model, stepping, microcode, core count, and processor count.
- Motherboard vendor and model, BIOS version, and memory type and speed.

Hardware support requests also include the following data.

- The primary issue, and codes and reasons for unsupported hardware.
- For unsupported disks, model, firmware version, capacity, logical sector size, bus, and query results. SSD reports include SMART attributes such as power-on time and total reads and writes. USB reports include vendor ID, product ID, and revision.
- For unsupported AMD extended sensors, raw samples, read status and relative times, with package power, temperature, per-core power, and frequency from the same period. The report also lists core and CCD numbers, confirmed SMU slots, time differences, measurement intervals and the reasons for skipped comparisons.
- Estimates based on public documentation carry the label `unverified` for maintainers.

A report about an incorrect reading includes only the selected reading of the chosen device, with its unit, source and state. When Windows supplies the clock of a core, the report lists the source of that clock and the state of the kernel sensors separately. Depending on the device, it also gives the firmware, SMU table version, channel, memory temperature sensor address, SMART attribute ID or disk query time. It omits raw tables and the details of other disks.

Reports exclude serial numbers, motherboard UUIDs, MAC and IP addresses, computer and account names, file paths, drive letters, volume labels and process information.

## Other hardware

Missing readings for the following devices usually have other causes, so they do not trigger unsupported hardware notices.

- GPU drivers supply the available readings. Missing fields show “—”.
- NVMe disks use a standard interface. The driver or firmware may reject requests.
- For disks managed by vendor drivers such as Intel RST/VMD or Samsung NVMe, Argus skips some queries. Disk details show the driver and the reason. See [Disk temperature](hardware-data.md#disk-temperature).
- Mechanical drives, USB flash drives, and card readers also have no notice.

If another tool shows the missing value, use the **Hardware support** issue form on GitHub. Paste [diagnostic info](README.md#diagnostic-info) from **About** and include the full model, firmware version, and missing readings.

If an existing reading is wrong or missing, [report the incorrect reading](#report-incorrect-readings).
