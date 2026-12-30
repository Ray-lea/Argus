# Resource and Stress Testing

This page describes two categories of testing. Accelerated resource tests repeat UI operations under an accelerated clock to check whether resource usage keeps growing; fault and resource pressure tests inject faults and apply system pressure to verify window responsiveness and sampling progress.

## Accelerated resource tests

`leak-native.mjs` repeats UI operations under an accelerated clock, and `leak-icons.mjs` rotates process icons; in-tree tests additionally cover time-parameterized caches, real resource loops, and named pipes under slow reads.

### Running accelerated-clock tests

First run `node scripts/build-leak-tools.mjs` to build the test clock DLL and short-lived load generator, then run the test, for example:

```powershell
node scripts/leak-native.mjs <tag> <exe-path> --rate 60 --seconds 60 --rounds 4 --load 600 --observe <service-pid>
```

The test runs warmup, repeated page/theme/dialog/show-hide cycles, idle settle, and hidden phases in order, saving raw data under `target/native-validation/<tag>`. Additional arguments for `leak-native.mjs`:

| Argument | Purpose |
| --- | --- |
| `--rate 1` | Use the unmodified clock as a control baseline |
| `--capture` | Also record actual window presentation |
| `--probe` | Specify the window probe binary path |

### Clock hook and external load

The clock DLL patches IAT entries of the main executable inside the launched isolated process, covering QPC, system time, uptime, and wait APIs. Windows, the probe, the external load generator, and any existing service keep their real clocks.

Finite waits are shortened by the rate multiplier, while hardware collection and presentation remain bounded by real throughput; reports record both virtual time span and actual completed counts.

The external load generator spawns short-lived processes from distinct paths inside the output directory, performing temporary file writes and loopback UDP traffic. The test matches processes by PID and creation time, observes the service read-only, and records system-wide total handles separately.

The test writes the following records:

| File | Contents |
| --- | --- |
| `clock.ndjson` | Patched APIs, real/virtual timestamps, and call counts |
| `resources.json` | Actual sample sequence, handles, GDI/USER objects, private commit, GPU local/non-local residency, and service counters |
| `external-load.json` | Completed external load counts and received byte totals |

When interpreting results, compare multiple stress rounds of the same scenario and residual values after settle; continued growth after warmup serves as a basis for further investigation.

### Rotating process icons

`node scripts/leak-icons.mjs <tag> <exe-path> --probe <probe-path>` rotates the icon of a visible process through 4,096 distinct PNGs. The test records memory across four stress rounds plus settle and hidden phases. Because mock fixture data itself stays resident in memory, compare post-warmup deltas and round-to-round trends.

### Time-parameterized cache tests

In-tree time-parameterized tests advance a simulated clock or inject process bursts to verify expiration and capacity shrinkage over a 30-day span for process metadata and icons, power trends, memory-growth tracking tables, history day-index caches, service configuration caches, and service network counters:

```powershell
cargo test -p argus-core thirty_days
cargo test -p argus-service thirty_days
```

### Process watch memory tests

`watch_memory` uses a counting global allocator to open a watch file filled with `131,072` records, verifying steady-state heap size, zero allocations when old records expire one by one while stopped, amortized allocations across chunk boundaries, and per-tick allocation caps during 250 ms active sampling:

```powershell
cargo test -p argus-core --test watch_memory
```

### Real resource loops

Real resource soak loops are executed individually:

```powershell
cargo test -p argus-core resource_soak_icon_extraction -- --ignored --nocapture --test-threads=1
cargo test -p argus-service resource_soak_requests_disconnects_and_shutdown -- --ignored --nocapture --test-threads=1
```

> [!IMPORTANT]
> `resource_soak_running_service_reads` contacts the installed service directly. A service with client verification rejects the standalone test executable. To check pipe resource cleanup, use `resource_soak_requests_disconnects_and_shutdown` above.

```powershell
cargo test -p argus-service resource_soak_running_service_reads -- --ignored --nocapture --test-threads=1
```

This test directly requests fixed network, disk, and CPU sensor snapshots and records service handles, private commit, and reply counts by category. It does not install drivers or modify service configuration.

### Named pipe under slow reads

The following test uses an isolated pipe with standard permissions. It holds three kinds of underlying reads in progress, checks that concurrent requests and Ping still receive replies and snapshots remain valid, and verifies that sampling advances when the reads finish.

```powershell
cargo test -p argus-service slow_native_reads_leave_the_pipe_responsive_and_keep_recent_snapshots -- --nocapture --test-threads=1
```

Set `ARGUS_SERVICE_SOAK_SECONDS=30` for a timed 30-second run. Each underlying read takes 0.9–1.2 seconds. Every request must receive a reply within 500 ms. The test records request latency, handle count, and private commit with a fixed cap on latency samples.

`cold_readers_coalesce_waiters_and_keep_ping_available` verifies pipe availability during cold reads. Cache expiration, idle overhead after stopping requests, and lease reclamation are covered by tests in the `snapshot` module.

## Fault and resource pressure

The following tests inject faults or apply resource pressure in isolated instances or on an isolated desktop to verify window responsiveness and sampling progress.

### Delayed tray calls

The following command delays tray calls by two seconds in an isolated instance and records window responsiveness and sampling progress:

```powershell
node scripts/resilience-native.mjs <tag> <exe-path> --tray-delay 2000 --expect-responsive --capture
```

The fault path is enabled only in `--test` instances with an isolated identifier, and calls are handled by the test sink. The tray thread, blocking resolver queue capacity, byte budget, and retries each have dedicated regression tests in source.

### Always-on-top and activation checks

The following test creates an unresponsive topmost window on an isolated desktop to verify activation, z-order restoration, pre-existing topmost state, and toggling **Always on top**:

```powershell
cargo test -p argus --lib activation::pressure_tests -- --ignored --nocapture --test-threads=1
```

The test never calls `SwitchDesktop` and continuously monitors the real desktop's foreground window; the isolated desktop and internal GUI helper threads are reclaimed when the test process exits.

### Applying resource pressure

> [!IMPORTANT]
> GPU pressure requires an NVIDIA CUDA driver.

`node scripts/build-leak-tools.mjs` also builds the resource load generator. Once built, run the following command (use a release build of the app for performance comparisons):

```powershell
node scripts/pressure-native.mjs <tag> <exe-path> --seconds 20 --headroom-mib 48 --rounds 3
```

The test measures baseline, CPU, GPU, three rounds of combined load, and recovery in order. CPU load uses pinned affinity while leaving scheduling headroom; memory load preserves available system memory; GPU load runs bounded CUDA batches while preserving VRAM headroom. Overall device utilization is supplemented by NVML readings on the same PCI device, and load-process engine runtime is recorded by the window probe.

During the combined phase, the app job's commit limit is set to current commit plus the specified headroom to simulate tight allocation space; this limit applies only to the test process. The test also instructs the window probe to suspend the test instance's UI thread for five seconds, then verifies responsiveness and sampling catch-up after resume.

Results record actual system CPU and GPU engine usage, app responsiveness, presented frame rate, resource counters, and sample sequence numbers, tagging coverage with observed load. Results and post-recovery screenshots are saved to `target/native-validation/<tag>`.

Additional arguments for `pressure-native.mjs`:

| Argument | Purpose |
| --- | --- |
| `--probe` | Specify the window probe path (defaults to the debug probe) |
| `--observe <pid-list>` | Add read-only resource observation for additional processes |
| `--service-test <argus-service-test-exe>` | Run four rounds of read-only stress tests against an existing service during the combined phase, recording timeouts, sensor state, and service resource counters |
