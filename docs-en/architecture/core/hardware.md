# Hardware collection

`hardware/` reads device data for the **Performance** page. This page explains the responsibilities of each module, along with collection methods and query restrictions for CPU, sensors, disks, GPUs, and NPUs.

For user-facing documentation of data sources and limits, see [Hardware data sources and limits](../../guide/hardware-data.md). The table below lists responsibilities grouped by submodule; mechanisms are detailed in the linked sections.

| Submodules | Responsibility | See |
| --- | --- | --- |
| `mod.rs`, `registry.rs`, `query.rs`, `startup_probe.rs` | Assembles `Hardware` device readings, registry helpers, optional driver-query backoff, and startup probes | [Kernel sensors](#kernel-sensors), [Startup diagnostics](../../development/README.md#startup-diagnostics) |
| `cpu.rs`, `clock.rs`, `sensors.rs`, `kernel_sensors.rs` | CPU topology and virtualization, PCW/PDH frequency and power collection, and privileged-service kernel sensor snapshot merging | [CPU topology and virtualization](#cpu-topology-and-virtualization), [CPU frequency](#cpu-frequency), [Temperature and power](#temperature-and-power) |
| `memory.rs`, `battery.rs`, `net.rs` | SMBIOS memory module parameters, battery IOCTLs, and `GetIfTable2` / `GetAdaptersAddresses` network interfaces | [Memory controller](#memory-controller) |
| `disk.rs`, `disk/` | Zero-I/O disk discovery, per-disk background workers, PnP removal notifications, volume-level counters, and controller driver allowlisting | [Disk counters and temperature](#disk-counters-and-temperature), [Storage driver restrictions](#storage-driver-restrictions) |
| `disk_details.rs`, `disk_details/` | One-shot read-only details by physical disk number and SMART/NVMe/SCSI health parsing | [Disk details API](disk-details.md) |
| `gpu.rs`, `gpu/`, `smooth_motion.rs`, `npu.rs` | D3DKMT GPU/NPU node timings and memory, PnP metadata, D3 power gating, and Smooth Motion detection | [GPUs](#gpus), [GPU power states](#gpu-power-states), [NPU](#npu) |
| `vendor_gpu/`, `nvml/`, `gpu_details.rs` | AMD ADL2, Intel IGCL, and NVIDIA NVML vendor telemetry, power domains, and device details | [GPU vendor libraries](#gpu-vendor-libraries) |

## CPU topology and virtualization

`cpu.rs` reads processor model, topology, caches, and virtualization status. Topology records which physical core each logical processor belongs to, and whether that core is a P-core, E-core, or LP E-core.

Core types come first from `EfficiencyClass` in `GetLogicalProcessorInformationEx`. If Windows reports only a single class on an Intel processor with the Hybrid flag set, the collector falls back to CPUID. During topology enumeration, a dedicated thread pins itself to each physical core by processor group and reads `CPUID.1A.0:EAX[31:24]`.

A value of `0x40` indicates a P-core and `0x20` indicates an E-core. This result is adopted only when every physical core's type is identified, and logical processors on the same core share its type. See the [Intel Hybrid Architecture Developer Guide](https://www.intel.com/content/www/us/en/developer/articles/guide/12th-gen-intel-core-processor-gamedev-guide.html).

On Intel processors, E-cores and low-power E-cores (LP E-cores) can share the same efficiency class. Using the L3 cache topology reported by Windows, when P-cores have an L3 cache, Intel E-cores outside L3 cache coverage are marked as LP E-cores. This follows Intel's guidance for Meteor Lake; compact cores from other vendors are shown as E-cores. See [Intel's note on detecting LP E-cores](https://community.intel.com/t/detecting-lp-e-cores-on-meteor-lake-in-software/121766).

`cpu/caches.rs` records the L3 cache of each logical processor and checks whether a group of cores sharing a cache corresponds to an AMD CCD. When CPUID reports a die ID, Argus labels the group as a CCD if each die has exactly one L3 group. Without die IDs, it applies that label only to Zen 3 models known to have one L3 group per CCD. Processors with two L3 groups per CCD, such as Zen 2, and processors of unknown topology display “Cache group”.

CPU virtualization status prefers Windows availability flags. When Hyper-V or VBS claims virtualization extensions, the `CreatePartitions` privilege on the `Hv#1` interface identifies the host; regular VM guests continue to be evaluated by their available virtualization extensions. See [Hyper-V partition privilege mask](https://learn.microsoft.com/en-us/virtualization/hyper-v-on-windows/tlfs/datatypes/hv_partition_privilege_mask).

## CPU frequency

Argus prefers kernel sensors, followed by Hyper-V cycle counts and Windows performance counters. Resume and invalid readings can trigger a fallback to the next source.

### Kernel sensors and Hyper-V cycle counts

On Intel hybrid processors, `sensors/hybrid.rs` checks a ready kernel sensor frame against processor group, index in the group, physical core and core type. A physical core's operating frequency is its effective frequency divided by its C0 active ratio. Sibling threads share that frequency. When the ratio is below 0.5% or the result is invalid, the reading comes from `IA32_PERF_STATUS` in the same frame. Overall speed is weighted by active ratio. With all cores idle, it is the average across threads.

Package-only frames with no cores keep the previous source without warning. Missing readings or a topology mismatch trigger a fallback and a rate-limited `hybrid clocks fallback` log entry. The first comparison with active cores logs average frequencies from both sources by core type.

On an x64 Hyper-V or VBS host (the `Hv#1` root partition), `sensors/hv_clock.rs` can sample cycles at standard privilege on Intel and AMD Family 17h or later processors with an invariant TSC. A dedicated background thread, `argus-hv-clock`, reads raw PDH counters from `\Hyper-V Hypervisor Logical Processor(*)` in parallel with PCW and other PDH queries.

Sampling reads `Root Vp Index`, `Global TSC Count`, `Reference Cycle Count 0`, `Actual Cycle Count 0` and `Counter Refresh Reference Time`. The counters reflect hardware `APERF`/`MPERF` deltas before nominal-frequency scaling. The first valid result logs a comparison with PCW.

`Root Vp Index` maps logical processors across groups to `CpuInfo::threads`. The sampler skips `_Total` and unbound instances, and rejects an entire frame on duplicate mappings. TSC frequency comes from `CPUID.15H` when available. Otherwise the sampler checks the consistency of `ΔGlobal TSC / ΔRefresh` across valid logical processors and uses the median.

Each thread's operating frequency is `TSC × ΔActual / ΔReference`. Overall speed is weighted by active reference cycles. Idle threads retain zero without Windows performance percentage estimates. A new wake epoch resets baselines after suspend. Gaps longer than 65 seconds, regressing counters or out-of-range ratios trigger a fallback to Windows PCW.

### Windows performance counters and base speed

`clock.rs` reads raw overall and per-logical-processor frequency counters via Windows PCW with standard permissions. It pairs consecutive samples by instance and handles 32-bit base wraparound and instance replacement. `sensors.rs` merges these frequency readings, keeping PCW and PDH queries independent. When kernel sensors are enabled, physical core clocks can fill in their corresponding threads. During a cold start via a Task Manager entry point, the first snapshot uses PCW frequencies as usual; if the background PDH query is not yet ready, frequencies, idle-state residency, and power readings that depend on it are filled in on subsequent samples.

On ARM64, Windows `Processor Information` raw counters 33 and 34 stay near the nominal frequency. `sensors.rs` does not open the raw PCW query on that architecture and instead reads `\Processor Information(*)\Actual Frequency` through PDH. Missing items are first derived from `% Processor Performance` and nominal frequency; only when performance percentages are also unavailable does `\Processor Information(*)\Processor Frequency` provide its static base speed as the last fallback.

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

On ARM64, the privileged service reads only Qualcomm ACPI zones within the whitelist (currently `QCOM0C5A`). It enumerates only PnP devices matching the whitelist and reads each via exact `MSAcpi_ThermalZoneTemperature` object paths, never enumerating the class and never touching `ACPI\ThermalZone` (which may contain low-`_PSV` zones). Protection zones with a valid `_PSV` or `_CRT` (such as `TZ99`) supply the highest valid package temperature and the lowest valid `_CRT` as `CriticalTripCelsius`; fan-control zones without protection thresholds (such as `TZ98`) supply only `SocCelsius` and never the package limit. Only a device confirmed to expose no protection zone uses a fan-control zone as package temperature without duplicating it into `SocCelsius`; when a protection zone fails or its role is not yet known, package temperature stays missing while the fan-control zone remains `SocCelsius`. Per-core temperatures, voltage, effective clocks, and similar fields without a data source stay missing.

Energy-meter PDH queries run on a background thread, waiting at most 50 ms per sample and leaving late readings for the next sample. While the provider is slow, the UI keeps the last reading for up to 10 seconds from when it was obtained. History assigns readings to the 5-second frame in which the request was issued and accepts only readings delivered for the first time in that frame. CPU power and meter-reported integrated GPU power that arrive in a later frame or are merely repeated are recorded as missing in history; power filled in by kernel sensors is recorded normally.

The host [pauses periodic sampling](../host.md#sampling-scheduling) during system suspend. On Modern Standby devices, turning off the console display also pauses sampling unless a Remote Desktop session is connected. Dimming has no effect. Outstanding calls finish on their original threads. On resume, the energy meter worker rebuilds its query, establishes a baseline on the first pass and discards pre-pause caches and late results.

Core power and platform rail selection follows these rules:

- When RAPL package or core meters exist, use RAPL only; in EMI mode, only rails starting with `RAPL_` count as RAPL meters. When RAPL `PP1` or `DRAM` meters exist, do not mix them with EMI rails either.
- On ARM64 when no corresponding RAPL meter exists, match Microsoft's EMI meter naming convention case-insensitively. `CPU`, `GPU`, `NPU`, `MEMORY`, and `SOC` each prefer an exact-name rail and otherwise sum their `*_` sub-rails; `SYSTEM` takes precedence over `SYS` for whole-system power.
- All valid non-`_Total` EMI rails (including the mapped domains above and the remaining platform rails such as `PSU_USB`, `USBC_TOTAL`, `INFRA`, `MULTIMEDIA`, and `ROP`) are retained by raw name in a bounded map (at most 64 entries) and in diagnostics logs, and are never folded into CPU package power. RAPL rails are mapped to their domains and are not stored in this map.
- On x64, do not apply the EMI rules above: when Windows RAPL meters are absent, RAPL MSRs from kernel sensors fill in, and the two sources are not mixed.

Each process logs a single `sensor sources` line on its second PDH read, listing the names and raw values of all energy meters; if no meters were present then and some appear later, another line is logged when they appear.

Energy-meter querying stops permanently if it encounters an unimplemented interface or an invalid fixed counter path. If opening the query temporarily fails, counters are not yet registered, collection fails, the instance list cannot be read, or no meter instances exist besides `_Total`, power is omitted for that sample. The next attempt backs off by 1 second, doubling on consecutive failures up to 60 seconds, without calling PDH while waiting. Once meter instances appear—including instances whose readings are not yet valid—per-sample polling resumes.

## Kernel sensors

`kernel_sensors.rs` defines the fixed CPU sensor snapshot shared with the privileged service, populated asynchronously by the host when enabled. The snapshot contains:

- Enum-defined power, voltage, current, clock, and limit readings
- Per-physical-core readings
- SMU status
- Motherboard fans, voltage rails, and temperatures
- Optional integrated GPU temperature, clock, and VID

The ARM64 snapshot contains package temperature, optional SoC temperature, the ACPI critical trip point, and physical-core placeholders (for Windows clocks and idle classes); it contains no per-core temperature, voltage, effective clock, or internal clock readings.

Integrated GPU fields, PP1 power, and ARM64 EMI GPU/NPU power are merged once during `SnapshotBuilder::seal`. Single-socket Intel systems map to the sole Intel adapter at PCI `0:2:0`. Single-socket ARM64 systems map the EMI `GPU` rail to the sole integrated/SoC GPU (`GpuPowerSource::EnergyMeter`) and the EMI `NPU` rail to the sole NPU (`NpuPowerSource::EnergyMeter`). Native driver power readings always take precedence; ambiguous devices receive no attribution, and history keeps the same-frame deduplication rules.

## Memory controller

When kernel sensors are enabled, the sampler periodically fetches live timings and temperatures via [MemorySnapshot](../privileged-service/sensors.md#memory-sensors), and Memory details displays the latest valid snapshot directly. Hardware controller indices, temperature sensor bus addresses, and SMBIOS slot labels are preserved independently. Single-socket x64 platforms select register layouts by processor family, model, and firmware-reported DDR generation; exact combinations are listed in the [Intel support table](../../../crates/argus-service/src/sensors/cpu/memory/intel.rs) and [AMD support table](../../../crates/argus-service/src/sensors/cpu/memory/amd.rs).

| Controller | Read method and fields |
| --- | --- |
| Intel Sandy Bridge, Ivy Bridge, Haswell, Broadwell client DDR3 | Checks channel DIMM capacity first, then decodes row, column, and refresh timings by generation; layouts follow coreboot's [Sandy Bridge](https://github.com/coreboot/coreboot/blob/7127e87c0c2dddbf3359dfeedca52c0f22137564/src/northbridge/intel/sandybridge/raminit_common.h) and [Haswell](https://github.com/coreboot/coreboot/blob/7127e87c0c2dddbf3359dfeedca52c0f22137564/src/northbridge/intel/haswell/native_raminit/reg_structs.h) definitions |
| Select Intel Skylake through Comet Lake models, Rocket Lake, Tiger Lake | Distinguishes 32-bit and 64-bit precharge registers and handles shared tRP/tRCD fields per layout; see [Intel 10th Gen Datasheet Vol. 2](https://cdrdv2-public.intel.com/615212/615212-003.pdf#page=147) |
| Intel Alder Lake, Raptor Lake, and select Core Ultra models | Reads two controllers independently, distinguishing activate, precharge, and refresh fields by generation; see [Intel 12th Gen Datasheet Vol. 2](https://cdrdv2-public.intel.com/742459/742459-001.pdf#page=81) and [CoreFreq controller layouts](https://github.com/cyring/CoreFreq/blob/94e1fb699b44a31a44a1cb480eaa5982c0e20d0a/x86_64/intel_reg.h) |
| Select AMD Family 17h, 19h, and 1Ah Ryzen client models | Checks disable bits and chip selects across two UMCs on node 0; see [CoreFreq UMC definitions](https://github.com/cyring/CoreFreq/blob/94e1fb699b44a31a44a1cb480eaa5982c0e20d0a/x86_64/amd_reg.h), [ZenStates DDR4 definitions](https://github.com/irusanov/ZenStates-Core/blob/aeeabc00b48456e0bf4013667a542c2352ffec58/Dictionaries/DDR4Dictionary.cs), and [DDR5 state selection](https://github.com/irusanov/ZenStates-Core/blob/aeeabc00b48456e0bf4013667a542c2352ffec58/Hardware/DRAM/Ddr5Timings.cs) |

Intel cross-checks channel capacity and precharge registers before and after reading. AMD selects the timing set matching the active memory P-state and re-verifies the state and primary timings afterward. Refresh parameters are read across enabled chip selects, omitting tRFC if values disagree across ranks. Out-of-range fields or mid-read state transitions discard the affected reading, and unknown layouts remain unreported. For bus coordination and timing budgets, see [Memory Sensors](../privileged-service/sensors.md#memory-sensors).

Family 6 Kaby Lake-U (8Eh, including the i7-8550U) and Comet Lake-U (A6h) support LPDDR3. The low 2 bits of `0x5000` must equal 2, following the [Linux memory type definitions](https://github.com/torvalds/linux/blob/ec4bfec84a86f7dc056c3d44d7bf27e394e2c2d7/include/drm/intel/mchbar_regs.h#L135-L140). According to volume 2 of the Intel [8th Gen](https://cdrdv2-public.intel.com/337345/8th-gen-core-family-datasheet-vol-2.pdf#page=163) and [10th Gen](https://cdrdv2-public.intel.com/615212/615212-003.pdf#page=148) datasheets, tRCD and tRPpb share the low 6 bits, and bits 6 and 7 hold the extra latency of an all-bank precharge. The UI shows the same-group activate interval as tRRD.

AMD LPDDR5 timings are limited to Family 19h Model 44h and Family 1Ah Model 24h. Up to four UMCs on node 0 are checked, following the [ZenStates-Core channel enumeration](https://github.com/irusanov/ZenStates-Core/blob/66af5ae4871a478e492cef1f65db83c0ce2c41f6/Hardware/DRAM/MemoryConfig.cs#L946). When the firmware type is LPDDR5, the low 3 bits of `0x50100` are also checked, following the [zensmu type detection](https://github.com/brauliobo/zensmu/blob/fcd3de4d42fdd683957270088903a93608862113/crates/zensmu-core/src/ops/memory/umc.rs#L237). The WCK to CK ratio of the active timing set must be 2:1 or 4:1.

The memory P-state comes from the [low 3 bits of DebugMisc](https://github.com/irusanov/ZenStates-Core/blob/66af5ae4871a478e492cef1f65db83c0ce2c41f6/Hardware/DRAM/Ddr5Timings.cs#L253). Timing sets are `0x100` apart and are decoded with the [DDR5 timing bit fields](https://github.com/irusanov/ZenStates-Core/blob/66af5ae4871a478e492cef1f65db83c0ce2c41f6/Dictionaries/DDR5Dictionary.cs#L48). For LPDDR5, tRPpb uses bits 24–29 of `0x50208`. After reading, the P-state, clock configuration and two primary timing registers are verified again.

DDR4 TSE2004-class sensors decode from a big-endian temperature word in 1/16 °C steps, while DDR5 SPD5118 sensors decode from MR49 and MR50 in 1/4 °C steps. Device type, capability, and operating-state checks follow the [STTS2004 datasheet](https://www.st.com/resource/en/datasheet/stts2004.pdf) and the Linux [JC42](https://github.com/torvalds/linux/blob/master/drivers/hwmon/jc42.c) and [SPD5118](https://github.com/torvalds/linux/blob/master/drivers/hwmon/spd5118.c) drivers.

## Disk counters and temperature

`disk.rs` and `disk/worker.rs` query model, capacity, media type, volumes, and temperature using `FILE_ANY_ACCESS` storage IOCTLs. Active time, transfer rates, and response time are computed from `IOCTL_DISK_PERFORMANCE`. Temperature is queried only for NVMe, SATA, and ATA disks managed by `stornvme`, `storahci`, or `atapi`; see [Storage driver restrictions](#storage-driver-restrictions).

Each physical disk opens its handle, queries geometry, and runs periodic sampling on its own background worker thread (`disk/worker.rs`) so a faulty or unresponsive drive cannot block the sampling thread, delay the first frame, or stall healthy drives. Topology changes are driven by zero-I/O SetupDi enumeration (`disk/discovery.rs`), `QueryDosDeviceW`, and `GUID_DEVINTERFACE_DISK` PnP interface notifications. Live disks with complete metadata no longer periodically reopen handles or repeat `IOCTL_DISK_GET_DRIVE_GEOMETRY_EX`.

Startup initialization and initial warmup share a bounded 400 ms budget (overlapping GPU and battery initialization), waiting at most 50 ms per steady-state tick. Disks that do not return in time enter a delayed state: retaining their previous reading for up to 10 seconds, clearing live rates and temperature past 10 seconds while keeping the disk entry, and resetting counter baselines once the delayed call eventually returns. On `ERROR_SEM_TIMEOUT`, slow failures taking 2 seconds or longer, or severe stalls of 10 seconds or longer, the disk enters 30 s, 60 s, and 120 s exponential backoff; a PnP arrival event or a non-timed-out read resets the cooldown.

During initial discovery and re-enumeration, geometry queries check device power state first. Low-power drives retain their model and performance counters while capacity stays temporarily unknown. Disks awaiting only capacity check their power state at least 5 seconds apart and read capacity once confirmed awake; if the initial power-state check fails, the standard capacity read is used.

Temperature queries are gated by drive state before sending:

- When `GetDevicePowerState` reports the disk is not in its working state, no query is sent and the reading is cleared; a query is issued once the disk returns to working state.
- Spinning hard drives are queried only when `IOCTL_DISK_PERFORMANCE` read/write counts have changed since the last query; while idle, the last reading is kept.
- After a disk rejects the query, retries run once every 60 seconds. If a disk has never succeeded since its handle was opened, querying stops after 3 rejections until the handle is reopened, logging once to diagnostics. Some NVMe SSDs append an error-log entry for every unsupported request ([#593](https://github.com/Ray-lea/Argus/issues/593)).

Temperature is first queried with `StorageDeviceTemperatureProperty`. When an NVMe disk on `stornvme` rejects that query (with an error or an invalid reading), the collector immediately switches to the composite temperature from the NVMe health log (02h); the warning temperature comes from WCTEMP in Identify Controller and is read only once per handle open. Both are converted by subtracting 273 from kelvin and rounding to an integer, matching the property's reading.

Once the health log answers, only the health log is read until the handle is reopened. Some SSDs, such as the Kingston KC3000, return `ERROR_IO_DEVICE` (1117) for the property yet answer the health log; every rejected property query also adds an entry to the drive's error log, while reading the health log does not ([#738](https://github.com/Ray-lea/Argus/issues/738)). The health log uses the same zero-access handle, power-state check, and retry rules. Only when both are rejected does it count as one rejection, and the next attempt still queries the property first. When the switch succeeds, the property's error is logged once to diagnostics.

## Storage driver restrictions

Temperature queries and NVMe protocol queries are sent only to disks backed by specific built-in Windows storage drivers. Both request types are handled by the storage controller driver, and vendor storage drivers have caused system hangs and BSODs on them.

Disk model, media type, capacity, volume mappings, and performance counters are answered by Windows class drivers, the partition manager, and Storport. Temperature (`StorageDeviceTemperatureProperty`) and NVMe protocol queries, however, are passed to the storage controller miniport driver: the requests have no timeout and cannot be canceled from user mode once issued.

Vendor storage drivers (Intel RST, VMD, and vendor NVMe/RAID drivers) often manage the system drive as well and have exhibited two failure modes on these requests:

- **Requests that never return**: [reports on Intel RST 17.5 describe the temperature query never returning, leaving Windows frozen until hard power-off](https://github.com/boykopovar/AnyPS5/pull/16061). Intel's [RST 18.6.1.1016 release notes](https://downloadmirror.intel.com/773229/Release_Notes_18_7_6_1010_3_enduser_PV.pdf) also list "NVMe IOCTL does not complete when sent in D3 state" under fixed issues.
- **Kernel memory corruption**: Intel RST VMD 20.1 and 20.2 (`iaStorVD`) write past the buffer provided by Storport when handling device-level NVMe protocol queries, corrupting the kernel pool. The system bugchecks with `0x139` (parameter 1 `0x1D`) seconds to tens of seconds later, with a different faulting module each time. [Other vendor background tools issuing the same query have triggered identical stack traces](https://learn.microsoft.com/en-us/answers/questions/5957604/kernel-security-check-failure-139).

The bus type reported by a disk cannot distinguish these drives: an NVMe drive passed through RST VMD still reports the NVMe bus type. Therefore, `disk/controller.rs` reads the driver service name of the disk's parent device from the PnP device tree and gates queries by driver:

- **Temperature queries**: sent only to NVMe, SATA, and ATA disks on `stornvme`, `storahci`, and `atapi`.
- **NVMe protocol queries**: sent only to disks on `stornvme`, and to bridged devices on USB storage drivers (`USBSTOR`, `UASPStor`).

For disks on other drivers or whose driver name cannot be read, temperature and NVMe health remain unknown. Each disk's bus, driver name, and whether temperature is queried are written to the diagnostic log when first discovered. Disk information also includes the driver name (`driver`) for diagnostics. When these restrictions prevent health queries on NVMe or RAID buses, disk details show the driver name and reason (`DiskDetails::unasked_driver`).

## Device removal

`disk/access.rs` registers PnP removal notifications via [CM_Register_Notification](https://learn.microsoft.com/en-us/windows/win32/api/cfgmgr32/nf-cfgmgr32-cm_register_notification) for device handles cached by periodic sampling and maintains a lock-free phase mirror for the coordinator to read. When notifications are unavailable, temporary handles are used only for the duration of each query.

On an eject request, the callback waits for any in-flight query or reopen to finish, closes the handle, pauses access, and returns success; the coordinator pauses new topology and volume probes accordingly. A canceled eject updates state only, letting that disk's worker thread reopen the device, reset counter baselines, and advance the sampling generation.

Notification unregistration runs on the worker thread that owns the handle and waits for callbacks to exit before freeing context, following the lifetime rules of [CM_Unregister_Notification](https://learn.microsoft.com/en-us/windows/win32/api/cfgmgr32/nf-cfgmgr32-cm_unregister_notification).

## Volume-level counters

When physical performance counters are unsupported, `disk/volumes.rs` falls back to volume-level counters. Single-volume disks report active time; multi-volume disks sum throughput and compute a weighted response time. Volumes are deduplicated by provider and device number, each maintaining its own baseline.

Volume fallback reuses zero-access handles. Before each read, it verifies the unique physical disk on the same volume handle via `IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS`, then queries counters. Results are filtered by provider:

- Physical results from `PARTMGR` / `PhysDisk` must also match the disk number.
- Volume results accept Windows providers `VOLMGR` / `FTDISK` / `DMIO` / `LogiDisk`.

Scope is determined from the provider and device identity in [DISK_PERFORMANCE](https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/ntdddisk/ns-ntdddisk-_disk_performance).

Temporary volume handles are opened and closed within the parent disk's query guard so removal callbacks wait for them to finish. Volume fallback holds no extra long-lived volume handles, does not invoke `diskperf`, and does not modify counter registry settings.

## Drive letter attribution

`disk/volume_probe.rs` attributes drive letters to physical disks via `IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS`, querying only local fixed or removable drive letters and using temporary handles throughout without registering PnP removal notifications. Volumes containing a zero-length extent are not attributed to any disk.

`VolumeMapper` tracks kernel target changes across drive letters via `GetLogicalDrives` and zero-I/O `QueryDosDeviceW`, spawning short-lived probe threads only for newly added, changed, or retry-due drive letters and merging results asynchronously into each disk. The on-demand disk details API (`disk_details/io.rs`) collects healthy drive letters concurrently within a 500 ms budget via `volume_map_bounded` so an unrelated faulty volume cannot stall the query.

Virtual drives that appear as local disks also answer this query. Dokan (used by Google Drive) reports a single extent with all remaining fields left zero, which reads as a zero-length extent on disk 0.

## GPUs

`gpu.rs` queries node timings, memory, and performance data via D3DKMT. Timing baselines are maintained per node and rebuilt after query failures or counter resets. Adapter and 3D node performance queries are optional and back off for 5 seconds after failure before retrying (`hardware/query.rs`), so a single failure does not permanently disable them. Because performance data is answered by the GPU driver, whether to query on each sample is decided by `gpu/power.rs`; see [GPU power states](#gpu-power-states).

Enumeration records unlisted adapters (software renderers, display-only, compute-only). `D3DKMTEnumAdapters2` returns adapters in reverse arrival order: hardware adapters with `DEVPKEY_Device_LocationInfo` are placed first in reversed order, followed by adapters without location info in their original order, matching Windows Task Manager's numbering. On re-enumeration, surviving adapters keep their handles and timing baselines; if enumeration fails, the existing list is retained.

Utilization combines valid per-process engine readings with NVIDIA core utilization and records the source. Adapter max temperature recognizes both tenths of a degree Celsius and whole degrees Celsius, and fan speed filters out unconnected sentinel values such as `0xFFFF`. PCI addresses are used to match vendor devices.

### GPU names

`gpu/metadata.rs` reads the driver version, INF driver date and PnP location flags used for sorting during enumeration. PnP properties and DXGI adapters match by full LUID. The GPU name comes from D3DKMT's `AdapterString`. For generic AMD names such as “AMD Radeon(TM) Graphics” with exactly one matching device, Argus checks the device description, device name and driver description in that order; it uses the first Radeon PRO W series model name found, otherwise it keeps the original. For Qualcomm adapters that report an internal numeric code such as “Adreno 741”, Argus reads the same PnP properties and adopts the official device name verbatim, matching Task Manager, such as `Qualcomm(R) Adreno(TM) X1-85 GPU`, without stripping `(R)`, `(TM)`, or the trailing `GPU`. Other models display their actual device name, such as `Qualcomm(R) Adreno(TM) X1-45 GPU`, and the original code remains when no usable official name is available. The original `AdapterString` is kept in `GpuInfo.reported_name` so saved device keys keep matching. Shared `GpuInfo` stores the name and driver information for periodic sampling.

### DirectX and Smooth Motion

At startup, the collector queries DirectX capabilities on the first GPU driver read after the initial snapshot. While a discrete GPU remains asleep, the DirectX version row stays unknown until the GPU wakes, avoiding waking the adapter just to read its version. Probing checks the highest feature level using a Direct3D 12 null device output, falling back to Direct3D 11 on failure. Results are stored in `GpuInfo`, with missing fields kept unknown.

NVIDIA's frame-generation module can terminate a process during Direct3D initialization ([#357](https://github.com/Ray-lea/Argus/issues/357)). The first time an NVIDIA adapter is encountered, `smooth_motion.rs` looks up the application profile for the current executable's full path via the [NVAPI Driver Settings API](https://docs.nvidia.com/nvapi/group__drsapi.html), reading the active global profile if no per-application profile exists.

When an application profile is found, the diagnostic log records one `NVIDIA application profile` line: the name of a driver-predefined profile is recorded, while a user-created profile's name is not; the line also records whether the matching rule specifies a full path or only a file name. The driver-predefined "GOM - Optical Measuring Techniques" profile matches `argus.exe` by file name only, so the NVIDIA App treats Argus as a game ([#572](https://github.com/Ray-lea/Argus/issues/572)); this line can confirm that.

Window creation and the sampling thread share the per-process query result. When Smooth Motion is active for Direct3D 11 or 12, the sampling thread skips both capability queries on NVIDIA adapters—even if the window is already using software rendering. Other GPUs and periodic sampling behave normally.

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

`vendor_gpu/` reads AMD ADL2 PMLog / Overdrive and Intel IGCL power domains and device telemetry. A dedicated thread loads these libraries from System32 and reads data, querying on each pass only the adapters designated by the sampling thread according to `gpu/power.rs`. The request queue has capacity 2; each adapter is read at most once per 500 ms without a query for another adapter consuming its slot.

The sampling thread stores vendor readings per adapter (`VendorSlot`), reusing the last reading on idle adapters between queries. Replies are ordered by the request they answer so an older reply never overwrites a newer reading, while fields missing from a reply clear immediately. Readings are cleared if more than three sampling intervals (clamped to 1–30 seconds) pass without a reply after re-querying, or when the adapter powers down or re-enumerates. Staleness is measured from when the driver was actually read, because at startup and re-enumeration requests wait until vendor libraries finish loading.

### AMD and Intel

ADL enumeration keeps AMD adapters marked as existing (`iExist`) or as having a connected display (`iPresent`): when the monitor is off or the session is connected via Remote Desktop, ADL marks every index of a GPU as having no connected display, while PMLog can still be read. When one GPU has multiple indices, the index with a connected display is preferred.

ADL distinguishes discrete and integrated GPUs via `ADL2_Adapter_ASICFamilyType_Get`, adopting board or full-chip power only when confirmed discrete; failed checks are not cached and retry on the next pass. On Granite Ridge (PCI device ID `13C0`) and Raphael (`164E`), Radeon 610M integrated GPUs can report tens of watts at idle in ADL graphics-core readings with an unconfirmed measurement scope, so the collector skips their wattage readings and retains only the Windows TDP percentage.

> [!WARNING]
> Once loaded, `ControlLib.dll` must remain pinned in the process until exit and must not be unloaded: the ETW provider it registers is not unregistered by `ctlClose` or library unload. If a trace session later enables that provider after unload, the system invokes an unmapped callback and crashes the process.

IGCL temperature, frequency, voltage, and chip energy do not depend on power-domain enumeration. Each metric is individually validated for support flags, units, type, and range, retaining valid zeros and retrying after 5 seconds on failure.

### NVIDIA and on-demand collection

`nvml.rs` reads NVIDIA board power, power limit, and optional GPU core utilization. It loads only the driver-shipped `nvml.dll` from System32, matches by PCI location, and excludes unsupported or invalid readings.

When the driver reports zero RPM and the fan has yet to spin during this run, the collector asks NVML for the board's fan count to distinguish a stopped fan from a missing reading. A zero count or an “unsupported” reply indicates a fanless board. A conclusive response ends the queries. Other failures retry after 5 seconds.

GPU details uses regular sampling results directly and continues updating across page switches. AMD and Intel reuse existing telemetry responses. Whenever GPU power state permits reading, NVML combines VRAM temperature, average power, and instant power into a single query pass while reading clock policies, PCIe link generation and width, and replay count in the same pass, validating return code and value type for each field individually.

PCIe TX/RX throughput queries wait for the driver's observation window. A dedicated worker thread is created on demand per GPU, handling at most one request at a time spaced at least 2 seconds apart and re-verifying that the device is still in D0 before reading. The sampling thread consumes only already-arrived results, expires readings older than 6 seconds, and discards pending requests and caches on power-down or re-enumeration.

Because NVML initialization wakes all NVIDIA adapters, loading is deferred until the first NVIDIA adapter is permitted to be queried. Core utilization covers workloads such as CUDA that some drivers omit from native node timings, without replacing individual Windows engine charts.

To avoid an access violation on wake, Argus checks for NVIDIA driver 32.0.15.6624 on every adapter enumeration, including adapters without a PCI address. It also checks the System32 NVML file for version 8.17.15.6624 before the first load. Either match disables NVML initialization and queries while keeping native Windows readings. Once detected, the driver keeps NVML disabled for the lifetime of the collector, even if the device temporarily disappears.

The driver-store `nvml.dll` contains a 20 MiB data section that is written in full during initialization, of which only ~0.3 MiB is non-zero; subsequent power and utilization queries touch only tens of KiB. After initialization completes, `nvml.rs` trims writable pages of the NVML image from the working set, reducing the process's private working set by ~20 MiB. Any pages accessed again are paged back in by Windows.

## NPU

`npu.rs` loads `dxcore.dll` from System32 and enumerates hardware NPU adapters using `DXCORE_HARDWARE_TYPE_ATTRIBUTE_NPU`. Enumeration excludes software and GPU adapters and subtracts matching LUIDs from `gpu.rs`'s GPU list.

Utilization is the highest node utilization computed from D3DKMT cumulative running time deltas, capped at 100%. The counter is a monotonically increasing signed 64-bit value. Some AMD NPUs report negative readings, so only the difference between consecutive samples matters. Counter regression, query failure, a zero interval or an interval over 35 seconds resets the baseline.

A stale adapter list triggers re-enumeration while preserving timing baselines for devices still present.
