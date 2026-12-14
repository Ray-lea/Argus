# Metrics

This page explains how key readings are calculated: Memory, GPU, per-process disk reads and writes, power usage estimation, and network rate units. For how these appear in the interface, see [Processes](processes.md) and [Performance](performance.md).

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

## Network Rate Units

Network rates default to bytes per second (KB/s, MB/s) to match disk speeds, and can be switched to bits per second (Kbps, Mbps) in **Settings → Data and history** to match adapter link speeds and ISP plans. The overview band, process table, Details pane, and History page follow this setting, while the Network view on the Performance page always displays both.
