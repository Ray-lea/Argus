# Hardware Data Sources and Limitations

This page documents the sources, calculation methods, and limitations of hardware readings on the Performance page, along with supported Windows versions and consumer hardware coverage.

## Data Sources

By default, Argus reads from standard-user Windows APIs and graphics drivers. Enabling **Settings → Permissions → Kernel sensors** lets the privileged service supplement internal processor sensors via PawnIO. Argus requests authorization on demand to install or start the driver and saves the toggle state once ready. The Performance page displays whichever metrics your hardware actually provides.

### CPU

Sources for CPU and motherboard metrics:

| Metric | Source | Notes |
| --- | --- | --- |
| CPU utilization | Windows idle cycle counts, processor clock, and process cycle counts | Computed from clock cycles not spent in the idle thread; see [CPU utilization](#cpu-utilization) |
| Total CPU time, kernel utilization | Windows user-mode and kernel-mode time counters | Preserves native OS time accounting; OS timer granularity can cause small differences between short-run cumulative deltas and utilization percentages |
| CPU identity | CPUID, Windows hardware registry, processor topology API | Vendor, family/model/stepping, microcode, instruction sets, physical cores and logical processors, caches |
| CPU clock speed | `Processor Information` performance counters; kernel MSRs | Overall, per-logical-processor, and per-core clocks; see [CPU clock speed](#cpu-clock-speed) |
| CPU base speed | Windows processor power API, falling back to CPUID `0x16` | Hover over the reading to view its source |
| CPU idle states | Windows `Processor Information`, mapped AMD SMU tables | Windows C1/C2/C3 represent OS idle buckets; supported AMD processors also list SMU C0/C1/CC6 |
| CPU limit status | Intel `IA32_THERM_STATUS`, package thermal status MSR, and core performance limit reasons MSR | Thermal, PROCHOT, critical temperature, power, and supported current/cross-domain limits; supported models break down PL1, PL2, and other reasons, see [Intel processors](#intel-processors). Active and sticky log bits are shown separately without clearing logs |
| CPU temperature | Internal processor sensors (PawnIO) | Requires Kernel sensors; prefers package temperature, falling back to highest core temperature |
| CPU power | Windows `Energy Meter`, RAPL / AMD energy counters via Kernel sensors | Package and core power; see [CPU power](#cpu-power) |
| Per-core temperature, CPU voltage | Fixed PawnIO CPU/SMU modules via privileged service | Intel DTS and AMD SMU table readings; see [Kernel sensor readings](#kernel-sensor-readings) |
| Power and limits | Intel RAPL; AMD energy counters and SMU tables | Intel power, PL1/PL2, TDP, and thermal limit; AMD per-core power plus SMU PPT/TDC/EDC and thermal limit |
| AMD extended telemetry | SMU tables matched by exact version | Voltage rails, memory and I/O die telemetry; see [Kernel sensor readings](#kernel-sensor-readings) |
| Motherboard sensors | Nuvoton NCT6779 / NCT679x, ITE IT8728F; Intel chipsets | Fan speeds labeled by hardware channel number plus chipset temperature; see [Motherboard sensors](#motherboard-sensors) |

#### CPU Utilization

Overall and per-logical-processor utilization is computed from clock cycles not consumed by the idle thread: brief bursts between timer interrupts count as active, while idle loops count as idle. Averages match Windows 11 24H2+ Task Manager and Performance Monitor `% Processor Time` with smoother second-by-second readings. Windows 10 and Windows 11 23H2 Task Manager scale by frequency (`Processor Utility`), reporting higher numbers during boost.

Per-process utilization is normalized to total logical processor capacity: one thread saturating one logical processor reads roughly `100% ÷ logical processors`.

If processor clocks cannot be validated, overall and per-core utilization fall back to independent idle counts and total processor time, and processes fall back to CPU time deltas.

Total CPU utilization, per-logical-processor utilization, and kernel times cover all processor groups. Kernel time and total utilization come from the same sampling interval, scaled by that interval's processor time and capped by total utilization. Missing per-core samples leave gaps in the curve.

#### CPU Clock Speed

Readings include overall and per-logical-processor speed plus per-core actual clock, effective clock, multiplier, and C0 residency; supported Intel models also show Ring clock, multiplier, and clock limits. Clocks and idle states map to logical processors by NUMA node and node-local index.

Overall CPU speed and logical-processor speeds usually use the same raw counters as Windows 10 Task Manager, computed between consecutive samples with standard permissions.

On Intel hybrid processors with Kernel sensors enabled, Argus prefers active-time frequency. Cores with active residency below 0.5% or without a valid effective clock use the actual frequency from the same read instead. Sibling threads of the same physical core share the reading. When a core has neither reading, or the core topology does not match, the whole set falls back to Windows readings.

Fallbacks when direct readings are missing:

- Estimate from each logical processor's nominal clock and live performance percentage.
- When Kernel sensors are enabled, fill missing entries from the corresponding physical core clock.
- When overall speed is missing, average complete logical-processor readings.
- Display "—" on the Performance page if speed remains unavailable.

Effective clock on the Details subpage is calculated separately from APERF deltas, with per-core effective clock and C0 averaged across sibling SMT threads; baselines reset after sleep or counter resets.

#### Core Types

When Windows reports multiple efficiency classes, the highest class is treated as performance cores and the rest as efficiency cores. When Windows places all cores of an Intel hybrid CPU in one class, Argus reads each physical core's type with standard permissions so the Logical processors view can distinguish and filter P-cores and E-cores.

Intel Core Ultra low-power efficiency cores (LP E-cores) are distinguished from standard E-cores by L3 cache coverage. All 4 efficiency cores on Core Ultra 200V series processors are labeled LP E-cores.

#### CPU Temperature

CPU temperature comes from internal processor sensors and requires **Settings → Permissions → Kernel sensors**; when disabled or unavailable, status labels and action links appear as described in [Hints when readings are missing](settings/kernel-sensors.md#hints-when-readings-are-missing). The Performance page labels the active source, and the temperature curve records whichever reading each sample used: package temperature first, then highest core temperature.

On AMD Ryzen and Threadripper, brief misses in package, Tctl, or CCD temperatures hold their last valid reading for up to 3 seconds; in the tray or when minimized, the sampling interval is longer, and a single miss still keeps the previous reading.

If the source or hottest core changes, existing curve history is preserved; missing readings leave gaps in the curve while keeping earlier history until it scrolls out of range.

#### CPU Power

Argus [pauses sampling](settings/data.md#refresh-intervals) while the system suspends, pausing earlier when the display turns off on Modern Standby PCs. On resume, Windows energy meters need to rebuild their baselines, during which those power readings may briefly show as missing.

The Overview prefers package power and falls back to core power. CPU Details plots package and core power separately, while integrated GPU power appears on the GPU page. Sleep and abnormal energy deltas reset baselines, and 0 W readings are distinguished from missing data.

On ARM64 PCs (such as Snapdragon) without RAPL package/core meters, Argus reads Windows power meters following Microsoft's [rail naming convention](https://learn.microsoft.com/windows-hardware/drivers/powermeter/rail_naming):

- A meter named `CPU` is used as core power, falling back to the sum of `CPU_*` meters.
- Other meters such as `GPU` and `NPU` are not yet mapped to devices.

#### Kernel Sensor Readings

Intel DTS provides core temperatures, thermal headroom, and throttling status; AMD reads per-core temperatures from exact SMU table versions. SVI2/SVI3 telemetry voltage and requested VID are labeled separately, and core sensors shared by SMT threads are counted once.

AMD extended telemetry from exact-matched SMU tables includes core, SoC, and Misc voltages/VIDs/currents/VRM temperatures, FCLK/UCLK/MCLK, VDDP/VDDG, I/O die, and L3 temperatures. Rail power is computed by multiplying voltage and current from the same snapshot.

**Internal sensors** on the Performance page groups readings by Power, Voltage, Clocks, and Temperatures, with **Per-core readings** listed separately (hover for source). When a thermal limit is detected, it also appears on CPU Overview.

#### Motherboard Sensors

Motherboard sensors display fan speeds by hardware channel number on Nuvoton NCT6779 / NCT679x and ITE IT8728F chips (ITE chips read fan speeds only). ROG STRIX X670E-A / NCT6799D also exposes +5 V, +12 V, +3.3 V, AVCC, standby voltage, enabled battery voltage, and motherboard/VRM temperatures.

Unknown motherboards never guess voltage dividers or header wiring, and never label unverified channels as CPU or pump headers.

Intel platforms also display chipset (PCH) temperature: the read-only IntelPCHThermal module selects the register for the chipset model, and Argus converts according to the returned register type, omitting values outside 1–125 °C.

#### Field Retention on Details

CPU Details retains sensor fields, core rows, and columns detected during the current enabled session, showing "—" during brief misses; disabling Kernel sensors or changing processor identity rediscovers available fields. For mini-chart layout rules, see [Logical processors view](performance.md#logical-processors-view).

### Disk

Sources for disk metrics:

| Metric | Source | Notes |
| --- | --- | --- |
| Disk | Storage IOCTLs | Active time, read/write rates, response time, model, capacity, SSD/HDD type, volumes, and temperature; see [Disk temperature](#disk-temperature) |
| Disk details | Storage properties, failure prediction, NVMe protocol queries, PnP device tree; existing privileged service adds read-only ATA/SAT/SCSI queries | Device identity, health status, and SMART attributes; see [Disk details](#disk-details) |
| Per-process disk read/write | `PROCESS_DISK_COUNTERS` | Disk byte rates keyed by PID, creation time, and sample time; see [Per-process disk read and write](#per-process-disk-read-and-write) |

#### Disk Temperature

Argus displays temperature for NVMe, SATA, and ATA drives managed by Windows inbox storage drivers whenever the drive reports it. Drives behind vendor storage drivers (Intel RST/VMD, vendor NVMe, or RAID drivers) and drives on USB, SCSI, or SAS buses are not queried for temperature; see [Storage driver restrictions](../architecture/core/hardware.md#storage-driver-restrictions).

When an NVMe disk does not answer Windows' temperature query, Argus reads the temperature and warning temperature from its health log instead, matching the readings in disk details.

Spun-down or powered-off disks are not queried until active again. Mechanical HDDs refresh temperature only after I/O activity, holding the last reading while idle so Windows can spin them down according to power settings.

#### Disk List and Volume Counters

When discovering disks, if Windows reports a drive in a low-power state, Argus defers querying its capacity so it does not spin up the drive—showing "—" until the drive wakes, while continuing to update read/write rates from available performance counters.

The disk list is built independently of performance counters by combining device interfaces, physical disk numbers, and volume mappings. When a driver does not expose performance counters, the disk remains listed with readable model, capacity, volumes, and temperature while active time, read/write rates, and response time show "—" (Details remains accessible), rebuilding rate baselines once counters return.

Empty removable card readers without media are excluded. When any disk has missing throughput counters, total disk throughput in the overview band stays unknown.

If physical disk performance counters are unavailable, Argus tries reading counters from mounted volumes unambiguously belonging to that disk and labels the source on the Performance page:

- A single volume provides active time, read/write rates, and response time.
- Multiple volumes sum read/write rates, weight response time by operation count, and leave active time blank.
- Multiple drive letters pointing to the same volume are counted once, and spanned/multi-disk volumes are excluded from this fallback.

Volume counters cover I/O on those mounted volumes only, excluding unmounted partitions and raw physical disk access; if volume counters are also unreadable, metrics remain "—". Baselines reset whenever the source, volume set, or counters change.

#### Device Removal

When Windows sends a device removal request for a disk, Argus closes its device handles and pauses polling and rescanning; if ejection is canceled, polling resumes with fresh rate baselines. This also covers external USB drives reported by their driver as fixed disks.

Removed devices leave the list and reappear on a later scan when reconnected. For drivers without removal notifications, handles are closed immediately after each query.

#### Disk Details

Serial numbers prefer vendor serial numbers. Details by drive type:

- NVMe: Health log and PCIe link speed, supporting standard controller-level and device-level query fallbacks. Drives under vendor storage drivers do not receive NVMe protocol queries.
- ATA/SATA HDDs and SSDs, and SAT-capable USB/RAID bridges: Identity, SMART attributes and thresholds, ATA standard, SATA link, PATA UDMA mode, reported features, and spindle RPM.
- Supported SATA SSDs: Model-specific remaining life, cumulative host reads/writes, power-on stats, and unexpected power losses.
- HDDs: Power-on, start/stop, load cycle, sector anomalies, and interface CRC counts.
- SCSI/SAS: Health status, temperature, and read/write error counts.
- USB disks: Queries negotiated speed from the parent hub port without requesting read/write access (no administrator rights required). USB 3.2 links at 10 Gbps and above distinguish Gen 2, Gen 1×2, and Gen 2×2 from per-lane rate and lane count, falling back to `10 Gbps+` when the hub driver omits lane info.
- Thunderbolt and USB4 enclosures: NVMe drives connected over PCIe tunneling are read as PCIe devices and labeled with **External link** (transfer mode reflects the internal enclosure PCIe link rather than cable speed; when plugged into a standard USB port, the enclosure connects over USB and appears as a USB disk).
- NVMe drives in USB enclosures: Reads NVMe identity and health logs via bridge-specific pass-through commands on Realtek RTL9210 / 9211 / 9220, JMicron JMS583 / 581, and ASMedia ASM2362 / 2364 / 2464 bridges (plus select branded portable SSDs built on them). Commands are sent only to USB devices matching the verified device table; unlisted devices continue reading via SAT.

Supported SATA SSD and HDD models, units, and the USB bridge table are documented in [Disk details interface](../architecture/core/disk-details.md). Extended queries require a running, protocol-compatible privileged service plus drive and driver support; remaining proprietary protocols are tracked in the [Roadmap](../roadmap.md). For UI presentation and automatic read-pause rules, see [Disk details](performance.md#disk-details).

#### Per-Process Disk Read and Write

Windows 11 24H2 and later prefer standard process queries; earlier versions read via the privileged service or administrator permissions. Unavailable readings show "—" while measured idle values show "0".

### GPU and NPU

Sources for GPU and NPU metrics:

| Metric | Source | Notes |
| --- | --- | --- |
| GPU | D3DKMT, PnP driver properties, DXGI queries; AMD ADL2, Intel IGCL, NVIDIA NVML | Engine utilization, VRAM, temperature, clocks, and driver info; see [GPU readings](#gpu-readings) |
| GPU power (watts) | NVIDIA NVML, AMD ADL2, Intel IGCL | Board or chip power; see [GPU power](#gpu-power) |
| NPU | DXCore (`DXCORE_HARDWARE_TYPE_ATTRIBUTE_NPU`) and D3DKMT node timing | Performance page shows each hardware NPU adapter's name, busiest node utilization, and curve; idle shows 0%, missing shows "—" |
| Per-process GPU | `GPU Engine` and `GPU Process Memory` performance counters (same source as Task Manager) | Per-engine utilization and GPU memory for every process with standard permissions |

#### GPU Readings

GPU telemetry combines D3DKMT, per-process engine counters, PnP driver properties, DXGI/Direct3D capability queries, and AMD ADL2 / Intel IGCL telemetry, with NVIDIA NVML supplementing core utilization.

Metrics include per-engine utilization, dedicated/shared VRAM, temperature, core/memory clocks, driver version, driver date (from device INF), DirectX API version, and Feature Level (FL). Multi-GPU numbering matches Windows Task Manager; static properties are read and cached at enumeration.

When the driver enables [NVIDIA Smooth Motion](settings/animation.md#hardware-acceleration) for Argus, DirectX version and Feature Level on NVIDIA GPUs temporarily show "—", while utilization, VRAM, and sensor readings continue collecting normally.

Overall GPU utilization takes the busiest engine combined with valid per-process engine counts and NVIDIA core utilization, labeling the active source in the UI (sources may differ in scope and sampling window).

Temperature, fan speed, clocks, and voltage appear when supported by the driver without hiding valid 0 MHz or 0 V readings; invalid disconnected fan sentinels (such as `65,535 RPM`) are suppressed, and NVIDIA does not report voltage. Some drivers report power as a percentage of power budget (% TDP).

**Performance → GPU → Details** displays fields according to the measurement points and windows reported by the driver, distinguishing zero values from missing data and separating idle clock policies from power or thermal limits:

- **AMD**: Hotspot, VRAM, GPU VR, VRAM VR, and SoC VR temperatures; fan speed ratio relative to maximum RPM; VRAM activity share; and limit reasons covering the last sampling interval.
- **Intel**: Effective clock, VRAM temperature and voltage, VR temperature, and VRAM read/write bandwidth (from direct driver readings or cumulative byte and device-time deltas).
- **NVIDIA**: Driver-reported VRAM temperature, clock policies, current PCIe generation and width, TX/RX rates (GPU-centric, averaged over 20 ms by the driver; link generation may drop in power-saving states), and device replay counter:
  - **Thermal headroom**: Degrees remaining before thermal throttling begins, as reported by the driver.
  - **Clock slowdown time**: Cumulative seconds since Argus started during which the driver reduced clocks due to power cap, thermal limit (driver or hardware), or hardware power brake—capturing brief throttling missed by point-in-time clock policies. Some drivers keep adding to the counters even when clock policies report no throttling and power is far below the cap, so Argus counts only periods for which the clock policy reported the corresponding reason on either the earlier or later sample; for periods where neither sample reported it, the increment is counted only if, after 30 accumulated seconds, it does not exceed half of that time. When the driver counter resets (such as on driver reload), the accumulated time is kept and counting continues from the new value.

#### Low-Power GPUs

When Windows powers down an idle GPU (such as a hybrid laptop's discrete GPU), Argus skips querying temperature, fan speed, clocks, voltage, and power so it does not wake the GPU. Those fields stay blank and **Power state** shows "Sleeping" on the Performance page, while utilization and VRAM continue working.

Maximum core clock is a static hardware capability and keeps its last read value; if the GPU is already powered down at launch, it appears after the first wake.

Telemetry updates immediately when a GPU wakes from sleep, every 20 seconds while powered on with no load, and on every sample while node or process engines are active.

#### GPU Power

NVML, ADL2, and IGCL load vendor libraries from System32 and match adapters by PCI bus, device, and function number:

- **NVML**: Provides board power and limits; when supported, GPU Details plots 1-second average power as a solid line and instantaneous power as a dashed line (or a solid line when only one is available).
- **AMD**: Discrete GPUs prefer board power and fall back to chip power. Integrated GPUs display only dedicated graphics-core power reported by the driver, showing only Windows `% TDP` when reliable watt readings are absent (such as on some Ryzen 7000/9000 integrated GPUs).
- **Intel IGCL**: Prefers microjoule energy and device-time deltas on a single GPU power domain plus active sustained power limits, falling back to supported GPU chip energy/time deltas when power domains are unavailable. Integrated GPUs do not use IGCL power; see [Intel GPUs](#intel-gpus).

The UI labels power-domain vs. chip sources separately and resets baselines after misses or counter resets.

### Battery, Memory, and Network

Sources for other devices:

| Metric | Source | Notes |
| --- | --- | --- |
| Battery | Battery class driver (same API behind `powercfg /batteryreport`) | Charge level, charge/discharge power, voltage, design / full charge capacity, health, cycle count |
| Memory modules | SMBIOS | Speed, slots, form factor, DDR generation, and [memory module parameters](#memory-module-parameters) |
| Network | Interface table and adapter addresses | Throughput, IP addresses |
| Per-process network | Kernel network events (ETW provider `Microsoft-Windows-Kernel-Network`, same source as Resource Monitor) | TCP and UDP bytes sent and received |

#### Per-Process Network Rates

Per-process network rates use a ~1-second aggregation window, reusing the latest completed measurement during 0.5-second refreshes and dropping to zero when a full window has no traffic.

The per-process network ETW session can be started by an elevated Argus instance or an authorized privileged service; when neither is available, per-process network data is hidden.

#### Memory Module Parameters

**Performance → Memory → Details** lists modules from SMBIOS Type 17 records, preferring firmware device locators for slot names and numbering sequentially when missing or duplicated. Firmware may list soldered onboard memory or unpopulated unrouted slots; entries with unknown capacity remain in the installed view.

Speeds are shown in MT/s: configured speed and configured voltage reflect active firmware settings, while rated speed is module specification. Ranks gives the rank count, and data / total width show data bits vs. total bits including parity/ECC (active ECC operation must be verified separately).

**Live memory timings** come from currently programmed memory-controller registers in clock cycles (`MC` and `CH` for Intel controllers and channels, `UMC` for AMD memory controllers). `tCL`, `tRCD`, `tRP`, and `tRAS` represent CAS latency, RAS-to-CAS delay, row precharge time, and minimum row active time (`tRCDRD` and `tRCDWR` split when read/write delays differ), with additional timings shown as supported; see [Hardware collection](../architecture/core/hardware.md).

**Memory temperatures** come from DDR4 TSOD or DDR5 SPD5118 sensors. Because sensor addresses have no universal mapping to SMBIOS slot numbers, temperatures are listed by sensor type and address. When memory is soldered onboard, lacks thermal sensors, has thermal polling disabled by firmware, or sits on an inaccessible bus, firmware slot details remain available.

Intel server and HEDT platforms (X99, X299, W790, and the corresponding Xeons) do not provide memory temperatures: on these platforms the DIMM temperature sensors connect to the processor's memory controller, and Argus does not read that bus.

When other monitoring software briefly holds the bus or a single read fails, each DIMM keeps its last reading from within 10 seconds. After more than 10 seconds of consecutive failures, Argus releases the bus and searches for sensors again 1 minute later.

## System Compatibility

Both installed and portable builds support Windows 10 22H2 (build 19045) and later on x64 and ARM64—including Windows 11—and require a DirectX 11-capable GPU and driver. Full feature verification uses Windows 10 22H2 as the baseline, while dedicated CPU collection verification also covers Windows 10 LTSC 2019 (17763) and 21H2.

Verified x64 systems for CPU utilization accounting include Windows 10 LTSC 2019 (17763), 21H2, 22H2, and Windows 11 21H2, 22H2, 23H2, 24H2, 25H2, and 26H2. Overall, per-logical-processor, and per-process utilization all work with standard permissions.

Feature differences between Windows 10 and Windows 11:

| Feature | Windows 10 22H2 | Windows 11 |
| --- | --- | --- |
| Processes, Performance, Services, Startup, Connections, and History UI | Supported; admin actions follow account permissions or privileged service authorization | Same |
| Per-process disk read/write | Requires authorized privileged service or administrator | Standard permissions supported on 24H2+; earlier builds require privileged service or administrator |
| Per-process network traffic | Requires authorized privileged service or administrator | Same |
| Kernel sensors | Supported x86_64 hardware; requires authorized privileged service and PawnIO 2.2.0+ | Same |
| Window backdrop | Solid theme-matched background | Mica on 22H2+; solid background on 21H2 |

ARM64 systems use standard Windows APIs and the privileged service without a Kernel sensors toggle. For enabling Kernel sensors and driver preparation, see [Kernel sensors](settings/kernel-sensors.md).

## Consumer Hardware Compatibility

Argus targets consumer hardware released since 2010, selecting collection methods based on interface capabilities and processor generation.

Collection methods by product family (boundaries and exceptions follow below):

| Product family | Collection method | Notes |
| --- | --- | --- |
| Intel Core / Pentium / Celeron / Atom | DTS, package temperature, and RAPL MSRs | Requested VID enabled only for explicitly encoded models; see [Intel processors](#intel-processors) |
| AMD Phenom II / Athlon / FX / A-series and early APUs | PCI/SMU thermal interfaces and COFVID | Legacy Tctl labeled "Control temperature (Tctl)"; see [Early AMD processors](#early-amd-processors) |
| AMD Ryzen / Threadripper, including Ryzen 9 9950X | SMN temperatures, per-core & package energy, APERF/MPERF, and SMU tables | Per-core fields require mapping to verified SMU slots; see [AMD Ryzen and Threadripper](#amd-ryzen-and-threadripper) |
| AMD Radeon / integrated GPUs | ADL2 PMLog, falling back to Overdrive 6/5 | See [AMD GPUs](#amd-gpus) |
| Intel HD / UHD / Iris / Arc | D3DKMT and IGCL; Comet Lake S/H adds IntelMCHBAR module | See [Intel GPUs](#intel-gpus) |

### Intel Processors

Supported Family 6 processors use DTS, package temperature, and RAPL MSRs. Argus validates temperature valid bits and TjMax, accounts for distinct Atom energy units, and exposes requested VID only on models with verified encodings.

Client processors from Skylake through Raptor Lake also read the core performance limit reasons MSR `0x64F`, breaking down PL1, PL2, turbo ratio limit, turbo transition attenuation, VR thermal alert, current (VR TDC), running average thermal limit, residency state regulation, and other limits per the Intel SDM (with PL1 and PL2 replacing generic package thermal power-limit flags). Other models whose bit definitions are unverified display thermal status only.

Ring and graphics domain limit reasons, hardware core/package C-state counters, laptop EC fans, and VRM controller telemetry are never fabricated from estimates.

### Early AMD Processors

Family 10h–16h processors use their module's PCI/SMU thermal interface and COFVID, labeling legacy Tctl as "Control temperature (Tctl)" to reflect its control purpose.

### AMD Ryzen and Threadripper

Family 17h–1Ah processors use SMN temperatures, per-core and package energy, APERF/MPERF, and SMU tables. Zen 4 and Zen 5 supply voltages are read from SVI3 telemetry fields.

Supported Ryzen and Threadripper models read power rails, PPT/TDC/EDC limits, and per-core metrics from exact-matched SMU table versions; models with disabled cores inside a CCD (such as 6-core or 12-core configurations) automatically skip disabled SMU slots so inactive slots are never reported as real cores. Unknown table versions keep basic MSR/SMN readings without guessing from neighboring table versions. For the exact SMU version list and bitmap implementation, see [Hardware collection](../architecture/core/hardware.md) and [Privileged service](../architecture/privileged-service.md).

### AMD GPUs

AMD GPUs use ADL2 PMLog: discrete GPUs fall back to Overdrive 6 for chip power while integrated GPUs use PMLog graphics-core readings, and Overdrive 5 supplements temperature, clocks, and voltage when needed. Older drivers or models without these APIs keep D3DKMT data.

### Intel GPUs

Intel HD, UHD, Iris, and Arc GPUs build on D3DKMT and add temperature, clocks, voltage, and power via IGCL according to each field's support flags. IGCL does not support 10th-generation Core.

IGCL telemetry such as temperature does not require a power domain, and multiple unlabeled power domains are never summed. Unexposed fields stay unavailable rather than substituting CPU temperature or package power for integrated GPU telemetry.

Because integrated GPUs share the processor package with CPU cores, IGCL's reported GPU chip energy covers the entire package including CPU cores (matching RAPL package energy on 13th-generation Core) and its power domain scope is unlabeled, so integrated GPUs never use IGCL power. On single-socket Intel processors, integrated GPU power comes from RAPL PP1—read directly when Kernel sensors are enabled, or via Windows Energy Meter otherwise, and left blank when neither is available.

### Comet Lake Integrated Graphics

On single-socket 10th-generation Intel Core (Comet Lake S/H, such as UHD 630) with Kernel sensors enabled, the IntelMCHBAR module reads GT temperature, clocks, requested VID, GT/media activity, and performance limit status, while integrated GPU power uses RAPL PP1 (falling back to Windows counters).

During RC6 sleep or slice power-gating, current clock may show a valid 0 MHz; min/max operating clocks reflect hardware capability bounds, and shared memory clock corresponds to roughly half the DDR transfer rate. For register definitions and scaling details, see [Privileged service](../architecture/privileged-service.md).

### Polling and Retries

AMD and Intel vendor SDKs poll on dedicated threads while the UI and main sampler read time-bounded caches. When Kernel sensors are disabled or go unread for 65 consecutive seconds, the privileged service releases module handles while leaving the shared PawnIO driver installed.

Transient D3DKMT performance query and IGCL telemetry failures retry every 5 seconds without carrying forward stale readings (except maximum core clock). Available telemetry depends on GPU model and driver APIs; older Intel integrated GPUs may require dedicated hardware monitoring interfaces for some metrics.

## References

Documentation for the underlying collection interfaces:

- [Intel IGCL](https://github.com/intel/drivers.gpu.control-library)
- [AMD ADL](https://github.com/GPUOpen-LibrariesAndSDKs/display-library)
- [PawnIO Modules](https://github.com/namazso/PawnIO.Modules)
- [AMD Family 17h OSRR](https://www.amd.com/content/dam/amd/en/documents/processor-tech-docs/programmer-references/56255_OSRR.pdf)

For implementation details, see [Hardware collection](../architecture/core/hardware.md).
