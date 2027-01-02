# Reading kernel sensors

The privileged service reads processor, integrated GPU, memory and motherboard sensors through fixed PawnIO modules on x64, and reads processor temperature through exact ACPI thermal-zone objects on ARM64. This page covers module scope, ARM64 thermal-zone semantics, caches, counter baselines and hardware probe safeguards. See [Supported hardware](../../guide/hardware-support/supported.md) for models.

`SensorSnapshot {}` uses the same protocol version and token verification and rejects extra fields. The service returns fixed-schema temperature, voltage, current, power, clock, limit status, per-core readings, fan speeds, and motherboard sensor readings. Modules, registers, and IOCTLs are fixed server-side.

## ARM64 Processor Temperature

ARM64 has no embedded PawnIO processor modules. The privileged service reads the ACPI thermal-zone class `MSAcpi_ThermalZoneTemperature` through exact WMI object paths and accepts only PnP hardware IDs on the product whitelist (currently `QCOM0C5A`). Instances are discovered dynamically from present PnP devices; instance numbers are never hardcoded.

The service never enumerates that WMI class, never queries `ACPI\ThermalZone` devices, and never queries PDH `\Thermal Zone Information(*)`. Some firmware leaves low `_PSV` thresholds on generic ACPI zones; reading `_TMP` there can trigger the built-in passive throttling loop (issue #218).

Each instance is read individually for the current temperature, `PassiveTripPoint`, `CriticalTripPoint`, and `Active`. Valid `_PSV` values must be 70–125 °C, and valid `_CRT` values must be 60–125 °C and no lower than the current temperature. Only a valid `_PSV` or a validated `_CRT` marks a zone as thermal protection; `_SB.TZ99` (`_PSV = 378K`, `_CRT = 388K`) on `QCOM0C5A` is one.

The highest valid protection-zone temperature becomes `package_celsius`, and the lowest valid `_CRT` becomes `CriticalTripCelsius` ("Critical trip point (ACPI)"), never the Intel/AMD TjMax `ThermalLimitCelsius`. Zones explicitly marked inactive by `Active` are ignored; a `_CRT` below the current temperature is not a valid protection threshold. `_SB.TZ98` (the SoCTj fan-control zone, `_PSV = 0`, `_CRT = 0`, `_AC0 ≈ 323K`) has no protection threshold and contributes only its valid temperature as `SocCelsius`, never the package temperature limit. Only a device confirmed to expose no protection zone uses the fan-control zone as the package reading, without duplicating it into `SocCelsius` and without a critical limit; when a protection zone fails or its role is not yet known, package temperature stays missing rather than falling back to the fan-control reading.

A non-zero `_PSV` below the safe lower bound (70 °C) is logged as a diagnostic and that instance is added to a runtime ignore set so it is never polled again. High sentinel values above 125 °C are treated only as disabled passive thresholds, not as unsafe. Device enumeration lists only the ACPI enumerator and filters exact hardware IDs against the whitelist.

Per-core temperatures, voltage, effective clocks, and other fields without a data source stay absent. Physical-core entries are placeholders so the host can fill Windows clocks and idle classes. `CpuSensorSource::acpi` marks the source separately from x64 MSR/SMN/SMU/SVI sources; the marker remains on frames without a valid temperature so the host never presents missing ARM64 package readings as MSR.

The whitelist contains only devices whose `_PSV` values and zone roles were verified on hardware. Other Qualcomm HIDs seen on systems such as ASUS X2 (`QCOM0F5A`, `QCOM0F59`, `QCOM0FE7`) are not read. Adding an HID or supporting them dynamically requires verifying the firmware's `_PSV`, `_CRT`, and zone roles first. The whitelist matches hardware IDs only and cannot detect a low-`_PSV` change in another firmware revision of the same ID before the first read; the first read may still trigger one firmware throttling episode before runtime blocking, which remains a residual risk.

## PawnIO Modules

The build embeds nine signed binaries from PawnIO.Modules 0.2.12. Intel processors use `IntelMSR`, `IntelMCHBAR` and `IntelPCHThermal`. AMD processors use `AMDFamily10`, `AMDFamily17` and `RyzenSMU`. Motherboards and memory use `LpcIO`, `SmbusI801` and `SmbusPIIX4`. The [PawnIO modules directory](../../../crates/argus-service/vendor/pawnio) holds pinned SHA-256 digests, the upstream version, complete corresponding source and the LGPL license. The notices script also checks file digests.

CPU calls are limited to register reads and fixed SMU table locate, refresh, and read operations. Although `IntelMSR` since 0.2.12 permits writes to registers such as temperature targets and turbo/uncore ratio caps, the service invokes only its read entry points. `IntelPCHThermal` is read-only with no inputs—the module selects registers by chipset model, and the service converts readings by the returned register type. SMN and SMU accesses coordinate with other monitoring tools via `Global\Access_PCI`, waiting at most 20 ms. Other entry points exposed by the modules are never opened over IPC.

The service retains the last valid AMD SMN temperature per register. When the PCI lock times out or a reading is invalid, values under 3 seconds old remain usable. Older values can cover only the first consecutive read failure and must still fall within the counter baseline lifetime (`COUNTER_GAP`, 65 seconds). In the tray or when minimized, the host requests sensors at intervals of 5 seconds by default and up to 30 seconds. This allows a previous reading, usually over 3 seconds old, to cover one instance of bus contention with another monitor. Subtracting the model's offset from control temperature gives package temperature.

## Comet Lake Integrated GPU Registers

`IntelMCHBAR` integrated GPU reads run only on single-socket Comet Lake S/H (Family 6, Model A5h) following Intel 615212-003, reading only these fixed registers:

| Register | Content |
| --- | --- |
| `5948h` | Frequency and VID |
| `5980h` | GT temperature |
| `5998h` | Frequency capabilities |
| `5918h` | Shared memory clock |
| `5848h` | GT activity counter |
| `5858h` | Media activity counter |
| `5900h` | Limit status |

The service never substitutes CPU temperature for GPU temperature, never writes registers, never clears latched flags, and never wakes the GPU. Activity counters use the 24 MHz timebase specified in sections 9.8/9.9 divided by elapsed sample time, resetting baselines after failures, counter resets, or long gaps.

Integrated GPU fields return as optional `CpuSensors.integratedGpu` data. Older services omitting it are treated as unavailable without changing the request. The host matches readings by Intel vendor ID, PCI `0:2:0`, and sole matching adapter, never applying them to discrete GPUs or multi-socket systems.

## Comet Lake Integrated GPU Clocks and Power

The GPU page separates current clock fields from capability ranges. When the frequency field reads zero, both core clock and unslice clock display 0 MHz (RC6 sleep and slice gating can both produce zero). Current ratios convert using the nominal 16.666 MHz step from section 9.32, and capability ranges use the 50 MHz step from section 9.38.

In `5918h`, the QCLK ratio is `[6:0]` and reference select is bit 7. Configured memory clock displays `DCLK = QCLK / 2` per section 9.41, with DDR transfer rate at roughly twice DCLK. Because this layout has no confirmed measured base-clock source, `5F60h` is not read and other generations' `[9:2]`/bit 10 bitfields are not applied.

GT/media activity rates do not overwrite Windows engine utilization. Integrated GPU RAPL power prefers valid PP1 energy deltas read directly by the service, falling back to Windows counters when absent. Valid direct readings still take precedence when Windows reports zero, while native vendor readings keep their higher priority.

## Readings and Counter Baselines

**Kernel sensors** is off by default. On x64, the service opens an already-installed PawnIO device on the first request and the collection thread never installs or starts the driver; on ARM64 it never accesses PawnIO and only reads whitelisted Qualcomm ACPI thermal zones. On x64, module-load failures retry after 30 seconds—or immediately if driver presence or version changes—and modules are released after 65 seconds without requests.

Delta baselines for energy, APERF/MPERF, and integrated GPU activity counters stay valid across gaps up to 65 seconds. That 65-second window covers the host's longest background interval (30 seconds) missing one tick plus request jitter, so readings while minimized or in the tray still report power and effective clocks. Longer gaps (such as sleep) reset baselines.

During refreshes, a still-valid full snapshot is reused. Without one, `Pending` is returned while underlying `NoData` and error states pass through unchanged. GUI reads run on a dedicated thread so the sampling thread never waits on RPC.

## Memory Sensors

Protocol version 14 adds parameterless `MemorySnapshot {}`, reusing the same account and process verification. `memorySnapshotAvailable` in the CPU snapshot indicates that the service handles this request. Development services lacking the flag continue returning existing data while Memory details prompts to update. Once kernel sensors are enabled and the CPU snapshot is ready, the client requests memory readings alongside regular sampling at least 2 seconds apart, continuing across page switches and following background sampling intervals when minimized or in the tray.

A dedicated client thread collects replies. The result of each sampling request is collected on the next sample, and cached results stay valid for 5 seconds or three sampling intervals, whichever is longer. With a fixed 5 seconds, about half the results would expire at the tray's default 5-second interval. On the server, the first request spawns a dedicated reader thread that reuses snapshots within 1.5 seconds and releases modules only after 65 seconds without requests, the same as CPU sensors. At the 30-second background interval, the service therefore keeps the opened modules, the sensors already found, and the retry intervals, without reopening modules and rescanning the bus on every request. Timings and temperatures report independent statuses. The endpoint accepts only fixed requests, with modules, controllers, registers, and read/write direction fixed server-side.

Intel timings come from `IntelMCHBAR` and AMD timings from SMN reads via `AMDFamily17`, holding `Global\Access_PCI` during PCI configuration and AMD index accesses. For per-generation layouts and references, see [Memory controller](../core/hardware.md#memory-controller).

On X99, the primary timings of Xeon E5 v3 (Haswell-EP, Family 6 Model 3Fh) are stored in the extended PCI configuration space of each channel. After selecting a channel, both [Memtest86+](https://github.com/memtest86plus/memtest86plus/blob/627b565ace0023512776915846e2620b793132dc/system/imc/x86/intel_ep.c#L149-L162) and [CoreFreq](https://github.com/cyring/CoreFreq/blob/fb9fdb59616e16fdf1722594035b2d0708a59a03/x86_64/corefreqk.c#L6193-L6198) read offset `0x200`. When [IntelMCHBAR](https://github.com/namazso/PawnIO.Modules/blob/40a95f0c812b09f78e05b2d5aa4614cbcef67b0a/IntelMCHBAR.p#L177-L237) recognizes this model, it tries to locate a 32 KiB memory-mapped window through registers `0x48` and `0x4C` of `00:00.0`. Its read command accepts only offsets inside that window and cannot select the PCI function of a channel. Argus therefore reports live memory timings on this platform as unsupported.

The [Core i9-7940X](https://github.com/Ray-lea/Argus/issues/1124) on X299 (Skylake-X, Family 6 Model 55h) has the same limitation. The [channel configuration](https://github.com/torvalds/linux/blob/ec4bfec84a86f7dc056c3d44d7bf27e394e2c2d7/drivers/edac/skx_base.c#L78-L80) and the [primary timings](https://github.com/memtest86plus/memtest86plus/blob/627b565ace0023512776915846e2620b793132dc/system/imc/x86/intel_ep.c#L71-L74) belong to different PCI functions. CPU package temperature and energy come from MSRs and do not depend on memory timings.

`SmbusI801` and `SmbusPIIX4` transfers are restricted to identity, configuration, and temperature registers on DDR4 and DDR5 sensors, waiting at most 10 ms on `Global\Access_SMBUS.HTP.Method` before access. On AMD systems only the primary port is read, skipping secondary ports. The driver modules manage temporary bus-controller access state internally. The service never switches SPD pages, enables sensors, or writes to DIMMs.

Intel server and HEDT platforms (X99, X299, W790, and the corresponding Xeons) do not scan for DIMM sensors: on these platforms the DIMMs sit on the processor memory controller's own SMBus and cannot be found on the chipset bus.

After an initial discovery pass, only recognized addresses are polled, re-probing every 60 seconds and adding newly recognized addresses. When a full scan recognizes no sensors, the temperature status is Unsupported. When the bus is busy, the port is not the primary port, or a read fails, each address keeps its last reading from within 10 seconds. After 10 seconds of consecutive failures the bus is closed and rediscovered 60 seconds later.

## Processor Coverage

Both vendors support up to 256 logical processors per pass. The AMD collection thread sets and restores affinity per processor group within a 500 ms loop budget, reading node 0 on single-socket systems only without guessing unknown CCD or voltage layouts.

On single-socket Intel systems, package temperature, power, power limits, and Ring metrics are read by a dedicated thread pinned to logical processor 0 in group 0. Each logical processor uses its own worker thread that binds on first read and keeps its affinity across subsequent reads. Worker threads refresh on demand, release modules and affinity after 65 seconds of inactivity, and clear stale readings after 3 seconds. For background intervals longer than the 3-second cache lifetime, the service wakes idle workers with expired readings in parallel. It waits a bounded time for complete per-core readings and skips workers already stalled in a read.

The service groups readings by physical core. It averages SMT effective clock and C0 activity only when all sibling threads have valid data. If one thread's initial migration or read stalls, other cores and package readings keep refreshing.

## Two-Socket Xeon

Two sockets are supported for Family 6 Haswell-EP (3Fh), Broadwell-EP (4Fh) and Xeon Scalable processors (55h, such as the [Gold 6242R](https://github.com/Ray-lea/Argus/issues/1120)). For the 55h package energy counter, see [Linux turbostat](https://github.com/torvalds/linux/blob/ec4bfec84a86f7dc056c3d44d7bf27e394e2c2d7/tools/power/x86/turbostat/turbostat.c#L986-L999).

`cpu/packages.rs` reads all processor group masks in the Windows [physical package relationship](https://learn.microsoft.com/windows/win32/api/winnt/ns-winnt-processor_relationship). It sorts packages by the group and in-group number of their first logical processor. Each logical processor must belong to exactly one package, and all threads of a physical core must belong to the same package. If the topology is incomplete, the system stays unsupported.

`intel_packages.rs` binds to the first logical processor of each socket in turn, then reads the temperature target `0x1A2` and the package thermal status `0x1B1`. The per-core worker threads read `0x19C`. The reading ranges follow the LibreHardwareMonitor [processor grouping](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/blob/c511dc8cae1714c4f81bfb87f2997e5fd47acf51/LibreHardwareMonitorLib/Hardware/Cpu/CpuGroup.cs#L152) and [package reads](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/blob/c511dc8cae1714c4f81bfb87f2997e5fd47acf51/LibreHardwareMonitorLib/Hardware/Cpu/IntelCpu.cs#L624), and [Linux coretemp](https://github.com/torvalds/linux/blob/db6b008457e987e362b61ad7770d1bccda300904/drivers/hwmon/coretemp.c#L498). The single-socket paths for Ring, package limits and motherboard probing are skipped on two-socket systems.

[A report from a system with two E5-2696 v4 processors](https://github.com/Ray-lea/Argus/issues/953#issuecomment-8175512571) confirmed 22 physical cores in each socket. With the load on one socket at a time, Argus and FanControl recorded temperature rises on the same socket number.

`CpuInfo.coreSockets` lists the socket of each physical core by core number. `CpuSensors.socketCelsius` lists temperatures by socket number. Older snapshots without these fields are treated as empty lists. The package temperature summary uses the highest valid value. RAPL units and energy are read separately for each socket, each with its own delta baseline. Power is added up only when both sockets have valid readings.

## Host Polling

Host sensor polling runs independently on the active sampling interval so slow regular process/device collection never pauses service requests. Turning off **Kernel sensors** or exiting the client stops polling.

On the first sample after returning to the foreground, polling switches to the foreground interval and triggers an immediate request. That tick still evaluates cache staleness against the previous background interval so it displays the latest background reading, and the next tick shows the fresh reading. If lock contention occurs between sampling and cache publication, the last obtained snapshot and its original receive time are reused, still expiring on timeout.

## SMU and Motherboard Sensors

The service decodes SMU tables only when the exact table version matches an entry in the [CPU layouts directory](../../../crates/argus-service/vendor/cpu-layouts). Unknown versions never use the layout of a neighboring version. Fields must be finite and within range for their units. Bus contention allows reuse of readings up to 3 seconds old. A transient APU refresh rejection triggers one retry after a short wait.

Periodic readings expose only decoded fields. [Raw table sampling](#raw-table-sampling) can also return table data. Physical addresses never cross IPC. Large Threadripper tables use only the first 4 KiB page. The service counts energy per physical core and merges logical-processor APERF/MPERF samples to avoid counting shared SMT power twice.

Granite Ridge `0x00620205` (dual-CCD 16 slots), `0x00620105` (single-CCD 8 slots), single-CCD Raphael `0x00540104` (8 slots), and 6-core Vermeer `0x00380905` each use their own dedicated mapping. `0x00620205` does not reuse `0x00621202`'s header and power layout, does not treat FIT as live frequency, distinguishes SoC set voltage from SVI3 telemetry voltage, and omits unconfirmed EDC/VRM/L3 candidates.

CCDs with disabled cores read the disable bitmap through existing PawnIO modules using the [ZenStates-Core fixed register layout](https://github.com/irusanov/ZenStates-Core/blob/869b7e82572337e5a673e92230edc92bddf0e44b/Cpu.cs#L251). The service validates `CoreId` and slot per CCD and skips disabled slots (zero voltage, 100% CC6). If the bitmap is missing or inconsistent, per-core fields remain unknown and retry while package-level readings continue displaying.

### Ryzen AI 9 HX 470

[The report for the Ryzen AI 9 HX 470](https://github.com/Ray-lea/Argus/issues/1073) covers Family 1Ah Model 24h and table version `0x005D000C`. [OpenBlade](https://github.com/OpenBladeProject/openblade-core/blob/97c354cd011608706245dfd0966a97cbb6eb7769/src/OpenBlade.Protocol/CpuCurveNativeProfile.cs#L47-L59) lists a table length of `0xD68` (3,432 bytes). Regular sampling reads the first 144 bytes through the [RyzenSMU module](https://github.com/namazso/PawnIO.Modules/blob/40a95f0c812b09f78e05b2d5aa4614cbcef67b0a/RyzenSMU.p#L735-L744). They cover the six single-precision values listed by [SMUDebugTool](https://github.com/irusanov/SMUDebugTool/blob/63ffcf07f1ebc376e82aeb9b022691510c086d06/Utils/PowerLimitMap.cs#L142-L144).

| Metric | Limit offset | Current value offset | Unit |
| --- | --- | --- | --- |
| PPT | `0x08` | `0x1C` | W |
| TDC | `0x38` | `0x3C` | A |
| EDC | `0x78` | `0x8C` | A |

All three limits come from the current sample. When comparing with HWiNFO, record the item names CPU PPT FAST, CPU PPT SLOW and APU STAPM separately, together with the power mode. Their power limits can differ.

In [measurements of the previous table version](https://github.com/dwdcth/mechrevo-xingyao14-linux-tweaks/blob/dd40f0f70a3074da05c37849c033e246f2f64df1/docs/notes/ryzen-smu-5d000b-pm-table.md#L16-L21), the value at `0x1C` was always 0. For this version, the service therefore checks the current PPT value separately. The reading must be positive, come from the current pass and be at most 250 ms old when checked. The MSR package energy interval of the same period must be 1 to 1,250 ms, which covers the default 1-second polling interval plus the request time. The current PPT value and its percentage are shown only when the two power readings differ by no more than 0.5 W or 5% of package power, whichever is larger.

### Dragon Range

`0x00540108` and `0x00540208` are limited to Family 19h Model 61h and read 1,724 and 2,256 bytes respectively. In [six sampled frames from a 7745HX](https://github.com/Ray-lea/Argus/issues/1023) and [a raw table from a 7945HX](https://github.com/irusanov/ZenTimings/issues/57#issuecomment-2507152441), SVI3 starts at `0xBC`, and FCLK, UCLK and MCLK are at `0x11C`, `0x12C` and `0x13C`. Both computers use DDR5-5600, and MCLK is 2,800 MHz.

In these samples, the offsets of the [ZenStates-Core single-CCD entry](https://github.com/irusanov/ZenStates-Core/blob/66af5ae4871a478e492cef1f65db83c0ce2c41f6/Hardware/PowerTable.cs#L323) are 4 bytes too low, and all three clocks read 0. VDDP uses `0x434`. The power, current and temperature limit fields were also checked against [RyzenAdj](https://github.com/FlyGoat/RyzenAdj/blob/44438e1ba2bd5882b7ce68b6d2cfae9599fcf2b8/lib/api.c#L1586), the [zensmu layout](https://github.com/brauliobo/zensmu/blob/fcd3de4d42fdd683957270088903a93608862113/crates/zensmu-core/src/ops/pm_table/layouts.rs#L239) and [measurements on an 8940HX](https://github.com/brauliobo/zensmu/issues/44).

[The first frame from an 8840HX](https://github.com/Ray-lea/Argus/issues/1033#issuecomment-8175627510) contained duplicated data. Three rail temperatures were identical to the CPU control temperature, the SoC and Misc voltages were equal, and the current of each of these two rails equaled its power. Before caching, the service checks `0x00540208` for this pattern. If every condition matches, it discards the frame and follows the existing short-term cache policy.

[Low-load and high-load samples from an 8940HX](https://github.com/Ray-lea/Argus/issues/1033#issuecomment-8181605556) and reference data from a [7945HX](https://github.com/Ray-lea/Argus/issues/1086), [8840HX](https://github.com/Ray-lea/Argus/issues/1033#issuecomment-8175627510) and [7745HX](https://github.com/Ray-lea/Argus/issues/1023) give the positions of the per-core arrays. Indexes in the following table start at 0, and each single-precision value takes 4 bytes.

| Table version | Slots | Power | Temperature | C0 | C1 | C6 |
| --- | --- | --- | --- | --- | --- | --- |
| `0x00540108` | 8 | 298 | 314 | 338 | 346 | 354 |
| `0x00540208` | 16 | 298 | 330 | 378 | 394 | 410 |

In the 8840HX sample, the disabled slots 2, 3, 10 and 12 still have temperature values. The service therefore checks the core map first. Enabled slots must have a valid voltage. Disabled slots must have zero power and voltage, and C0, C1 and C6 residency of 0%, 0% and 100%. If the map does not match, the per-core arrays are skipped and the package and MSR readings are kept.

Per-core power prefers MSR energy deltas and uses the table only when they are missing. The three residency values are shown together only when each is between 0% and 100% and their sum is between 98% and 102%. The per-core voltage fields are used only to check slots, and clocks still come from the existing counters.

### Motherboard monitoring chips

Nuvoton and ITE chips share `Global\Access_ISABUS.HTP.Method`, with a wait of at most 20 ms. `board/config.rs` handles configuration mode, chip identification and validation of the monitoring base address. After the chip ID matches, the BAR is checked through the PawnIO LpcIO module, and two reads of the base address must agree. The service restores the original logical device before leaving configuration mode. No PWM, fan-curve or arbitrary port writes are exposed.

Fan readings come from three register layouts.

| File | Identification | Read method |
| --- | --- | --- |
| `nct67xx.rs` | Vendor ID is `0x5CA3` | Reads 13-bit counts, then restores the original bank and monitoring I/O gate |
| `nct6687.rs` | Logical device 11 is enabled and the EC customer ID belongs to MSI | Reads up to 16 big-endian speed values selected by the enable bits |
| `ite.rs` | Logical device 4 is enabled and register `58h` is `90h` | Reads 16-bit counts, low byte first and then high byte |

The [chip ID](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/blob/1a3b6ccd8f70229815ba9a81ad254374e813a977/LibreHardwareMonitorLib/Hardware/Motherboard/Lpc/LpcIO.cs#L450) and [seven fan counters](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/blob/e96bbe31942261c8b7dc0493e5963526cdbc9d78/LibreHardwareMonitorLib/Hardware/Motherboard/Lpc/Nct677X.cs#L222) of NCT6701D follow the LibreHardwareMonitor definitions. The NCT6687D family uses EC port 1 as in the [Linux nct6683 driver](https://github.com/torvalds/linux/blob/a9a8d1de2eb9efa8124ed24116273ce27e177d23/drivers/hwmon/nct6683.c). The service checks the customer ID at `0x602`, selects inputs by the highest bit of each channel starting at `0x1C0`, and reads speeds starting at `0x140`. Sampling writes only the page select and index ports.

ITE probing first reads the chip ID directly. If the firmware has already left the chip in configuration mode, the service keeps that state and skips the entry and exit sequences. Only when the chip does not answer does the service send ITE's four-byte sequence, exiting through register `02h` when done. This matches the [Linux it87 driver](https://github.com/torvalds/linux/blob/c6f2b1764aa03c2dcb45c334075be198a270e33f/drivers/hwmon/it87.c). On some motherboards, the firmware places the second ITE chip (IT8790E, IT8792E/IT8795E, and early IT87952E) in configuration mode, and entering or exiting configuration mode freezes the whole machine.

IT8638E and IT8728F provide 2 and 5 channels respectively. For IT8689E and IT8696E, up to 6 channels are read, following [IT87XX](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/blob/4d6996658ff1e3081b6eccf85f826fbf41e2acd1/LibreHardwareMonitorLib/Hardware/Motherboard/Lpc/IT87XX.cs#L179) and the [extended it87 driver](https://github.com/frankcrawford/it87/blob/2668ce9cc3f63b970e2348628d037afc0e46e269/it87.c#L969). The service temporarily selects bank 0, uses the enable bits in `0Ch` to select channels 4 to 6, and restores the original bank after reading. All models keep the fan mode set by the firmware.

On IT8613E, tachometer inputs start at channel 2. Following the [pin selection rules of Linux it87](https://github.com/torvalds/linux/blob/ec4bfec84a86f7dc056c3d44d7bf27e394e2c2d7/drivers/hwmon/it87.c#L3167-L3198), the service reads `27h`, `29h` and `2Ah` of logical device 7 and excludes pins used for other functions. Sampling uses the [input enable bits](https://github.com/torvalds/linux/blob/ec4bfec84a86f7dc056c3d44d7bf27e394e2c2d7/drivers/hwmon/it87.c#L3616-L3632) to select channels 2 to 5 and keeps the hardware channel numbers.

### Channel numbers and motherboard wiring

Fans are reported by hardware channel number. The service keeps one bit for each channel that has spun, so a fan that stops still shows zero. If a read fails, that frame has no reading. A gap in the channels does not change later numbers.

`board/wiring.rs` selects the wiring by chip ID, board vendor and model. Motherboard voltages and temperatures are read only after a match. Voltages apply their divider ratios. Temperatures verify the multiplexer source before fixed fallback registers are read. Battery monitoring leaves the firmware's existing enablement state untouched.

## Raw table sampling

`SmuTableSample {}` returns SMU data without a matching layout for review before attachment to a [hardware support report](../../guide/hardware-support.md). This parameterless request runs only on opening the report or clicking **Sample again**. It uses the same authorization checks as the other sensor requests.

- Sampling requires a missing layout and a known table size. The size comes from `amd-smu-candidates.json`, or from `amd-smu.json` when a layout exists but does not match the processor model. Unknown sizes return only the version number.
- Each attempt requests three frames 500 ms apart, limited to the first 4 KiB page per frame. When a read fails, the bus is busy or a frame is all zeros, the reason is recorded and the frame is left out. Only one attempt can run at a time and attempts must be at least 10 seconds apart.
- Reference readings come from the regular reader thread. Both the start and end of collection must fall within 250 ms of frame read completion. Waiting for a new reading releases the bus lock and respects the reader's normal minimum interval. A timeout retains the raw frame without reference values. Reused temperatures omit the corresponding control temperature or the entire CCD temperature group.
- Reference readings keep their core and CCD numbers. The SMU slots are added when the topology map is verified and the slot of every core in the frame is known. Regular snapshots omit this array.
- Only existing refresh and read entry points are used. The request adds no writes and returns no physical addresses. Reporting a single reading reuses data the client already has.

For `0x00540208`, the client applies the same duplicated-rail check as regular sampling. If it matches, the client keeps the raw table, marks the anomaly and skips the candidate layout. For other frames, candidate results go only into the report. Unknown Super I/O chips supply only their chip ID. For a recognized NCT6687, the existing probe result also distinguishes a firmware mismatch, no enabled fan inputs and a failed read.

## Hardware Probe Records

Super I/O chip detection, DIMM sensor scanning, and chipset temperature reads all access shared hardware buses and can freeze the whole machine on a few motherboards. When that happens, the log has no time to reach disk, and after the next sign-in Argus starts automatically and repeats the same probe.

Before each service process runs one of these probes for the first time, it records the probe name in `sensor-probes.json` in the protected directory. It writes and flushes `sensor-probes.new` and replaces the original before waiting for the bus lock and accessing hardware. The service never writes the file while holding that lock. If creation, writing or replacement fails, the service skips the probe. That process makes no more attempts at motherboard Super I/O detection or chipset temperature reads. DIMM sensor scanning retries after recording the probe afresh on the next scan. Other sensors continue as usual.

The 3-minute interval starts when the service acquires the bus lock and begins probing. While waiting for the lock, each sample repeats the request and retains the record. A record with no further requests for 3 minutes expires. The service must then record the probe again before accessing hardware. The record is cleared after 3 minutes of continued operation following probe start or on normal service stop, including system shutdown. During service stop, in-flight reads neither write new records nor start new probes.

If the service finds an uncleared record at startup, the previous service process ended abnormally shortly after the probe. The same version then skips that probe, and the log records `sensor probe preceded an unclean stop` followed by `sensor probe skipped`. A power loss or system crash while waiting for the bus lock or within 3 minutes after probing starts likewise causes the probe to be skipped.

Updating to another version, or uninstalling and reinstalling the privileged service, retries skipped probes. If the record cannot be written, the log records `sensor probe record` and `sensor probe not recorded`.
