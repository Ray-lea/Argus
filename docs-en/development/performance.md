# Performance Measurement

This page explains the conditions and methodology for performance measurements: using the window probe and A/B comparison scripts, and the measured differences between `quick` builds and release builds. Interaction latency comparisons, resource and stress tests, frame-trace fields, and UI comparison scenarios are covered in subpages.

## Measurement Conditions

Measurements use release builds, isolated application identifiers, and identical data sources, recording the client area's physical size, DPI, refresh interval, chart animation mode, selected device, theme, and actual presentation FPS. CPU and GPU comparisons must keep the rendered frame and cadence identical, using the actual FPS measured by window capture as ground truth. Formal cross-version comparisons use default settings with diagnostic tracing and rendering debug toggles disabled.

### Cross-Machine and Driver Comparisons

When comparing across machines or drivers, also record the Windows build, display driver version, and active HAGS (Hardware-Accelerated GPU Scheduling) state. Verify active state through device capability queries or DxDiag after a reboot; settings saved in Graphics Settings take effect only after restarting.

Record GPU clock, busiest-engine utilization, and actual FPS together, and run scheduling-mode changes as standalone same-machine A/B tests. D3D11 and D3D12 work may execute on different engines, so aggregation covers all GPU engines used by the target process.

### Window Probe

`tools/window-probe` tracks the test process via a Windows Job object, sampling cumulative CPU time, memory, and GPU engine time. Target window presentation intervals are observed via Windows.Graphics.Capture. DWM cost reflects the entire desktop compositor and is recorded separately.

The application launches as an isolated test instance and counts presented frames via window capture; see [UI Verification](gpui/verification.md) for launch details. Hidden-state resource cost is measured separately, and the test identifier's data directory is cleaned up when the run finishes.

### Power Throttling and Machine Load

Because a test window shown with `HWND_BOTTOM` and `NOACTIVATE` is not in the foreground, Windows may apply EcoQoS (power throttling) to its process, moving threads onto efficiency cores and lowering scheduling priority on hybrid CPUs. The probe explicitly disables power throttling on its spawned test process via `SetProcessInformation` (`ProcessPowerThrottling`) and reads it back to confirm, aborting the run if this fails.

### Hybrid-Core Scheduling

To pin hybrid-core scheduling, set `ARGUS_PROBE_PERFORMANCE_CORES=1`. The probe selects the highest efficiency-class cores from system topology, restricts affinity only for the test process, and reads back and logs the mask. This option is limited to a single processor group and does not alter machine settings.

Results also record overall machine busyness and logical-processor effective clocks. Comparisons must match clock, load, actual FPS, and scheduling conditions; samples with mismatched conditions are reported separately.

### Choosing What to Compare by Change Type

Rendering changes compare long frames, draw counts during continuous scrolling, and visible vs. hidden resource costs. Static layout or copy changes only need visual verification of affected screens. Raw outputs are stored in `target/native-validation`.

## Building and Running

`perf-native.mjs` measures a single build using the window probe, while `perf-ab.mjs` alternates two builds and summarizes the differences. In-development comparisons may use `quick` builds.

### Measuring a Single Build

The default probe path is `target/release/argus-window-probe.exe`; build it first:

```powershell
node scripts/build.mjs --probe
```

Run `node scripts/perf-native.mjs <tag> <exe-path>`. `<tag>` may contain only lowercase letters, digits, and hyphens; omitting `<exe-path>` measures `target/release/argus.exe`. After a 25-second warm-up, the script measures the Processes page (with chart animation Smooth and Off), CPU overview, logical-processor view, static Settings page, and hidden state in sequence.

Sources of each metric:

- **CPU**: Summed across all processes in the Job.
- **GPU**: Aggregated per physical adapter and engine across Job processes, with DWM recorded separately.
- **Memory**: Records both private commit and working set.
- **Presentation intervals**: Provided by window capture.

Hidden state enters the system tray through the probe's `close` command via the close button, including window fade-out, matching real usage.

When comparing before and after builds, alternate runs at the same window dimensions and chart animation mode; schedule screenshots and builds separately, and verify actual FPS on every round.

### Measurement Arguments

Arguments for `perf-native.mjs`:

