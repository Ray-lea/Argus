# Performance

The Performance page displays live readings, curves, and specifications per device for CPU, Memory, Disks, Network adapters, GPUs, NPU, and Battery. This page explains device list controls, responsive layout, individual device views, memory, disk, and GPU details, and chart scales.

<picture>
<source media="(prefers-color-scheme: dark)" srcset="../../docs/images/guide/performance-en-dark.png">
<img src="../../docs/images/guide/performance-en-light.png" alt="Performance page: the device list on the left lists CPU, Memory, two disks, two network adapters, GPU, and Battery; the CPU view on the right shows 60-second utilization and kernel time curves, followed by utilization, speed, power readings, and processor specifications">
</picture>

## Device List

The device list includes CPU, memory, disks, network adapters, GPUs, NPUs, and battery. Hardware NPUs recognized by Windows show usage and a chart. By default, a second line identifies each device by model, or by capacity and type for memory. Long titles and device names wrap and increase the row height.

Drag the divider on the right to resize the list. Double-click to return smoothly to the default width. Drag again during the transition to resume from the current width. Turning off interface animations makes the reset immediate.

Hover over CPU, Memory, a disk, a network adapter, or a GPU to see up to five applications using that resource. The list updates with each sample. If space is tight, the card keeps the names and usage bars and hides the numbers. Click an application to select its busiest process on the **Processes** page.

The GPU list covers only the GPU under the pointer. Application disk and network rates are totals across all disks or all network adapters. If per-process counters are unavailable, the card explains why the list is empty.

### Hiding Devices

Right-click any item in the device list to hide it—for example, a rarely used removable drive or virtual network adapter—and the remaining items shift up. In the context menu, **Shown devices** toggles individual devices, **Shown device names** hides or restores individual device names, and **Restore default view** restores all devices and their names.

Hidden devices are remembered by model, capacity, connection name, and similar attributes, staying hidden after unplugging/replugging or restarting. At least one device remains visible; hiding the currently selected device selects the next item. Jumping to a hidden device from the overview band or Details pane unhides it.

### Reordering Devices

Drag any item up or down in the device list to reorder it: the item lifts under the pointer while other items make room, then slides into place on release.

The context menu's **Disk order** submenu offers three options:

- **By disk number** (default): Matches Windows Disk Management disk numbers.
- **By drive letter**: Sorts disks by their first drive letter, placing disks without drive letters last.
- **Custom (drag to arrange)**: Selected automatically when dragging changes the disk order; dragging only other devices keeps the previous disk order setting.

**Restore default order** resets all devices to their original order. Order is saved per device identity: temporarily disconnected devices return to their previous spot when reconnected, and newly connected devices appear after their neighbor in the saved order.

> [!NOTE]
> Devices with identical identifying attributes (such as two disks of the exact same model and capacity) are distinguished by enumeration order. If one is unplugged or disk numbers change, hidden state and order may swap between them.

## View Layout

Charts scale with the window to fill space outside live metrics, compressing vertically in short windows so live metrics remain visible.

When available width is narrow, the device list and divider collapse so the chart card spans the full page width. The toolbar keeps CPU and Memory icons for quick switching, while other devices are accessed from a selector menu that preserves saved device order, visibility toggles, and disk sorting.

In short windows, the device selector menu caps its height with a scrollbar; in narrow windows, it caps its width and truncates long device names. Browse all devices with the mouse wheel, scrollbar, or arrow keys.

Live metrics and specifications sit side by side in wide windows. In narrower windows (including the default size), specifications move below live metrics in two columns, while live metrics arrange into the column count that uses the fewest rows.

## CPU

The CPU view shows the utilization curve along with clock speed, temperature, and power. Right-click the CPU chart to switch between **Overall utilization** and **Logical processors**. Both views overlay kernel time beneath the utilization curve; toggle **Show kernel times** from the same menu. Selected view, core filter, and kernel time setting persist across restarts.

### Logical Processors View

The Logical processors view shows a mini-chart for each logical processor, preferring an even grid with no empty slots and leaving gaps only when the processor count cannot fill a clean grid at the current window size. Mini-charts keep proportions close to Windows Task Manager.

