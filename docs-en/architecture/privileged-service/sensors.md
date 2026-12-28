# Reading kernel sensors

The privileged service reads processor, integrated GPU, memory and motherboard sensors through fixed PawnIO modules. This page covers module scope, caches, counter baselines and hardware probe safeguards. See [Supported hardware](../../guide/hardware-support/supported.md) for models.

`SensorSnapshot {}` uses the same protocol version and token verification and rejects extra fields. The service returns fixed-schema temperature, voltage, current, power, clock, limit status, per-core readings, fan speeds, and motherboard sensor readings. Modules, registers, and IOCTLs are fixed server-side.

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

**Kernel sensors** is off by default. On the first request, the service opens an already-installed PawnIO device. The collection thread never installs or starts the driver. Module-load failures retry after 30 seconds—or immediately if driver presence or version changes—and modules are released after 65 seconds without requests.

Delta baselines for energy, APERF/MPERF, and integrated GPU activity counters stay valid across gaps up to 65 seconds. That 65-second window covers the host's longest background interval (30 seconds) missing one tick plus request jitter, so readings while minimized or in the tray still report power and effective clocks. Longer gaps (such as sleep) reset baselines.

During refreshes, a still-valid full snapshot is reused. Without one, `Pending` is returned while underlying `NoData` and error states pass through unchanged. GUI reads run on a dedicated thread so the sampling thread never waits on RPC.

## Memory Sensors

Protocol version 14 adds parameterless `MemorySnapshot {}`, reusing the same account and process verification. `memorySnapshotAvailable` in the CPU snapshot indicates that the service handles this request. Development services lacking the flag continue returning existing data while Memory details prompts to update. Once kernel sensors are enabled and the CPU snapshot is ready, the client requests memory readings alongside regular sampling at least 2 seconds apart, continuing across page switches and following background sampling intervals when minimized or in the tray.

A dedicated client thread collects replies. The result of each sampling request is collected on the next sample, and cached results stay valid for 5 seconds or three sampling intervals, whichever is longer. With a fixed 5 seconds, about half the results would expire at the tray's default 5-second interval. On the server, the first request spawns a dedicated reader thread that reuses snapshots within 1.5 seconds and releases modules only after 65 seconds without requests, the same as CPU sensors. At the 30-second background interval, the service therefore keeps the opened modules, the sensors already found, and the retry intervals, without reopening modules and rescanning the bus on every request. Timings and temperatures report independent statuses. The endpoint accepts only fixed requests, with modules, controllers, registers, and read/write direction fixed server-side.