| Argument | Purpose | Default and constraints |
| --- | --- | --- |
| `--seconds <sec>` | Duration of each phase | 20, must be > 0; a phase's `seconds` in a scenario takes precedence |
| `--warmup <sec>` | Warm-up duration before measurement | 25, may be 0 |
| `--phases <list>` | Comma-separated phases; see format below | See [Measuring a Single Build](#measuring-a-single-build) |
| `--probe <path>` | Path to the window probe | `target/release/argus-window-probe.exe` |
| `--identifier <id>` | Application identifier for the test instance | `dev.argus.taskmanager.test.<tag>` |
| `--scenario <json-path>` | Measure phases from a scenario file; see [Scenario Files](#scenario-files) | Overrides `--phases` when specified |
| `--fixture <json-path>` | Use a fixed snapshot; see [Fixed Snapshots](#fixed-snapshots) | None |
| `--stream-fixture` | Shift timestamps and advance samples once per second | Requires `--fixture` with timestamped snapshot |
| `--width`, `--height` | Physical client-area dimensions; see [Window and Rendering Conditions](#window-and-rendering-conditions) | 1240×800, positive integers |
| `--ui-scale` | Application UI scale percentage | 100, integer 80–150 |
| `--opaque-window` | Launch the test instance with an opaque solid-color window | None |
| `--software-rendering` | Disable **Hardware acceleration** in the test instance's settings | None |
| `--no-capture` | Disable continuous window capture | None |
| `--capture-cycles <count>` | Repeatedly start and stop capture before measuring | 0, integer 0–100; cannot combine with `--no-capture` |
| `--capture` | Save a window screenshot at the end of each visible phase | None |
| `--background-interval <ms>` | Sampling interval when minimized or in tray; see [Tray and Memory](#tray-and-memory) | 5000; accepts 500, 1000, 2000, 5000, 10000, or 30000 |
| `--history` | Keep history recording enabled | Disabled by default |

Each entry in `--phases` is written `page:motion`, such as `processes:fluid`. Three special page values exist: `logical` measures the CPU logical-processor view, `minimized` measures the minimized state, and `hidden` measures the system tray. Chart modes are `fluid`, `balanced`, `pixel`, or `off`, corresponding to **Smooth**, **Balanced**, **Power saving**, and **Off**.

### Window and Rendering Conditions

`--width` and `--height` set physical client-area dimensions, and `--ui-scale` sets the app scale percentage; the effective scale factor also includes Windows DPI. Physical size conversion allows floating-point rounding under 0.01 pixels.

The window probe can give an isolated test window a client area larger than the current desktop to inspect high-resolution layouts and cache costs. Record the actual client size, scale, and display refresh rate; for physical-panel observations, use a test machine with a matching resolution.

`--software-rendering` disables **Hardware acceleration** in the test instance's settings so the window renders on CPU via WARP. Results record this in `instrumentation.softwareRendering`. When comparing against default rendering, use the same release binary, window size, and chart mode, and compare actual presentation FPS.

`--no-capture` disables continuous window capture to isolate composition-path and GPU-clock effects of capture itself. In this mode, FPS and frame-interval fields are `null` while resource counters continue recording normally. Report captured and uncaptured results separately.

The probe's WinRT multithreaded apartment spans the process lifetime; on exit, it stops capture and unregisters callbacks before closing the test window. `--capture-cycles 50` repeatedly starts and stops capture before measuring to verify cleanup and recreation; do not enable it for formal A/B runs.

### Tray and Memory

Tray comparisons can pass `--background-interval 5000` to set the minimized/tray sampling interval (ms) and `--history` to keep history recording enabled. Results record both settings; the default interval is 5 seconds, and test instances disable history by default.

When comparing memory, report both private commit and private working set, and include both a post-hide reclamation wait and a restore phase.

Before spawning the isolated process, the probe sets a 2 GiB commit limit on the entire Job; results separately record private working set, process private commit, and peak Job commit.

### Measurement Scenarios

`tools/window-probe/scenarios` provides nine presets. Use these five with `--fixture tools/window-probe/fixtures/desktop.json --stream-fixture`.

- `process-scroll.json`: Continuously scrolls up and down via mouse wheel in Apps and List views on the Processes page while advancing samples mid-phase.
- `sampling.json`: Advances samples once per second on the Processes page, CPU overview, and logical-processor view.
- `treemap.json`: Stays in the Apps and List views and in each metric of the Distribution view on the Processes page, advancing samples once per second.
- `stationary-pages.json`: Idles on the Processes page, each Performance device, History, Services, and Settings while advancing samples once per second.
- `high-speed-scroll.json`: High-speed vertical scrolling in both Processes views and a Services page injected with 240 synthetic rows, plus horizontal chart panning and vertical process-table scrolling on the History page.

The following four scenarios use live sampling without `--fixture`.

- `live-history-glide.json`: Paired with `--history` to retain history writes; sequentially measures Smooth charts on Processes, high-speed Services scrolling, and live-tracking 5-minute chart gliding on History.
- `tray-monitors.json`: Sets hidden memory reclamation to 1 minute, compares foreground, minimized, tray, reclamation wait, and restore, then measures foreground and tray costs across combinations of **Desktop monitor** and **Taskbar monitor**.
- `desktop-unseen.json` measures Processes and the CPU overview when visible, with `desktopUnseen` simulating a locked session or a powered-off display, and after drawing resumes.
- `page-churn.json`: Sets hidden memory reclamation to 1 minute, runs three rounds cycling through pages, devices, views, list scrolling, the Choose columns dialog, light/dark themes, Components previews, and both monitors with brief hides, then measures idle and post-reclamation tray memory.

Window-resize and long-soak scenarios are generated by `chart-memory.mjs`; see [Chart dimensions and atlases](performance/scenarios.md#chart-dimensions-and-atlases).

#### Scenario Files

`--scenario <json-path>` reads an array of phases and preserves the full scenario in results. Each phase includes a `name` and a test-control `state` object, and may also specify:

| Field | Purpose |
| --- | --- |
| `seconds` | Override the duration of this phase |
| `hidden: true` | Measure the system tray state |
| `minimized: true` | Measure the minimized state |
| `repeat` | Array of actions repeated throughout the timed window |
| `hover` | Set pointer position once after layout settles before timing starts |

Adjacent phases of the same kind stay hidden or minimized so memory before and after reclamation can be compared. After the window reports its actual layout, each phase waits 2.5 seconds, verifies physical dimensions, and records the start mark. At the end, it records the native end mark first and waits for the closing layout receipt before transitioning; both layout receipts fall outside the sampling window.

> [!IMPORTANT]
> Never send window-activating actions inside `repeat`.

Each item in `repeat` may contain an `app` test control, a `probe` command, and a `waitMs` delay for scrolling, page switching, or resizing. Actions containing `inspectLayout` wait for that label's layout receipt before starting the next item, and wait time counts toward the phase duration. If the final item's wait crosses the phase deadline, the phase ends with that item.

`hover` is useful for steady hover states, such as `hover: { hoverChart: "vital-cpu" }`; `hoverAt` can specify a normalized coordinate inside the chart.

#### Fixed Snapshots

`--fixture <json-path>` loads a fixed snapshot and records its file digest in results. When measuring continuous curves, fixed snapshots still require explicitly advancing sample or animation time; static frames are measured as dedicated static scenarios.

`--stream-fixture` pairs with `--fixture` to shift the entire timestamp series to playback start and advance one sample per second during warm-up. Timed phases can control sample cadence via `repeat`.

### Comparing Two Builds

`perf-ab.mjs` alternates two builds using the method in [Measuring a Single Build](#measuring-a-single-build) and summarizes the deltas:

```powershell
node scripts/perf-ab.mjs <tag> <base-exe> <new-exe> [--pairs N] -- <perf-native args>
```

Each pair runs both sides sequentially, alternating which side runs first, for 3 pairs by default. Measurements default to performance-core pinning (`ARGUS_PROBE_PERFORMANCE_CORES`). Arguments specific to `perf-ab.mjs`:

| Argument | Purpose |
| --- | --- |
| `--pairs N` | Number of pairs to measure (default 3) |
| `--default-scheduling` | Use default OS scheduling instead of performance-core pinning |
| `--base-env`, `--new-env` | Set `NAME=VALUE` environment variables for the baseline or new side |

Both sides may point to the same executable to compare feature flags such as `ARGUS_TABLE_ROWS=component`. Individual runs write to `target/native-validation/<tag>-b<n>` and `-n<n>`, with the summary in `target/native-validation/<tag>/summary.json`.

The summary reports per-phase medians for both sides, median and range of per-pair relative deltas (`new / base − 1`), and whether all pairs agree on direction. Metrics compared:

- Process CPU cycles per presented frame and per second. A pair is excluded from both if the processes differ between the start and end of a phase or any process lacks a cycle count.
- Process and UI thread CPU time
- Busiest GPU engine utilization
- Private commit and private working set at the end of each phase
- Local and non-local GPU memory usage at the end of each phase (summed across adapters for processes in the test Job; shown as `-` when unavailable)
- Presentation FPS and P95 frame interval

Cycle counts come from process cycle counters in probe marks; thread times accumulate on scheduler ticks and cannot resolve small idle-UI costs. Pairs whose FPS differs by more than 10% are excluded from per-frame metrics and noted in the output. When `ARGUS_GPUI_FRAME_TRACE=1` is set, median and P90 UI-thread paint durations (from `frame-phases`; see [Frame trace records](performance/frame-trace.md#frame-trace-records)) are also compared.

### Interpreting Comparison Results

Base conclusions on consistent results across pairs. When only some pairs qualify for a metric, the row ends with their count. For example, `all lower (2 of 3)` means that two of three pairs qualified and both showed a decrease.

Under concurrent machine load, per-second CPU numbers can vary by tens of percentage points across pairs; median paint duration is less sensitive but still widens. Inspect the range and directional agreement first, then the median. If the range crosses zero or dwarfs the median, add more pairs or re-measure under lighter load.

### Comparing with Quick Builds

In-development comparisons can substitute `quick` builds (`node scripts/build.mjs --quick`; see [Build and Cache](build.md)) for release builds, cutting per-iteration rebuild time from about 7.5 minutes to about 1 minute 40 seconds.

Absolute baselines, differences under 10%, and final conclusions must still be measured with release builds, and both sides of a comparison must use the same build profile.

### Differences Between Quick and Release Builds

In same-source comparisons on an i5-13500HX with RTX 4060 Laptop (1240×800, fixed snapshot, pinned to performance cores), `quick` builds reliably reflect change direction and the approximate magnitude of clear differences. For the known regression of switching table rows to component-library rendering, median paint duration increased by 95%–105% on `quick` builds and 87%–128% on release builds, with 100% directional agreement across all pairs. When comparing the two profiles directly, scroll paint duration differed by under 10% (mixed directions), while under per-second sampling `quick` ran 5%–19% higher with cycles per second within 7%.