Each mini-chart normally shows the logical processor number, frequency, and usage. As space narrows, the frequency disappears first, then the entire row. Right-click a chart and clear **Show per-core metrics** to hide this row across restarts. Select it again to restore automatic layout.

Hover over a mini-chart for hidden metrics. Short windows prioritize the charts and place live readings and specifications below them in a scrollable area.

On hybrid processors, performance cores, efficiency cores, and low-power efficiency cores use distinct colors labeled P, E, and LP. In Logical processors view, the context menu also lets you choose **All cores** or filter to a single core class such as **P-cores only**.

### Overview and Details

**Overview** and **Details** next to the CPU heading switch between two subpages (preserved across restarts):

- **Overview**: Charts, live metrics, and specifications.
- **Details**: Cards for processor information (including instruction sets), temperature and power curves, internal sensors, per-core readings, motherboard sensors, package limits, and idle states, with summary text in each card header.

Temperature and power charts stack when space is limited. A single chart fills its card. **Internal sensors** allocates columns by the number of readings per group and the available width. Temporarily missing readings show “—” in place.

For wide **Per-core readings**, **Package limit status**, or **Per-core idle states** tables, drag the lower scrollbar, swipe sideways on the touchpad, or hold Shift and scroll the wheel. Scrolling without Shift moves vertically through Details.

## Memory

Click **Details** next to the Memory heading to compare capacity, configured speed, rated speed, ranks, data and total bit width, and configured voltage per slot. Installed modules are shown by default; click **All** to include empty slots reported by firmware. In narrow windows, slots arrange into sequential groups.

