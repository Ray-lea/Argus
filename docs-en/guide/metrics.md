# Metrics

This page explains how Argus calculates memory, GPU, NPU, disk, power, and network readings. See [Processes](processes.md) and [Performance](performance.md) for how they appear.

## Process resource percentages

Switching units in the [Resource values](processes.md#resource-values) header menu uses the same samples for processes, app groups, and category totals. Searching, collapsing, or hiding rows keeps the system-wide reference. Sorting uses raw readings.

- **Disk** shows the busiest disk's active time in the header. Process counters supply bytes, without actual busy time per drive and process. Argus distributes the active time by each process's share of all bytes read and written. The read and write columns also divide by this combined total. If the busiest disk is 80% active and one process reads a quarter of all transferred bytes, its read column shows ≈20%. Concurrent drives, random access, and cached writes can skew the estimate.
- **Network** divides a process's combined bits per second by link speed, capped at 100%. Argus chooses the physical adapter with the highest combined throughput, or the busiest virtual one if all are virtual. Receive and send use the corresponding link speed. The combined column uses the higher speed. Process counters lack adapter attribution, so multiple adapters and full-duplex transfers may skew the estimate either way.

Missing disk active time or link speed produces “—” for the percentage. Switch to values to see available rates.

## Memory Metrics

The overview band, the process table header, and individual process rows use different definitions for **Memory**. Hover over the overview band memory value, the process table **Memory** header, or a category header's memory total to view the definition used there:

| Location | Definition |
| --- | --- |
| Overview band memory in use | Total physical memory minus available memory, including both In use and Modified pages |
| Process header memory percentage | System-wide memory in use above as a percentage of total physical memory |
| Process rows, app groups, and category headers | Private working set—physical memory exclusively used by and resident for that process; groups and categories sum this value |

Category headers sum the private working sets of their member processes (for example, **Windows processes** sums the private working sets of processes in that category). System-wide memory usage also includes shared resident pages, kernel and driver allocations, page tables, active system cache, and modified pages.

Full working sets include shared pages, so summing them directly would double-count memory shared across processes.

Standby memory counts toward "Available". To inspect all system memory categories, use the composition bar in **Performance → Memory**; see [Memory](performance.md#memory). For collection sources, see [Hardware data](hardware-data.md).

## GPU Metrics

A process's GPU usage is its utilization on its busiest single engine. App groups and category headers first sum process contributions by full engine identity (adapter, physical GPU, and engine node) and then take the busiest node. Different GPUs and engine nodes are calculated separately, and same-named engines are distinguished by their node.

System memory used by an integrated GPU counts as shared GPU memory; only memory reserved by firmware for the GPU counts as dedicated GPU memory. Shared resources can be attributed to multiple processes; check [Performance](performance.md#gpu) for total physical GPU usage.

Overall GPU utilization is based on Windows engine timing and is never lower than valid per-process engine readings; on NVIDIA GPUs, NVML core utilization supplements compute workloads without overwriting native engine curves. The Performance page displays the active source, and hovering the GPU figure in the overview band also shows its source.

When comparing against other tools, verify the adapter, engine, and sampling window, comparing video, 3D, and compute metrics separately.

## NPU metrics

Each NPU uses the busiest scheduling node. The overview band, status bar, and tray use the highest value across devices. Argus tracks process usage by device and engine. For an app, it sums processes on each engine before choosing the busiest. Missing per-process counters leave a gap. See [NPU column](processes.md#npu-column).

## Disk Read and Write Attribution

Per-process **Disk read** and **Disk write** use the per-process disk byte counters accumulated by Windows, which differ from physical disk activity in several ways:

- Reads served directly from the file cache are not counted.
- Cached writes are counted immediately when the program writes, even though Windows flushes them to disk later, so a process's write rate can briefly exceed the physical disk's actual write speed.
- Windows may report bursts of read bytes within a single sample, allowing heavy readers to spike above the physical disk's peak throughput on individual samples. This is more noticeable at shorter refresh intervals, and the first few samples after startup can be as short as ~0.3 seconds.

Counters are attributed to the process that initiated the I/O:

- When Windows later flushes cached writes to disk, they are not counted again under another process. Temporary files deleted quickly or data repeatedly overwritten in cache can make a program's cumulative writes exceed actual bytes written to disk.
- On cache misses, sequential read-ahead performed by Windows is attributed to the process that initiated the read.
- Data written via memory-mapped files is attributed to the process that calls flush.
- Disk I/O not directly initiated by an application—such as filesystem metadata and journals (NTFS log, MFT, USN change journal)—is attributed to the System process, which is why System's disk write request count can far exceed its own write operations and accumulate hundreds of gigabytes over long uptime with frequent file changes.

Windows Search Indexer (`SearchIndexer.exe`) also accumulates significant reads and writes to its index database whenever indexed folders change frequently. Exclude rapidly changing folders that do not need search indexing in **Indexing Options**.

## Power Usage Estimation

**Power usage** and **Power usage trend** estimate power draw from each process's CPU, GPU, and disk activity. Because Windows does not document its exact formula for these columns, Argus computes its own estimate; weights and thresholds are documented under `power.rs` in [Power usage](../architecture/core/process.md#power-usage).

Estimated levels represent relative consumption rather than measured wattage and may differ from Windows Task Manager.

## Per-process network traffic

The **Network**, **Network receive**, and **Network send** columns count TCP and UDP traffic with other devices. They exclude local loopback, as do Windows Task Manager's Network column and [Performance network adapters](performance.md#network). History and monitor rankings use the same scope.

Loopback is communication between programs on the same computer that bypasses the network adapter. It includes both kinds of traffic below.

- Connections to `127.0.0.0/8` or `::1`, such as a browser using a local proxy or a client connecting to a local development server.
- Communication using the computer's own IP address.

The **Loopback** column, Network tooltip, and details pane show this traffic separately. Both sender and receiver count the same data, so the column total is about twice the transferred amount.

With a local proxy, browser traffic appears under **Loopback** and traffic to the external server appears under **Network** for the proxy process.

Process totals can differ slightly from Performance. Process counters count payload bytes. Network adapters include protocol headers, other overhead, and traffic without an assigned process.

Traffic between two different IP addresses on the same computer still appears under **Network**. If the privileged service is still at 0.9.2 or earlier after an upgrade, Argus can display only the per-process network readings it collects directly. Click **Update service** under **Settings → Permissions → Privileged service** to restore readings from the service. History written by 0.9.2 and earlier still includes loopback.

## Network Rate Units

Network rates default to bytes per second (KB/s, MB/s) to match disk speeds, and can be switched to bits per second (Kbps, Mbps) in **Settings → Data and history** to match adapter link speeds and ISP plans. The overview band, process table, Details pane, and History page follow this setting, while the Network view on the Performance page always displays both.