Intel timings come from `IntelMCHBAR` and AMD timings from SMN reads via `AMDFamily17`, holding `Global\Access_PCI` during PCI configuration and AMD index accesses. For per-generation layouts and references, see [Memory controller](../core/hardware.md#memory-controller).

`SmbusI801` and `SmbusPIIX4` transfers are restricted to identity, configuration, and temperature registers on DDR4 and DDR5 sensors, waiting at most 10 ms on `Global\Access_SMBUS.HTP.Method` before access. On AMD systems only the primary port is read, skipping secondary ports. The driver modules manage temporary bus-controller access state internally. The service never switches SPD pages, enables sensors, or writes to DIMMs.

Intel server and HEDT platforms (X99, X299, W790, and the corresponding Xeons) do not scan for DIMM sensors: on these platforms the DIMMs sit on the processor memory controller's own SMBus and cannot be found on the chipset bus.

After an initial discovery pass, only recognized addresses are polled, re-probing every 60 seconds and adding newly recognized addresses. When a full scan recognizes no sensors, the temperature status is Unsupported. When the bus is busy, the port is not the primary port, or a read fails, each address keeps its last reading from within 10 seconds. After 10 seconds of consecutive failures the bus is closed and rediscovered 60 seconds later.

## Processor Coverage

Both vendors support up to 256 logical processors per pass. The AMD collection thread sets and restores affinity per processor group within a 500 ms loop budget, reading node 0 on single-socket systems only without guessing unknown CCD or voltage layouts.

Intel package temperature, power, power limits, and Ring metrics are read by a dedicated thread pinned to logical processor 0 in group 0. Each logical processor uses its own worker thread that binds on first read and keeps its affinity across subsequent reads, covering up to 256 logical processors. Worker threads refresh on demand, release modules and affinity after 65 seconds of inactivity, and clear stale readings after 3 seconds. For background intervals longer than the 3-second cache lifetime, the service wakes idle workers with expired readings in parallel. It waits a bounded time for complete per-core readings and skips workers already stalled in a read.

The service groups readings by physical core. It averages SMT effective clock and C0 activity only when all sibling threads have valid data. If one thread's initial migration or read stalls, other cores and package readings keep refreshing.

## Host Polling

Host sensor polling runs independently on the active sampling interval so slow regular process/device collection never pauses service requests. Turning off **Kernel sensors** or exiting the client stops polling.

On the first sample after returning to the foreground, polling switches to the foreground interval and triggers an immediate request. That tick still evaluates cache staleness against the previous background interval so it displays the latest background reading, and the next tick shows the fresh reading. If lock contention occurs between sampling and cache publication, the last obtained snapshot and its original receive time are reused, still expiring on timeout.

## SMU and Motherboard Sensors

The service decodes SMU tables only when the version exactly matches one of the 73 embedded layouts in the [CPU layouts directory](../../../crates/argus-service/vendor/cpu-layouts). Fields must be finite and within range for their units. Bus contention allows reuse of readings up to 3 seconds old. A transient APU refresh rejection triggers one retry after a short wait. Periodic readings expose only decoded fields. [Raw table sampling](#raw-table-sampling) can also return table data. Physical addresses never cross IPC. Large Threadripper tables use only the first 4 KiB page. The service counts energy per physical core and merges logical-processor APERF/MPERF samples to avoid counting shared SMT power twice.

Granite Ridge `0x00620205` (dual-CCD 16 slots), `0x00620105` (single-CCD 8 slots), single-CCD Raphael `0x00540104` (8 slots), and 6-core Vermeer `0x00380905` each use their own dedicated mapping. `0x00620205` does not reuse `0x00621202`'s header and power layout, does not treat FIT as live frequency, distinguishes SoC set voltage from SVI3 telemetry voltage, and omits unconfirmed EDC/VRM/L3 candidates.

CCDs with disabled cores read the disable bitmap through existing PawnIO modules using the [ZenStates-Core fixed register layout](https://github.com/irusanov/ZenStates-Core/blob/869b7e82572337e5a673e92230edc92bddf0e44b/Cpu.cs#L251). The service validates `CoreId` and slot per CCD and skips disabled slots (zero voltage, 100% CC6). If the bitmap is missing or inconsistent, per-core fields remain unknown and retry while package-level readings continue displaying.

Nuvoton sensor access coordinates via `Global\Access_ISABUS.HTP.Method`, waiting at most 20 ms. Chip ID, BAR, vendor ID, and fixed registers are verified before reading. Only configuration selectors, bank selectors, and monitoring I/O gates are temporarily adjusted and then restored. No PWM, fan-curve, or arbitrary port writes are exposed.

ITE support currently covers IT8728F only, sharing the same lock. The service first reads the chip ID without sending an entry sequence. If an ITE chip answers at this point, the firmware has left it in configuration mode: the service sends it neither the Nuvoton nor the ITE entry sequence, and does not exit configuration mode after reading. Only when the chip does not answer does the service enter configuration mode with ITE's four-byte sequence, exiting via register `02h` when done.

This matches the [Linux it87 driver](https://github.com/torvalds/linux/blob/master/drivers/hwmon/it87.c). On some motherboards, the second ITE chip (IT8790E, IT8792E/IT8795E, and early IT87952E) is placed in configuration mode by the firmware, and entering or exiting configuration mode freezes the whole machine.

The service reads the base address of the Environment Controller (logical device 4) only if already enabled, and then restores the original logical device. Each sample verifies vendor register `58h` equals `90h` before reading five 16-bit fan tachometer counts without writing configuration or monitoring registers.

Fans are reported by hardware channel index. Motherboard voltages and temperatures are reported only when board vendor, model, and chip ID match: voltages apply their divider ratios, and temperatures verify multiplexer sources before reading fixed fallback registers. Battery monitoring leaves firmware's existing enablement state untouched.

## Raw table sampling

`SmuTableSample {}` returns SMU data without a matching layout for review before attachment to a [hardware support report](../../guide/hardware-support.md). This parameterless request runs only on opening the report or clicking **Sample again**. It uses the same authorization checks as the other sensor requests.

- Sampling requires a missing layout and a known table size. The size comes from `amd-smu-candidates.json`, or from `amd-smu.json` when a layout exists but does not match the processor model. Unknown sizes return only the version number.
- Each attempt requests three frames 500 ms apart, limited to the first 4 KiB page per frame. Failed and all-zero frames are skipped. Only one attempt can run at a time and attempts must be at least 10 seconds apart.
- Reference readings come from the regular reader thread. Both the start and end of collection must fall within 250 ms of frame read completion. Waiting for a new reading releases the bus lock and respects the reader's normal minimum interval. A timeout retains the raw frame without reference values. Reused temperatures omit the corresponding control temperature or the entire CCD temperature group.
- Only existing refresh and read entry points are used. The request adds no writes and returns no physical addresses.

The client evaluates candidate layouts for the report only. The UI omits those estimates. Unknown Super I/O chips supply only their chip ID and the service leaves other registers unread.

## Hardware Probe Records

Super I/O chip detection, DIMM sensor scanning, and chipset temperature reads all access shared hardware buses and can freeze the whole machine on a few motherboards. When that happens, the log has no time to reach disk, and after the next sign-in Argus starts automatically and repeats the same probe.

Before each service process runs one of these probes for the first time, it records the probe name in `sensor-probes.json` in the protected directory. It writes and flushes `sensor-probes.new` and replaces the original before waiting for the bus lock and accessing hardware. The service never writes the file while holding that lock. If creation, writing or replacement fails, the service skips the probe. That process makes no more attempts at motherboard Super I/O detection or chipset temperature reads. DIMM sensor scanning retries after recording the probe afresh on the next scan. Other sensors continue as usual.

The 3-minute interval starts when the service acquires the bus lock and begins probing. While waiting for the lock, each sample repeats the request and retains the record. A record with no further requests for 3 minutes expires. The service must then record the probe again before accessing hardware. The record is cleared after 3 minutes of continued operation following probe start or on normal service stop, including system shutdown. During service stop, in-flight reads neither write new records nor start new probes.

If the service finds an uncleared record at startup, the previous service process ended abnormally shortly after the probe. The same version then skips that probe, and the log records `sensor probe preceded an unclean stop` followed by `sensor probe skipped`. A power loss or system crash while waiting for the bus lock or within 3 minutes after probing starts likewise causes the probe to be skipped.

Updating to another version, or uninstalling and reinstalling the privileged service, retries skipped probes. If the record cannot be written, the log records `sensor probe record` and `sensor probe not recorded`.