**Overview** prefers configured speed, showing a range when modules run at different speeds and falling back to rated speed when no configured value is reported. Readings come from firmware; see [Memory module parameters](hardware-data.md#memory-module-parameters).

When **Settings → Permissions → Kernel sensors** is turned on, Memory details adds **Live memory timings** and **Memory temperatures** on supported hardware. Sampling continues every 2 seconds or more even after switching pages. Channels sharing identical timings are merged, and temperatures are listed by sensor address. If Argus reports that the privileged service does not support memory sensors, click **Update service** under **Settings → Permissions → Privileged service**.

### Memory composition

The Memory view's composition bar breaks physical memory into "In use", "Modified", "Standby", and "Free". Modified pages must be written to disk before reuse; Standby memory holds cached data and code not actively in use; Free memory is ready for immediate allocation. "Cached" equals Standby plus Modified, and "Available" equals Standby plus Free.

Boundaries between segments follow [Chart animations](settings/animation.md#chart-animations). Turning those animations off makes proportions update immediately. The legend and readings below the bar always update with each sample.

Explanations appear only when hovering over the color swatches below the bar, using fixed text independent of live numbers so swatch positions stay steady while hovering. When composition data is unavailable, "—" is shown.

Compressed memory is part of In use memory—specifically the physical memory held by the Memory Compression process. The bar shows it with diagonal stripes at the end of "In use", the legend adds "Compressed", and "In use (Compressed)" shows its value in parentheses; hover to see the estimated uncompressed data stored and memory saved.

When the system does not report compressed storage, the bar and legend omit it and the label reads "In use". For the difference between summed process memory and system-wide usage, see [Memory metrics](metrics.md#memory-metrics).

### Committed memory and page files

Under “Committed”, “Page file” shows the total in use and allocated across all page files. In use covers data paged out of physical memory. Allocated is the current file size and matches “Currently allocated” in the Windows Virtual Memory dialog. Both are zero without page files. Missing readings show “—”.

The commit limit combines physical memory and all page files. As committed memory approaches the limit, Windows can grow page files up to the configured maximum and shrink them later. At the limit, if files cannot grow further, applications cannot obtain more committed memory.

Hover over “Committed” to see physical memory and page file contributions, remaining commit capacity, peak commit since boot, and page file usage, allocation, and peak usage. With multiple page files, peak usage is the sum of each file's peak.

## Disk Details

**Overview** and **Details** next to a disk's heading switch between two subpages (preserved across restarts). The Details page shows health status, device information, and SMART attributes.

When the device model is Romex RAMDISK and Windows reports no media type, the disk list and **Overview** show the type as “RAM disk”.

### Reading Disk Information

The Details page reads disk information once each time it is opened. Click **Read again** to refresh manually; temperature updates live while other values remain as of the last read.

If Argus does not exit normally during a read or within 2 minutes after a read returns (such as a system crash, power loss, or forced termination), automatic reading pauses on subsequent launches and the Details page displays "Automatic reading paused" with the reason. Click **Read anyway** or **Read again** to query normally; if Windows crashed during the previous read, retrying could trigger another crash. Automatic reading resumes once Argus runs normally for 2 minutes after a read returns; exiting earlier keeps it paused on the next launch.

### Health Status

The Health card displays overall status, remaining life, temperature, and available spare space, followed by total bytes read, total bytes written, power-on hours, power cycles, unsafe shutdowns, and media errors.

Additional readings appear for certain drives:

- **Supported SATA SSDs**: Model-specific life remaining, host reads/writes, power-on stats, unexpected power losses, and uncorrectable errors; models reporting spare percentage also display spare percentage and threshold.
- **SATA/ATA HDDs**: Available power-on, start/stop, load cycle, reallocated / pending / offline uncorrectable sector counts, and interface CRC counts; supported models also list total reads and writes.

The NVMe temperature bar scales to the drive's reported critical temperature with a tick mark at the warning temperature; the spare space bar marks its threshold with a tick.

### Device Information

The Device information card lists model, firmware version, serial number, capacity, volumes, interface, PCIe / SATA / PATA UDMA transfer mode, NVMe or ATA standard version, sector size, and supported features. When current link speed differs from the drive's maximum supported link, both are shown; supported features include SMART, TRIM, write cache, and NCQ as reported by the drive. USB drives also list **USB link**, showing the speed and USB 3.2 mode negotiated with the hub port; when a USB 3 drive connects at a lower speed than it supports, Argus lists its maximum speed and suggests trying another port or cable.

NVMe drives connected over Thunderbolt or USB4 also list **External link**, noting that the transfer mode reflects the PCIe link inside the enclosure.

Serial numbers are hidden by default; click **Show** to reveal them. Argus prefers vendor NVMe/ATA serial numbers and falls back to SCSI unit serial numbers and generic Windows storage descriptors. Spindle RPM is shown as reported by ATA drives.

### SMART Attributes

The SMART attributes card adapts to the drive type:

- **NVMe**: Groups health log fields into Health, Usage, and Temperature; read/write units convert at 512,000 bytes per unit, raw temperatures are in Kelvin, and unreported sensors are omitted.
- **ATA/SATA and SAT-capable bridges**: Attribute ID, name, current value, worst value, threshold, and raw value. The 6 raw bytes combine into one integer, and recognized SSD models use model-specific attribute names.
- **SCSI/SAS**: Drive-reported health status, temperature, and read/write error statistics.

Abnormal values highlight in red. **Decimal** / **Hex** in the top-right corner switches raw value formatting (Decimal by default) across all disks and persists across restarts. Attribute tables arrange automatically into columns according to window width.

### Health Status Criteria

Health status is determined as follows:

| Status | Conditions |
| --- | --- |
| Bad | Critical warning flags for spare below threshold, degraded reliability, read-only media, volatile memory backup failure, or persistent memory region read-only; or available spare below threshold |
| Caution | Critical warning flags for temperature threshold exceeded or undefined warning bits, media and data integrity errors present, remaining life ≤ 10%, or HDD reallocated / pending / offline uncorrectable sectors present |
| Good | None of the above |

NVMe remaining life is `100 − Percentage Used`; Percentage Used is the vendor's endurance estimate and may exceed 100%. Critical warnings and remaining life are evaluated independently. Missing thresholds and readings show "—".

USB bridges often omit SMART status prediction. When device failure prediction is unavailable, Argus evaluates attributes against thresholds: any pre-fail attribute at or below threshold yields "Bad", otherwise the table above applies; if thresholds are also unavailable, status shows "Unknown". Reading preserves the drive's SMART enabled state.

Extended data for ATA/SATA, USB-SAT, NVMe drives in USB enclosures, and SCSI/SAS is read through the running privileged service, which can be installed, started, or updated in **Settings → Permissions**. When read over a USB bridge, the SMART card lists **NVMe health log (via USB bridge)** as its source. Coverage of proprietary vendor RAID channels is tracked in the [Roadmap](../roadmap.md).

## Network

Wi-Fi adapters display **Receive link speed** and **Send link speed** separately, reflecting the rates negotiated with the access point as signal strength changes. Other adapters display a single **Link speed** when both directions match, and split them when they differ.

Each network adapter's IPv4 addresses, IPv6 addresses, and physical (MAC) address have a copy button on the right. When more than 3 IPv4 or IPv6 addresses exist, click **Show all** to view the rest. For rate units, see [Network rate units](metrics.md#network-rate-units).

## GPU

Click **Details** next to the GPU heading to view sensors, power curves, and PCIe link status for the selected GPU. While the GPU is active, these readings update alongside regular sampling and continue collecting after switching pages. Available fields depend on the driver; see [GPU readings](hardware-data.md#gpu-readings). **Overview** keeps the engine and GPU memory curves. Memory and GPU each remember their last viewed subpage independently.

The Details page pairs related measurement points for comparison—for example, GPU temperature alongside hotspot temperature, and core clock alongside effective clock when reported by the driver.

GPU engine charts default to **Smart**: only engines active within the chart time range are shown, and an engine collapses only after staying idle for a full time range. You can switch to a fixed chart count and pick which engine each mini-chart displays; selections are saved per GPU model.

Temperature, clocks, voltage, and power (watts) appear according to driver support. For GPU calculation details, see [GPU metrics](metrics.md#gpu-metrics).

### Engine Chart Layouts

Three layouts are available for engine mini-charts, all filling available space with no gaps:

- **Grid**: When the engine count does not form an even grid, the first engine spans an extra cell.
- **Focus**: Enlarges the first engine and places the rest beside it or in an L shape around it.
- **List**: Places each engine on its own row.

All mini-charts except the enlarged first engine share a size. Drag the divider between the engine charts and GPU memory charts to adjust their height ratio. Double-click to restore the default ratio smoothly.

### Power State

When Windows powers down an idle GPU, **Power state** displays "Sleeping", leaving temperature, fan speed, clocks, voltage, and power blank so querying does not wake the GPU; the row disappears once the GPU resumes work. For details, see [Low-power GPUs](hardware-data.md#low-power-gpus).

## Graph Click and Process Attribution

On the CPU, Memory, Disk, Network, GPU, and NPU views, a panel beneath the chart lists the top processes using that device. GPU views attribute usage separately for engine charts and dedicated memory charts; the Battery view omits this panel.

Use the following controls to inspect past samples and manage processes:

- **Pin a sample**: Click or drag horizontally along the curve to pin any sample within the last 60 seconds.
- **Step between samples**: Press the Left or Right arrow key while not typing to move sample by sample. Escape first clears a nonempty filter, or is consumed by an empty focused filter, while keeping the sample pinned; pressing Escape again returns to live updates, and **Back to live** unpins directly.
- **Filter and density**: Filter rows by process name or PID. Toggle **Compact** or **Detailed** layout; the choice persists across restarts.
- **Process actions**: Click **Inspect** to jump to the row on the **Processes** page. Click **Suspend** (**Resume**) or **Stop** to open the standard confirmation dialog; actions are disabled for exited or protected processes.

Processes that exit after a sample remain listed as "Exited" with action buttons disabled. When no process matches the filter or recorded usage at that sample, the panel displays an explanation.

Per-application disk rates, network rates, and dedicated GPU memory are totaled across all adapters of that type, while GPU engine and NPU attribution apply to the selected adapter.

## Curves and Scales

Disk and network curves select preset scale tiers based on peak values, starting at 100 KB/s and 100 Kbps respectively (100 KB/s when using byte units); see [Rate scales](../design/charts.md#rate-scales) for all tiers. Other dynamic scales such as power round to clean integers or tens.

When the upper scale limit changes, curves transition smoothly and the limit label fades in according to **Chart animations**, or switches immediately when chart animations are off.
