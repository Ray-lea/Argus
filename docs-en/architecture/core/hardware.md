# Hardware collection

`hardware/` reads device data for the **Performance** page. This page explains the responsibilities of each module, along with collection methods and query restrictions for CPU, sensors, disks, GPUs, and NPUs.

For user-facing documentation of data sources and limits, see [Hardware data sources and limits](../../guide/hardware-data.md). The table below lists each module's responsibility; details are in the linked sections.

| Module | Responsibility | See |
| --- | --- | --- |
| `mod.rs` | Assembles `Hardware` device readings using `BusyGpuSet`, and merges single-socket Intel integrated GPU power and sensors during sealing | [Kernel sensors](#kernel-sensors) |
| `cpu.rs` | Model, topology, caches, and virtualization | [CPU topology and virtualization](#cpu-topology-and-virtualization) |
| `clock.rs` | Reads raw CPU frequency counters via Windows PCW | [CPU frequency](#cpu-frequency) |
| `sensors.rs` | Merges CPU frequencies and collects idle-state residency and power via PDH | [CPU frequency](#cpu-frequency), [Temperature and power](#temperature-and-power) |
| `kernel_sensors.rs` | Fixed CPU sensor snapshot shared with the privileged service | [Kernel sensors](#kernel-sensors) |
| `battery.rs` | Reads charge level, charge/discharge power, voltage, design and full-charge capacity, and cycle count via battery class driver IOCTLs; standard users can open battery devices read-only | None |
| `memory.rs` | Parses SMBIOS (Type 17) memory modules: speed, slots, form factor, DDR generation | None |
| `disk.rs` | Disk model, capacity, media type, volumes, temperature, and performance counters | [Disk counters and temperature](#disk-counters-and-temperature) |
| `disk/controller.rs` | Reads the driver service name of a disk's parent device from the PnP device tree | [Storage driver restrictions](#storage-driver-restrictions) |
| `disk/discovery.rs` | Enumerates existing disk interfaces via SetupDi, returning interface paths and driver service names by physical disk number | [Disk counters and temperature](#disk-counters-and-temperature) |
| `disk/access.rs` | Registers PnP removal notifications for cached disk handles | [Device removal](#device-removal) |
| `disk/volumes.rs` | Reads volume-level counters when physical performance counters are unsupported | [Volume-level counters](#volume-level-counters) |
| `disk_details.rs`, `disk_details/` | One-shot read-only disk details query | [Disk details API](disk-details.md) |
| `net.rs` | Network adapters: throughput from `GetIfTable2`, addresses from `GetAdaptersAddresses` | None |
| `gpu.rs` | Queries GPU node timings, memory, and performance data via D3DKMT | [GPUs](#gpus) |
| `gpu/metadata.rs` | Reads driver version, INF driver date, location flags, and DirectX capabilities at enumeration time | [GPUs](#gpus) |
| `gpu/power.rs` | Decides whether each sample may query the GPU driver | [GPU power states](#gpu-power-states) |
| `vendor_gpu.rs` | Worker thread and cache for vendor libraries: AMD ADL2 and Intel IGCL power domains and device telemetry, querying only adapters designated by the sampling thread | [GPU vendor libraries](#gpu-vendor-libraries) |
| `vendor_gpu/adl.rs` | Read-only AMD ADL2 interface: PMLog on newer Radeon drivers, Overdrive 5/6 on older drivers | [GPU vendor libraries](#gpu-vendor-libraries) |
| `vendor_gpu/igcl.rs`, `vendor_gpu/igcl/telemetry.rs` | Read-only Intel IGCL telemetry and power-domain interface | [GPU vendor libraries](#gpu-vendor-libraries) |
| `nvml.rs` | NVIDIA board power, power limit, and optional GPU core utilization | [GPU vendor libraries](#gpu-vendor-libraries) |
| `npu.rs` | Enumerates hardware NPU adapters and computes busiest-node utilization | [NPU](#npu) |
| `query.rs` | Backoff for optional driver queries: skips retries for 5 seconds after failure, then retries | [GPUs](#gpus) |
| `registry.rs` | Reads string values under `HKLM` for CPU model, vendor ID, and JIT debugger registration | None |
| `startup_probe.rs` | Development probe: runs Windows GPU queries without vendor libraries, or loads and reads NVML alone | [Startup diagnostics](../../development/README.md#startup-diagnostics) |

## CPU topology and virtualization

`cpu.rs` reads processor model, topology, caches, and virtualization status. Topology records which physical core each logical processor belongs to, and whether that core is a P-core, E-core, or LP E-core.

Core types come first from `EfficiencyClass` in `GetLogicalProcessorInformationEx`. If Windows reports only a single class on an Intel processor with the Hybrid flag set, the collector falls back to CPUID. During topology enumeration, a dedicated thread pins itself to each physical core by processor group and reads `CPUID.1A.0:EAX[31:24]`.

A value of `0x40` indicates a P-core and `0x20` indicates an E-core. This result is adopted only when every physical core's type is identified, and logical processors on the same core share its type. See the [Intel Hybrid Architecture Developer Guide](https://www.intel.com/content/www/us/en/developer/articles/guide/12th-gen-intel-core-processor-gamedev-guide.html).

On Intel processors, E-cores and low-power E-cores (LP E-cores) can share the same efficiency class. Using the L3 cache topology reported by Windows, when P-cores have an L3 cache, Intel E-cores outside L3 cache coverage are marked as LP E-cores. This follows Intel's guidance for Meteor Lake; compact cores from other vendors are shown as E-cores. See [Intel's note on detecting LP E-cores](https://community.intel.com/t/detecting-lp-e-cores-on-meteor-lake-in-software/121766).

CPU virtualization status prefers Windows availability flags. When Hyper-V or VBS claims virtualization extensions, the `CreatePartitions` privilege on the `Hv#1` interface identifies the host; regular VM guests continue to be evaluated by their available virtualization extensions. See [Hyper-V partition privilege mask](https://learn.microsoft.com/en-us/virtualization/hyper-v-on-windows/tlfs/datatypes/hv_partition_privilege_mask).

## CPU frequency

`clock.rs` reads raw overall and per-logical-processor frequency counters via Windows PCW with standard permissions. It pairs consecutive samples by instance and handles 32-bit base wraparound and instance replacement. `sensors.rs` merges these frequency readings, keeping PCW and PDH queries independent. When kernel sensors are enabled, physical core clocks can fill in their corresponding threads.

On Windows 10 22H2, `Processor Information` exposes counters 33 and 34, whose English name catalog omits `Actual Frequency`. Task Manager on that version queries PCW by counter ID and computes MHz from `Δ33 / Δ34` across two samples. Argus uses the same source and formula, preferring `_Total` for the overall reading.

The two numbers in a logical processor instance name are the NUMA node index and the within-node index, mapped to core topology via cached node affinity masks. See [Windows PCW](https://learn.microsoft.com/en-us/windows-hardware/drivers/devtest/kernel-mode-performance-monitoring) and [Windows NUMA topology API](https://learn.microsoft.com/en-us/windows/win32/api/sysinfoapi/nf-sysinfoapi-getlogicalprocessorinformationex).

If opening the PCW query fails, named PDH readings can be used directly. Missing items can also be derived from each logical processor's nominal frequency and `% Processor Performance`:

- Nominal MHz comes from `PowerInternalProcessorBrandedFrequency` or `PROCESSOR_POWER_INFORMATION.MaxMhz`. Single-socket homogeneous systems can also use the CPU base speed.
- Sampling passes `PDH_FMT_NOCAP100` to preserve turbo ratios.
- When all conversion bases match, the system-wide total percentage can be used; when bases differ, complete per-logical-processor MHz readings are averaged.

CPU base speed reads `MaxMhz` across active processor groups via `NtPowerInformation` and takes the maximum valid value. When power information yields no valid reading, the collector falls back to `CPUID.16H`. Mobile and hybrid processors often report a reference frequency rather than the rated base frequency in `CPUID.16H`.

For structure definitions, see [phnt performance domain query structures](https://github.com/winsiderss/systeminformer/blob/952a0e7a4efb45b5e1acc4c733916684a7803406/phnt/include/ntpoapi.h#L3052-L3085) and [Windows PROCESSOR_POWER_INFORMATION](https://learn.microsoft.com/en-us/windows/win32/power/processor-power-information-str).

## Temperature and power

`sensors.rs` collects idle-state residency and power via PDH and does not query `\Thermal Zone Information(*)`. Some laptop firmware leaves low reference thresholds (such as `_PSV = 323K`, `_CRT = 363K`) in ACPI thermal zones that are not polled by default; user-mode reads trigger `_TMP` evaluation and wake the kernel passive throttling loop until reboot. CPU temperature is provided exclusively by [Kernel sensors](#kernel-sensors). Power sums valid readings across multiple packages per domain, keeping valid zeros and filtering missing, negative, and non-finite values.

Energy-meter PDH queries run on a background thread, waiting at most 50 ms per sample and leaving late readings for the next sample. While the provider is slow, the UI keeps the last reading for up to 10 seconds from when it was obtained. History assigns readings to the 5-second frame in which the request was issued and accepts only readings delivered for the first time in that frame. CPU power and meter-reported integrated GPU power that arrive in a later frame or are merely repeated are recorded as missing in history; power filled in by kernel sensors is recorded normally.

Core power source selection follows these rules:

- When RAPL package or core meters exist, use RAPL only.
- On ARM64 when neither exists, follow Microsoft's EMI meter naming convention: use the `CPU` meter as core power, or sum `CPU_*` meters if no `CPU` meter exists.
- On x64, do not apply that fallback: when Windows RAPL meters are absent, RAPL MSRs from kernel sensors fill in, and the two sources are not mixed.

Each process logs a single `sensor sources` line on its second PDH read, listing the names and raw values of all energy meters; if no meters were present then and some appear later, another line is logged when they appear.

Energy-meter querying stops permanently if it encounters an unimplemented interface or an invalid fixed counter path. If opening the query temporarily fails, counters are not yet registered, collection fails, the instance list cannot be read, or no meter instances exist besides `_Total`, power is omitted for that sample. The next attempt backs off by 1 second, doubling on consecutive failures up to 60 seconds, without calling PDH while waiting. Once meter instances appear—including instances whose readings are not yet valid—per-sample polling resumes.

## Kernel sensors

`kernel_sensors.rs` defines the fixed CPU sensor snapshot shared with the privileged service, populated asynchronously by the host when enabled. The snapshot contains:

- Enum-defined power, voltage, current, clock, and limit readings
- Per-physical-core readings
- SMU status
- Motherboard fans, voltage rails, and temperatures
- Optional integrated GPU temperature, clock, and VID

Integrated GPU fields and PP1 power are merged once during `SnapshotBuilder::seal`, mapped to the sole Intel adapter at PCI `0:2:0` on single-socket Intel systems and combined by source with readings from the graphics driver.

## Disk counters and temperature

`disk.rs` queries model, capacity, media type, volumes, and temperature using `FILE_ANY_ACCESS` storage IOCTLs. Active time, transfer rates, and response time are computed from `IOCTL_DISK_PERFORMANCE`. Temperature is queried only for NVMe, SATA, and ATA disks managed by `stornvme`, `storahci`, or `atapi`; see [Storage driver restrictions](#storage-driver-restrictions).

Temperature is the only periodic sampling request that reaches the drive itself, and is gated by drive state before sending:

- When `GetDevicePowerState` reports the disk is not in its working state, no query is sent and the reading is cleared; a query is issued once the disk returns to working state.
- Spinning hard drives are queried only when `IOCTL_DISK_PERFORMANCE` read/write counts have changed since the last query; while idle, the last reading is kept.

## Storage driver restrictions

Temperature queries and NVMe protocol queries are sent only to disks backed by specific built-in Windows storage drivers. Both request types are handled by the storage controller driver, and vendor storage drivers have caused system hangs and BSODs on them.

Disk model, media type, capacity, volume mappings, and performance counters are answered by Windows class drivers, the partition manager, and Storport. Temperature (`StorageDeviceTemperatureProperty`) and NVMe protocol queries, however, are passed to the storage controller miniport driver: the requests have no timeout and cannot be canceled from user mode once issued.

Vendor storage drivers (Intel RST, VMD, and vendor NVMe/RAID drivers) often manage the system drive as well and have exhibited two failure modes on these requests:

- **Requests that never return**: [reports on Intel RST 17.5 describe the temperature query never returning, leaving Windows frozen until hard power-off](https://github.com/boykopovar/AnyPS5/pull/16061). Intel's [RST 18.6.1.1016 release notes](https://downloadmirror.intel.com/773229/Release_Notes_18_7_6_1010_3_enduser_PV.pdf) also list "NVMe IOCTL does not complete when sent in D3 state" under fixed issues.
- **Kernel memory corruption**: Intel RST VMD 20.1 and 20.2 (`iaStorVD`) write past the buffer provided by Storport when handling device-level NVMe protocol queries, corrupting the kernel pool. The system bugchecks with `0x139` (parameter 1 `0x1D`) seconds to tens of seconds later, with a different faulting module each time. [Other vendor background tools issuing the same query have triggered identical stack traces](https://learn.microsoft.com/en-us/answers/questions/5957604/kernel-security-check-failure-139).

The bus type reported by a disk cannot distinguish these drives: an NVMe drive passed through RST VMD still reports the NVMe bus type. Therefore, `disk/controller.rs` reads the driver service name of the disk's parent device from the PnP device tree and gates queries by driver:

- **Temperature queries**: sent only to NVMe, SATA, and ATA disks on `stornvme`, `storahci`, and `atapi`.
- **NVMe protocol queries**: sent only to disks on `stornvme`, and to bridged devices on USB storage drivers (`USBSTOR`, `UASPStor`).

For disks on other drivers or whose driver name cannot be read, temperature and NVMe health remain unknown. Each disk's bus, driver name, and whether temperature is queried are written to the diagnostic log when first discovered.

## Device removal

`disk/access.rs` registers PnP removal notifications via [CM_Register_Notification](https://learn.microsoft.com/en-us/windows/win32/api/cfgmgr32/nf-cfgmgr32-cm_register_notification) for device handles cached by periodic sampling. When notifications are unavailable, temporary handles are used only for the duration of each query.

On an eject request, the callback waits for any in-flight query or reopen to finish, closes the handle, pauses access, and returns success. On a canceled eject, it only updates state; the sampling thread reopens the device, resets counter baselines, and advances the sampling generation.

Notification unregistration runs on the thread that owns the handle and waits for callbacks to exit before freeing context, following the lifetime rules of [CM_Unregister_Notification](https://learn.microsoft.com/en-us/windows/win32/api/cfgmgr32/nf-cfgmgr32-cm_unregister_notification).

## Volume-level counters

When physical performance counters are unsupported, `disk/volumes.rs` falls back to volume-level counters. Single-volume disks report active time; multi-volume disks sum throughput and compute a weighted response time. Volumes are deduplicated by provider and device number, each maintaining its own baseline.

Volume fallback reuses zero-access handles. Before each read, it verifies the unique physical disk on the same volume handle via `IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS`, then queries counters. Results are filtered by provider:

- Physical results from `PARTMGR` / `PhysDisk` must also match the disk number.
- Volume results accept Windows providers `VOLMGR` / `FTDISK` / `DMIO` / `LogiDisk`.

Scope is determined from the provider and device identity in [DISK_PERFORMANCE](https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/ntdddisk/ns-ntdddisk-_disk_performance).

Temporary volume handles are opened and closed within the parent disk's query guard so removal callbacks wait for them to finish. Volume fallback holds no extra long-lived volume handles, does not invoke `diskperf`, and does not modify counter registry settings.

## Drive letter attribution

Drive letters are attributed to disks via `IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS`, querying only local fixed or removable drive letters. Volumes containing a zero-length extent are not attributed to any disk.

Virtual drives that appear as local disks also answer this query. Dokan (used by Google Drive) reports a single extent with all remaining fields left zero, which reads as a zero-length extent on disk 0.

## GPUs

`gpu.rs` queries node timings, memory, and performance data via D3DKMT. Timing baselines are maintained per node and rebuilt after query failures or counter resets. Adapter and 3D node performance queries are optional and back off for 5 seconds after failure before retrying (`hardware/query.rs`), so a single failure does not permanently disable them. Because performance data is answered by the GPU driver, whether to query on each sample is decided by `gpu/power.rs`; see [GPU power states](#gpu-power-states).

Enumeration records unlisted adapters (software renderers, display-only, compute-only). `D3DKMTEnumAdapters2` returns adapters in reverse arrival order: hardware adapters with `DEVPKEY_Device_LocationInfo` are placed first in reversed order, followed by adapters without location info in their original order, matching Windows Task Manager's numbering. On re-enumeration, surviving adapters keep their handles and timing baselines; if enumeration fails, the existing list is retained.

Utilization combines valid per-process engine readings with NVIDIA core utilization and records the source. Adapter max temperature recognizes both tenths of a degree Celsius and whole degrees Celsius, and fan speed filters out unconnected sentinel values such as `0xFFFF`. PCI addresses are used to match vendor devices.

`gpu/metadata.rs` reads driver version, INF driver date, PnP location flags, and DirectX capabilities once during enumeration and stores them in shared `GpuInfo` for periodic sampling to reuse. Both PnP properties and DXGI adapters are matched by full LUID. Direct3D 12 probes the highest feature level with a null device output, falling back to Direct3D 11 on failure. Missing fields remain unknown.

## GPU power states

`gpu/power.rs` decides whether each sample may contact the GPU driver. Driver-answered queries (D3DKMT adapter and node performance data, NVML, ADL, IGCL) wake a powered-down adapter, and continuous polling prevents it from powering down. Node timings and memory statistics are maintained by the graphics kernel and are not subject to these restrictions.

When an adapter has the `HybridDiscrete` or `RuntimePowerManagement` flag, or has ever been observed outside D0, querying is gated by device state:

- When the device is not in D0, driver queries are skipped, driver readings are omitted, and `low_power` is set; only the 3D engine's max clock retains its last read value. When the device returns to D0, it is read once before entering the idle interval.
- When node timings or per-process engine counters (`BusyGpuSet`) show work during the interval, or the driver's last reported core utilization was non-zero, it is queried on every sample.
- When powered on but idle, it is queried once every 20 seconds, reusing the last reading in between.

For such adapters, power state is read at the start of every sample before deciding whether to query, regardless of the sampling interval or whether node timings show work: work only proves the device was awake at some point during the interval, and it may have powered down before the sample. Reading power state costs ~0.2–0.3 ms per adapter per sample. If an adapter was powered down and its power state cannot be read on a sample, it is still treated as powered down and does not resume querying due to interval work.

The 3D engine's max clock is `MaxFrequency` from node performance data—a hardware capability ceiling—so it also retains its last read value when queries fail.

All other adapters are queried on every sample and have their power state checked every 5 seconds. Power state is read from `DEVPKEY_Device_PowerData` on the PnP device node without waking the device (~0.2 ms per call on i5-13500HX with RTX 4060 Laptop GPU).

## GPU vendor libraries

`vendor_gpu/` reads AMD ADL2 PMLog / Overdrive and Intel IGCL power domains and device telemetry. A dedicated thread loads these libraries from System32 and reads data, querying only the adapters designated by the sampling thread according to `gpu/power.rs`. The request queue has capacity 1, the minimum collection interval is 500 ms, and stale cached values are excluded from snapshots.

> [!WARNING]
> Once loaded, `ControlLib.dll` must remain pinned in the process until exit and must not be unloaded: the ETW provider it registers is not unregistered by `ctlClose` or library unload. If a trace session later enables that provider after unload, the system invokes an unmapped callback and crashes the process.

IGCL temperature, frequency, voltage, and chip energy do not depend on power-domain enumeration. Each metric is individually validated for support flags, units, type, and range, retaining valid zeros and retrying after 5 seconds on failure.

`nvml.rs` reads NVIDIA board power, power limit, and optional GPU core utilization. It loads only the driver-shipped `nvml.dll` from System32, matches by PCI location, and excludes unsupported or invalid readings.

Because NVML initialization wakes all NVIDIA adapters, loading is deferred until the first NVIDIA adapter is permitted to be queried. Core utilization covers workloads such as CUDA that some drivers omit from native node timings, without replacing individual Windows engine charts.

The driver-store `nvml.dll` contains a 20 MiB data section that is written in full during initialization, of which only ~0.3 MiB is non-zero; subsequent power and utilization queries touch only tens of KiB. After initialization completes, `nvml.rs` trims writable pages of the NVML image from the working set, reducing the process's private working set by ~20 MiB. Any pages accessed again are paged back in by Windows.

## NPU

`npu.rs` loads `dxcore.dll` from System32 and enumerates hardware NPU adapters using `DXCORE_HARDWARE_TYPE_ATTRIBUTE_NPU`. Enumeration excludes software and GPU adapters and subtracts matching LUIDs from `gpu.rs`'s GPU list.

Utilization takes the busiest node, computed from D3DKMT node running time. When the adapter list becomes stale, it re-enumerates while preserving timing baselines for adapters that remain present.
