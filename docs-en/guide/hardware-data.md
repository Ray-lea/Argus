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
| CPU throttle status | Intel `IA32_THERM_STATUS` and package thermal status MSRs | Thermal, PROCHOT, critical temperature, power, and supported current/cross-domain limits; active and sticky log bits are shown separately without clearing logs |
| CPU temperature | Internal processor sensors (PawnIO) | Requires Kernel sensors; prefers package temperature, falling back to highest core temperature |
| CPU power | Windows `Energy Meter`, RAPL / AMD energy counters via Kernel sensors | Package and core power; see [CPU power](#cpu-power) |
| Per-core temperature, CPU voltage | Fixed PawnIO CPU/SMU modules via privileged service | Intel DTS and AMD SMU table readings; see [Kernel sensor readings](#kernel-sensor-readings) |
| Power and limits | Intel RAPL; AMD energy counters and SMU tables | Intel power, PL1/PL2, TDP, and TjMax; AMD per-core power plus SMU PPT/TDC/EDC and thermal limit |
| AMD extended telemetry | SMU tables matched by exact version | Voltage rails, memory and I/O die telemetry; see [Kernel sensor readings](#kernel-sensor-readings) |
| Motherboard sensors | Nuvoton NCT6779 / NCT679x | Fan speeds labeled by hardware channel number; see [Motherboard sensors](#motherboard-sensors) |

#### CPU Utilization

Overall and per-logical-processor utilization is computed from clock cycles not consumed by the idle thread: brief bursts between timer interrupts count as active, while idle loops count as idle. Averages match Windows 11 24H2+ Task Manager and Performance Monitor `% Processor Time` with smoother second-by-second readings. Windows 10 and Windows 11 23H2 Task Manager scale by frequency (`Processor Utility`), reporting higher numbers during boost.

Per-process utilization is normalized to total logical processor capacity: one thread saturating one logical processor reads roughly `100% ÷ logical processors`.

If processor clocks cannot be validated, overall and per-core utilization fall back to independent idle counts and total processor time, and processes fall back to CPU time deltas.

Total CPU utilization, per-logical-processor utilization, and kernel times cover all processor groups. Kernel time and total utilization come from the same sampling interval, scaled by that interval's processor time and capped by total utilization. Missing per-core samples leave gaps in the curve.

#### CPU Clock Speed

Readings include overall and per-logical-processor speed plus per-core actual clock, effective clock, multiplier, and C0 residency; supported Intel models also show Ring clock, multiplier, and clock limits. Clocks and idle states map to logical processors by NUMA node and node-local index.

Overall CPU speed and logical-processor speeds prefer the same raw counters as Windows 10 Task Manager, computed between consecutive samples with standard permissions. Fallbacks when direct readings are missing:

- Estimate from each logical processor's nominal clock and live performance percentage.
- When Kernel sensors are enabled, fill missing entries from the corresponding physical core clock.
- When overall speed is missing, average complete logical-processor readings.
- Display "—" on the Performance page if speed remains unavailable.

Effective clock on the Details subpage is calculated separately from APERF deltas, with per-core effective clock and C0 averaged across sibling SMT threads; baselines reset after sleep or counter resets.

#### Core Types

When Windows reports multiple efficiency classes, the highest class is treated as performance cores and the rest as efficiency cores. When Windows places all cores of an Intel hybrid CPU in one class, Argus reads each physical core's type with standard permissions so the Logical processors view can distinguish and filter P-cores and E-cores.

Intel Core Ultra low-power efficiency cores (LP E-cores) are distinguished from standard E-cores by L3 cache coverage. All 4 efficiency cores on Core Ultra 200V series processors are labeled LP E-cores.

#### CPU Temperature

CPU temperature comes from internal processor sensors and requires **Settings → Permissions → Kernel sensors**. The Performance page labels the active source, and the temperature curve records whichever reading each sample used: package temperature first, then highest core temperature.

On AMD Ryzen and Threadripper, brief misses in package, Tctl, or CCD temperatures hold their last valid reading for up to 3 seconds.

If the source or hottest core changes, existing curve history is preserved; missing readings leave gaps in the curve while keeping earlier history until it scrolls out of range.

#### CPU Power

The Overview prefers package power and falls back to core power. CPU Details plots package and core power separately, while integrated GPU power appears on the GPU page. Sleep and abnormal energy deltas reset baselines, and 0 W readings are distinguished from missing data.

On ARM64 PCs (such as Snapdragon) without RAPL package/core meters, Argus reads Windows power meters following Microsoft's [rail naming convention](https://learn.microsoft.com/windows-hardware/drivers/powermeter/rail_naming):

- A meter named `CPU` is used as core power, falling back to the sum of `CPU_*` meters.
- Other meters such as `GPU` and `NPU` are not yet mapped to devices.

#### Kernel Sensor Readings

Intel DTS provides core temperatures, thermal headroom, and throttling status; AMD reads per-core temperatures from exact SMU table versions. SVI2/SVI3 telemetry voltage and requested VID are labeled separately, and core sensors shared by SMT threads are counted once.

AMD extended telemetry from exact-matched SMU tables includes core, SoC, and Misc voltages/VIDs/currents/VRM temperatures, FCLK/UCLK/MCLK, VDDP/VDDG, I/O die, and L3 temperatures. Rail power is computed by multiplying voltage and current from the same snapshot.

**Internal sensors** on the Performance page groups readings by Power, Voltage, Clock, and Temperature, with **Per-core readings** listed separately (hover for source). When a thermal limit is detected, it also appears on CPU Overview.

#### Motherboard Sensors

Motherboard sensors display fan speeds by hardware channel number. ROG STRIX X670E-A / NCT6799D also exposes +5 V, +12 V, +3.3 V, AVCC, standby voltage, enabled battery voltage, and motherboard/VRM temperatures.

Unknown motherboards never guess voltage dividers or header wiring, and never label unverified channels as CPU or pump headers.

#### Details Subpage and Logical Processors View

CPU Details retains sensor fields, core rows, and columns detected during the current enabled session, showing "—" during brief misses and updating when values return; disabling Kernel sensors or changing processor identity rediscovers available fields.

The top of each logical-processor mini-chart represents 100%, with core type, index, and clock above on the left and current utilization on the right.

Grid rows and columns adapt to available space while keeping proportions close to Windows Task Manager (avoiding flat wide strips and resisting flicker near breakpoints). As space tightens, mini-charts drop clock speed first and then hide the header row so the curve uses that height, moving omitted clock and utilization into hover tooltips. With interface animations on, header text fades in and out smoothly.

When live metrics and specifications leave less than ~300 px of height for mini-charts, mini-charts claim sufficient viewport height and live metrics and specifications move below for vertical scrolling.

### Disk

Sources for disk metrics:

| Metric | Source | Notes |
| --- | --- | --- |
| Disk | Storage IOCTLs | Active time, read/write rates, response time, model, capacity, SSD/HDD type, volumes, and temperature; see [Disk temperature](#disk-temperature) |
| Disk details | Storage properties, failure prediction, NVMe protocol queries, PnP device tree; existing privileged service adds read-only ATA/SAT/SCSI queries | Device identity, health status, and SMART attributes; see [Disk details](#disk-details) |
| Per-process disk read/write | `PROCESS_DISK_COUNTERS` | Disk byte rates keyed by PID, creation time, and sample time; see [Per-process disk read and write](#per-process-disk-read-and-write) |

#### Disk Temperature

Argus displays temperature for NVMe, SATA, and ATA drives managed by Windows inbox storage drivers whenever the drive reports it. Drives behind vendor storage drivers (Intel RST/VMD, vendor NVMe, or RAID drivers) and drives on USB, SCSI, or SAS buses are not queried for temperature; see [Storage driver restrictions](../architecture/core/hardware.md#storage-driver-restrictions).

Spun-down or powered-off disks are not queried until active again. Mechanical HDDs refresh temperature only after I/O activity, holding the last reading while idle so Windows can spin them down according to power settings.

#### Disk List and Volume Counters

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

Supported SATA SSD and HDD models and units are listed in [ATA health data](../architecture/core/disk-details.md#ata-health-data).

Details are read once when opening the Details subpage or clicking **Re-read**. If Argus exited abnormally after the previous read, opening Details skips automatic reading until you click manually; see [Disk details](performance.md#disk-details).

Extended queries require a running, protocol-compatible privileged service plus drive and driver support; vendor-specific bridge tunnels are tracked in the roadmap.

On the Disk Details page, healthy status, remaining life, normal temperature, and normal spare space use green with neutral tracks and threshold ticks. The remaining life bar matches the health badge color (yellow for Caution, red for Critical). Temperature turns yellow/red at the drive's warning/critical thresholds, and spare space turns red below its threshold.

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

Overall GPU utilization takes the busiest engine combined with valid per-process engine counts and NVIDIA core utilization, labeling the active source in the UI (sources may differ in scope and sampling window).

Temperature, fan speed, clocks, and voltage appear when supported by the driver without hiding valid 0 MHz or 0 V readings; invalid disconnected fan sentinels (such as `65,535 RPM`) are suppressed, and NVIDIA does not report voltage. Some drivers report power as a percentage of power budget (% TDP).

#### Low-Power GPUs

When Windows powers down an idle GPU (such as a hybrid laptop's discrete GPU), Argus skips querying temperature, fan speed, clocks, voltage, and power so it does not wake the GPU. Those fields stay blank and **Power state** shows "Asleep" on the Performance page, while utilization and VRAM continue working.

Maximum core clock is a static hardware capability and keeps its last read value; if the GPU is already powered down at launch, it appears after the first wake.

Telemetry updates immediately when a GPU wakes from sleep, every 20 seconds while powered on with no load, and on every sample while node or process engines are active.

#### GPU Power

NVML, ADL2, and IGCL load vendor libraries from System32 and match adapters by PCI bus, device, and function number:

- NVML provides board power and limits.
- ADL prefers board power and falls back to chip power; AMD percentage power-limit offsets are not converted to watts.
- IGCL prefers microjoule energy and device-time deltas on a single GPU power domain plus active sustained power limits, falling back to supported GPU chip energy/time deltas when power domains are unavailable.

The UI labels power-domain vs. chip sources separately and resets baselines after misses or counter resets.

### Battery, Memory, and Network

Sources for other devices:

| Metric | Source | Notes |
| --- | --- | --- |
| Battery | Battery class driver (same API behind `powercfg /batteryreport`) | Charge level, charge/discharge power, voltage, design / full charge capacity, health, cycle count |
| Memory modules | SMBIOS | Speed, slots, form factor, DDR generation |
| Network | Interface table and adapter addresses | Throughput, IP addresses |
| Per-process network | Kernel network events (ETW provider `Microsoft-Windows-Kernel-Network`, same source as Resource Monitor) | TCP and UDP bytes sent and received |

Per-process network rates use a ~1-second aggregation window, reusing the latest completed measurement during 0.5-second refreshes and dropping to zero when a full window has no traffic.

The per-process network ETW session can be started by an elevated Argus instance or an authorized privileged service; when neither is available, per-process network data is hidden.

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

ARM64 systems use standard Windows APIs and the privileged service; the Kernel sensors toggle is not shown.

Installing PawnIO, upgrading official 2.0.1/2.1.0 installations, and starting the driver are triggered only when you manually turn on Kernel sensors, requesting UAC when needed. Once enabled, the setting persists across app and Windows restarts via the privileged service. Specific temperature, voltage, and power fields depend on hardware and driver support; see [Kernel sensors](settings/kernel-sensors.md) for installation and troubleshooting.

## Consumer Hardware Compatibility

Argus targets consumer hardware released since 2010, selecting collection methods based on interface capabilities and processor generation. Sensor availability depends on drivers, virtualization, GPU configuration, OEM firmware, and OS security policies.

Collection methods by product family (details and boundaries follow below):

| Product family | Collection method | Notes |
| --- | --- | --- |
| Intel Core / Pentium / Celeron / Atom | DTS, package temperature, and RAPL MSRs | Requested VID enabled only for explicitly encoded models; see [Intel processors](#intel-processors) |
| AMD Phenom II / Athlon / FX / A-series and early APUs | PCI/SMU thermal interfaces and COFVID | Legacy Tctl labeled "Control temp"; see [Early AMD processors](#early-amd-processors) |
| AMD Ryzen / Threadripper, including Ryzen 9 9950X | SMN temperatures, per-core & package energy, APERF/MPERF, and SMU tables | Per-core fields require mapping to verified SMU slots; see [AMD Ryzen and Threadripper](#amd-ryzen-and-threadripper) |
| AMD Radeon / integrated GPUs | ADL2 PMLog, falling back to Overdrive 6/5 | See [AMD GPUs](#amd-gpus) |
| Intel HD / UHD / Iris / Arc | D3DKMT and IGCL; Comet Lake S/H adds IntelMCHBAR module | See [Intel GPUs](#intel-gpus) |

### Intel Processors

Supported Family 6 processors use DTS, package temperature, and RAPL MSRs. Argus validates temperature valid bits and TjMax, accounts for distinct Atom energy units, and exposes requested VID only on models with verified encodings.

Current official PawnIO Intel modules do not expose full performance-limit-reason registers or hardware core/package C-state counters. Accordingly, Intel shows permitted thermal status, power/current limits, and Windows idle buckets; fine-grained PL1/PL2 reasons, native package C6/C10, laptop EC fans, and VRM telemetry are never fabricated by estimates.

### Early AMD Processors

Family 10h–16h processors use their module's PCI/SMU thermal interface and COFVID, labeling legacy Tctl as "Control temp" to reflect its control purpose.

### AMD Ryzen and Threadripper

Family 17h–1Ah processors use SMN temperatures, per-core and package energy, APERF/MPERF, and SMU tables. Zen 4 and Zen 5 supply voltages are read from SVI3 telemetry fields.

Granite Ridge `0x00620205` (dual CCD, 16 core slots), `0x00620105` (single CCD, 8 slots), and single-CCD Raphael `0x00540104` (8 slots) each use their own layout. Models of any core count read PPT/TDC current values, PPT/TDC/EDC limits, clocks, and supply voltages; per-core temperature, voltage, and C0/C1/CC6 are shown only when every core maps cleanly to a verified SMU slot.

`0x00380905` provides per-core temperatures, voltages, and residencies on 6-core Vermeer.

On AMD `0x00620205`, SoC target voltage is explicitly labeled as a target rather than substituting for SVI3 telemetry voltage, and unverified fields are never shown as VID limits. PPT/TDC/EDC limits reflect live firmware settings, and UCLK/MCLK reflect actual memory dividers rather than nominal defaults.

#### Disabled Core Mapping

On 6-core Vermeer and Raphael/Granite Ridge CPUs with disabled cores inside a CCD (such as Ryzen 5 7500F or 12-core Ryzen 9 9900X3D), Argus reads fixed CCD/core disable bitmaps via the existing PawnIO module, validating core counts and CoreIds per CCD to skip disabled SMU slots. If the bitmap is missing or inconsistent, per-core fields remain unknown and retry while package-level readings continue working.

CCD/core disable bitmaps for Vermeer, Raphael, and Granite Ridge follow [ZenStates-Core's fixed register layout](https://github.com/irusanov/ZenStates-Core/blob/869b7e82572337e5a673e92230edc92bddf0e44b/Cpu.cs#L251), read-only via the signed module.

Because CoreIds may be contiguous within a CCD while the SMU table still reserves slots for disabled cores, zero voltage and 100% CC6 from disabled slots are never attributed to active cores. When all 8 cores in a CCD are enabled, CoreId equals slot index and no bitmap read is needed.

#### SMU Layout Table

The SMU layout table covers 73 exact versions compiled from pinned commits of ZenStates-Core, SMUDebugTool, LibreHardwareMonitor, GNR-SMU, RyzenAdj, and TuxTimings, excluding unverified candidate fields. On APUs, transient SMU table-update refusals wait briefly and retry once.

`0x00620205` does not reuse `0x00621202`'s header or power layout, never treats FIT fields as live clocks, and omits unverified live EDC and VRM/L3 candidates.

Unknown table versions still provide basic MSR/SMN readings and display the table version for identification without guessing from neighboring versions. Large Threadripper tables read only the first 4 KiB page permitted by the signed module.

### AMD GPUs

AMD Radeon discrete and integrated GPUs use ADL2 PMLog, falling back to Overdrive 6 for power and Overdrive 5 for temperature, clocks, and voltage when PMLog is absent. Older drivers or models without these APIs keep D3DKMT data.

### Intel GPUs

Intel HD, UHD, Iris, and Arc GPUs build on D3DKMT and add temperature, clocks, voltage, and power via IGCL according to each field's support flags. IGCL does not support 10th-generation Core.

IGCL telemetry such as temperature does not require a power domain, and multiple unlabeled power domains are never summed. Unexposed fields stay unavailable rather than substituting CPU temperature or package power for integrated GPU telemetry.

### Comet Lake Integrated Graphics

On single-socket Comet Lake S/H (Family 6, Model A5h, such as i7-10700K / UHD 630) with Kernel sensors enabled, the fixed IntelMCHBAR module reads GT temperature, clock, and requested VID, and RAPL PP1 power maps to the integrated GPU by hardware identity.

Comet Lake slice clocks can drop to 0 MHz during RC6 sleep or slice power-gating, and the GPU page preserves valid 0 MHz readings. Current clock is derived from register multipliers and nominal step size, while min/max clocks reflect hardware capability bounds. Shared memory clock converts from controller configuration to DCLK (DDR transfer rate is roughly double) using the nominal reference clock.

GT/media activity comes from hardware counters without overwriting Windows engine curves. Integrated GPU power prefers valid direct RAPL PP1 deltas from the service and falls back to Windows counters when unavailable; both power and activity reflect their respective sampling windows, and asynchronous service caching can trail by one refresh cycle.

Performance limit indicators display verified states with tooltips for active and sticky log bits, without fabricating undocumented voltage limits.

Register layout reference: [10th Generation Intel Core Processor Datasheet, 615212-003](https://cdrdv2-public.intel.com/615212/615212-003.pdf), sections 9.8, 9.9, 9.30–9.32, 9.36, 9.38, and 9.41.

### Polling and Retries

AMD and Intel vendor SDKs poll on dedicated threads while the UI and main sampler read time-bounded caches. When Kernel sensors are disabled or go unread for 15 consecutive seconds, the privileged service releases module handles while leaving the shared PawnIO driver installed.

Transient D3DKMT performance query and IGCL telemetry failures retry every 5 seconds without carrying forward stale readings (except maximum core clock). Available telemetry depends on GPU model and driver APIs; older Intel integrated GPUs may lack public telemetry for some fields.

## References

Documentation for the underlying collection interfaces:

- [Intel IGCL](https://github.com/intel/drivers.gpu.control-library)
- [AMD ADL](https://github.com/GPUOpen-LibrariesAndSDKs/display-library)
- [PawnIO Modules](https://github.com/namazso/PawnIO.Modules)
- [AMD Family 17h OSRR](https://www.amd.com/content/dam/amd/en/documents/processor-tech-docs/programmer-references/56255_OSRR.pdf)

For implementation details, see [Hardware collection](../architecture/core/hardware.md).
