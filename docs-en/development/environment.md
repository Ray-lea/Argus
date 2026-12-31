# Environment Variables

This page lists `ARGUS_*` environment variables that can be set manually during development, performance measurement, and testing, grouped by purpose.

## Setting and Reading

Unless noted otherwise, variables check only presence: any value enables them, including `0`. Most variables are read once at process startup and must be set beforehand.

Measurement and UI check scripts forward their own environment to the probe and test instance, so setting variables in the terminal running the script is sufficient.

Variables set internally by the application or scripts are omitted here—for example, `ARGUS_HANDLE_FIXTURE` set by tests for child processes and `ARGUS_VERSION` set at compile time by `src-gpui/build.rs`.

## Rendering and Frame Diagnostics

Variables in this section emit renderer diagnostics or switch rendering paths. For usage and event fields, see [Frame Trace and Resource Counters](performance/frame-trace.md).

| Variable | Value | Purpose |
| --- | --- | --- |
| `ARGUS_GPUI_DIAGNOSTICS` | Any value | Emit line-delimited JSON renderer diagnostic events to stdout |
| `ARGUS_GPUI_CHART_DECISIONS` | Any value | Log chart composition decision changes plus local and non-local VRAM usage when creating new backdrops |
| `ARGUS_GPUI_FRAME_TRACE` | Any value | Emit frame-trace and UI-work events |
| `ARGUS_GPUI_VIEW_TRACE` | Any value | Test instances only: emit `ui-render-cost` on every desktop render |
| `ARGUS_GPUI_GPU_TIMING` | Any value | Enable D3D11 GPU timestamp sampling and emit `gpu-timing` |
| `ARGUS_GPUI_OPAQUE_WINDOW` | `1` or `true` | Same as `--opaque-window`: opaque swap chain without DirectComposition and solid background |
| `ARGUS_GPUI_DISABLE_MICA_CLEARTYPE` | Any value | Fall back to grayscale antialiasing for text in Mica windows instead of precompositing RGB subpixel stroke edges against the theme's window background, for comparison; see [Window Appearance](../design/window.md#cleartype-on-mica-windows) |
| `ARGUS_GPUI_COMPOSED_PRESENT` | Any value | Copy each frame to a DirectComposition bitmap before commit instead of flipping the swap chain; see [Window Appearance](../design/window.md) |
| `ARGUS_GPUI_FULL_PRESENT` | Any value | Report the whole window to the system on every swap-chain flip instead of dirty rectangles, still redrawing only changed regions; used to tell whether on-screen ghosting comes from partial presentation; see [Charts and Timelines](../design/charts.md#root-visual-and-background-bitmap) |
| `ARGUS_GPUI_USE_DWM_FLUSH` | Any value | Sync display via `DwmFlush` instead of the compositor clock |
| `ARGUS_GPUI_TEST_OUTPUTLESS_RESIZE` | Any value | `--test` instances only: use the outputless-adapter window resize path to verify buffer resize timing across large size jumps |
| `ARGUS_GPUI_DISABLE_CHART_LAYERS` | Any value | Disable chart composition layers and draw curves through the swap chain every frame |
| `ARGUS_GPUI_DISABLE_CHART_BACKDROP_CACHE` | Any value | Do not hand filled curves to composition layers; composite them inside the window each frame |
| `ARGUS_GPUI_DISABLE_SCENE_CACHE` | Any value | Disable static scene cache and partial redraw, redrawing every frame in full (also disables scroll copy) |
| `ARGUS_GPUI_DISABLE_PREFIX_COMPOSITION` | Any value | Disable chart backdrop composition |
| `ARGUS_GPUI_DISABLE_SCROLL_COPY` | Any value | Disable copying previous-frame pixels during list scrolling and page switches |
| `ARGUS_GPUI_TEST_DYNAMIC_CHARTS` | Any value | `--test` instances only: force the partial-redraw surface path |
| `ARGUS_GPUI_TEST_MAX_CHART_BUDGET` | Any value | `--test` instances: use a 256 MiB composition-tree budget to inspect large-budget layer selection on low-VRAM GPUs |
| `ARGUS_GPUI_TEST_STALL_COMPOSITOR_CLOCK` | Any value | Debug `--test` instances only: simulate compositor-clock wait timeout to verify `DwmFlush` fallback |
| `ARGUS_GPUI_TEST_FAIL_RENDERER` | `hardware` | Debug `--test` instances only: fail window renderer creation on hardware adapters as device-removed to verify the fallback path |
| `ARGUS_TABLE_ROWS` | `component` | Draw table rows via the component library for pixel comparison against Argus's custom rows; see [Two table-row rendering paths](performance/scenarios.md#two-table-row-rendering-paths) |

Events emitted by diagnostic variables:

- `ARGUS_GPUI_DIAGNOSTICS`: `gpu-chart-policy`, `gpu-chart-layers`, `gpu-frame-clock`, `gpu-window-surface`, plus `gpu-atlas-page`, `gpu-scroll-copy`, `gpu-composition-reject`, and others.
- `ARGUS_GPUI_FRAME_TRACE`: `gpu-frame-trace`, `frame-phases`, `frame-present`, `layout-work`; the UI also emits `ui-work-slice`, `chart-raster`, and `chart-wait`.
- `ARGUS_GPUI_VIEW_TRACE`: in addition to `ui-render-cost`, emits slowest draw and view phases (`ui-draw-phases`, `ui-view-phases`) during `inspectLayout`.

## Window Probe

Variables in this section apply to the window probe and its spawned test instance, read by the probe's `run` subcommand, capture subcommands, or the clock hook injected into the test instance.

| Variable | Value | Reader | Purpose |
| --- | --- | --- | --- |
| `ARGUS_PROBE_PERFORMANCE_CORES` | Any value | Probe `run` | Restrict test process affinity to highest efficiency-class cores; see [Measurement Conditions](performance.md#measurement-conditions) |
| `ARGUS_PROBE_HIGH_PRIORITY` | Any value | Probe `run` | Run test process in high priority class; set automatically by `pressure-native.mjs` |
| `ARGUS_PROBE_OBSERVE_PIDS` | Comma-separated PIDs | Probe `run` | Sample resources for additional processes and record under `observedProcesses` |
| `ARGUS_PROBE_STACK_FILE` | Output file path | Probe `run` | Sample call stacks of the UI thread and `VSyncProvider` thread into this file |
| `ARGUS_PROBE_CLOCK_DLL` | Path to `clock-hook.dll` | Probe `run` | Inject into the test instance upon receiving the `clock` command to accelerate its clock |
| `ARGUS_TEST_CLOCK_RATE` | Integer 1–3600 | Injected `clock-hook.dll` | Clock acceleration multiplier |
| `ARGUS_TEST_CLOCK_LOG` | Non-existent file path | Injected `clock-hook.dll` | Clock log output file, one JSON line per second |
| `ARGUS_PROBE_CAPTURE` | `print` | Probe `capture`, `capture-flyout`, `capture-window` | Capture via `PrintWindow` instead of Windows.Graphics.Capture |

Additional notes:

- `ARGUS_PROBE_PERFORMANCE_CORES`: The probe reads back affinity after setting it and records the mask in the `started` event. Single processor group only.
- `ARGUS_PROBE_OBSERVE_PIDS`: Observed processes are not added to the Job. The probe's `observe` command can replace this set while running.
- `ARGUS_PROBE_STACK_FILE`: Starts sampling 2 seconds after locating the window, roughly every 10 ms for up to 40 seconds, x86_64 only. Symbols are resolved from the output file's directory.
- `ARGUS_PROBE_CLOCK_DLL`: Restricted to `--test` instances with isolated test identifiers; set automatically by `leak-native.mjs`. When set, `perf-native.mjs` sends `clock` at the end of warm-up.
- `ARGUS_TEST_CLOCK_RATE`, `ARGUS_TEST_CLOCK_LOG`: If either is missing, the multiplier is out of range, or the log file cannot be created, the clock hook is not installed and the probe exits with an error.
- `ARGUS_PROBE_CAPTURE`: Uses `PrintWindow` with `PW_RENDERFULLCONTENT` to compare results between capture methods. `capture-preview` ignores this variable.

Because release builds strip symbols, use [Quick Builds](build.md#quick-builds) for call-stack sampling; `quick` retains line tables and symbol files, and `perf-native.mjs` copies the adjacent `argus.pdb` into the output directory.

When `ARGUS_PROBE_CAPTURE` is unset, the probe falls back to `PrintWindow` only if Windows.Graphics.Capture rejects the window (for example, on hosted CI runners). Both methods produce identical dimensions, but 1-pixel borders and rounded corners differ, so compare only within the same capture method.

## Test Instances

| Variable | Value | Purpose |
| --- | --- | --- |
| `ARGUS_TEST_HISTORY` | `1` | Allow test instances to record history |
| `ARGUS_TEST_SIGNATURES` | `1` | Allow test instances to verify program file digital signatures |
| `ARGUS_TEST_TRAY_DELAY_MS` | Integer 1–10000 | Fault injection: sleep this many milliseconds on every tray call before reporting success |
| `ARGUS_TEST_BACKDROP_BUILD` | Windows build number | Debug isolated test instances only: determine system backdrop support using this build number |
| `ARGUS_TEST_SYSTEM_ANIMATIONS` | `1` or `0` | Debug isolated test instances only: use this instead of the Windows **Animation effects** setting, where `1` means on |
| `ARGUS_TEST_DATA_ROOT` | Folder path | Redirect config and local data for isolated test identifiers under this folder |

Additional notes:

- `ARGUS_TEST_HISTORY`: Instances launched with `--test` or `--fixture` disable history writing by default; `perf-native.mjs --history` sets this automatically.
- `ARGUS_TEST_SIGNATURES`: Instances launched with `--test` do not verify in the background by default, so file-reading overhead does not mix into measurements; the selected process's program is still verified. Instances launched with `--fixture` never verify.
- `ARGUS_TEST_TRAY_DELAY_MS`: Restricted to `--test` instances with isolated test identifiers; set automatically by `resilience-native.mjs --tray-delay`.
- `ARGUS_TEST_BACKDROP_BUILD`: Included in `backdrop-fallback.json`.
- `ARGUS_TEST_SYSTEM_ANIMATIONS`: Hosted CI runners turn animation effects off, so reading cards do not fade or slide; `desk-detail.json` and `taskbar-detail.json` include `1`. The three animation options not set individually on the Settings page also take their defaults from this value.

`ARGUS_TEST_DATA_ROOT` supports sandboxes that cannot write to the user profile (for example, `target\test-profiles`). Config and local data for isolated test identifiers (`dev.argus.taskmanager.test.<tag>`) are placed under `<root>\APPDATA\<id>` and `<root>\LOCALAPPDATA\<id>`.

This keeps real `%APPDATA%` and `%LOCALAPPDATA%` untouched and does not affect other identifiers. Set `ARGUS_TEST_DATA_ROOT` before launching test scripts so they write settings, clean directories, and forward the variable consistently.

> [!IMPORTANT]
> Do not set `ARGUS_TEST_DATA_ROOT` when comparing against older builds that predate this variable.

With mock snapshots, `inspectLayout.tableCsv` contains exported table data and `inspectLayout.editor.settingsScrolls` reports whether the settings area in the monitor editor scrolls. See [Layout inspection fields](gpui/test-controls.md#layout-inspection-fields).

On the CPU details page, `inspectLayout.performance.sensorScroll` gives the horizontal offsets of the three sensor tables and the page's vertical offset.

On the Performance page, `inspectLayout.performance` also exposes `pinnedUnit` (identifies the active unit even when `pinnedTimestamp` is `null`, except on Battery where it is `null`), `pinnedTimestamp` (pinned Unix ms or `null`), `unitPanelCompact`, `unitPanelFilter`, and `unitPanelRows`.

## Language

`ARGUS_LOCALE` takes a locale tag such as `en-US`. It controls dev-script prompt language and the initial locale of processes without a configured language (`cargo test`, handle-scan child processes).

The application UI language comes from settings, falling back to the Windows display language; see [Internationalization](i18n.md).

## Build and Release

| Variable | Value | Purpose |
| --- | --- | --- |
| `ARGUS_BUILD_METADATA` | Dot-separated identifiers, may be empty | Override SemVer build metadata; see [Commits and Releases](release.md) |
| `ARGUS_CACHE_AUTO` | `0` | Disable local [automatic stale build cache reclamation](build.md#reclaiming-stale-cache) while keeping manual preview and cleanup available |
| `ARGUS_CACHE_DEBUG_GIB`, `ARGUS_CACHE_CHECK_GIB` | Integer 1 to 8192 | Set cache budgets in GiB for the debug and check target directories respectively |
| `ARGUS_CACHE_QUICK_GIB`, `ARGUS_CACHE_RELEASE_GIB` | Integer 1 to 8192 | Set cache budgets in GiB for the `quick` and release target directories respectively |
| `ARGUS_BUILD_ASSETS` | Directory containing `argus-taskmgr-launcher.exe` and `argus-taskmgr-recover.exe` | Directory from which the build script embeds Task Manager helpers into `argus.exe` |
| `ARGUS_NSIS` | Path to `makensis.exe` | Preferred NSIS compiler |
| `ARGUS_SIGNING_PRIVATE_KEY`, `ARGUS_SIGNING_PRIVATE_KEY_PASSWORD` | Update signing private key and password | Release workflow only; see [Commits and Releases](release.md) |
| `ARGUS_LAB_CONFIG` | Path to `config.json` | Configuration for the [lab VM](performance/vm.md#managing-the-lab-vm) and the [build machine](remote-build.md#configure-the-build-machine) |
| `ARGUS_DISPOSABLE_MACHINE` | `1` | Allow machine-mutating test scripts to run locally; lab VMs only |
| `ARGUS_DOCS_DEV_REF` | Git ref | Git ref used for website dev documentation; set by the website workflow |
| `ARGUS_NEXT_DIR` | Directory relative to `website/` | Next.js output directory for the website (default `.next`) |

When `ARGUS_BUILD_ASSETS` is unset, release and `quick` builds read from their respective Cargo target directories, requiring `argus-service` binaries to be built under the same profile first; debug builds do not embed helpers.

> [!CAUTION]
> Never set `ARGUS_DISPOSABLE_MACHINE=1` on a development machine: upgrade, privileged-service, and live-test scripts will modify the machine.

`upgrade-smoke.mjs`, `privileged-smoke.mjs`, and `live-tests.mjs` run tests only in GitHub Actions or with `ARGUS_DISPOSABLE_MACHINE=1`. See [Running in a Lab VM](release.md#running-in-a-lab-vm). The `--list` and `--build-only` modes of `live-tests.mjs` run no tests and work in other environments.

To run a second website dev server concurrently, set `ARGUS_NEXT_DIR` to another directory (such as `.next-<name>`) and pass `start-website.bat dev --port <port>`. Delete that directory when done and revert the matching `include` entry added by Next.js to `website/tsconfig.json`. `website/scripts/build.mjs` ignores this variable and always uses `.next`.

## Fuzz testing

Tests whose names start with `fuzz_` read these variables. See [Fuzz testing](README.md#fuzz-testing) for usage. The script `scripts/fuzz.mjs` sets the first three.

| Variable | Value | Purpose |
| --- | --- | --- |
| `ARGUS_FUZZ_SECONDS` | Positive integer in seconds | Time per target. When unset, run a fixed number of cases. |
| `ARGUS_FUZZ_SEED` | Nonnegative integer | Random seed, defaulting to 1 |
| `ARGUS_FUZZ_OUT` | Directory | Save failing inputs |
| `ARGUS_FUZZ_INPUT` | File path | Run only the input from this file |

The `argus-plugin` target reads only `ARGUS_FUZZ_SECONDS` and `ARGUS_FUZZ_SEED`.

## Specific Tests Only

The following variables are read only by `#[ignore]` tests or environment-specific tests and are not needed for regular `cargo test`.

> [!CAUTION]
> Run tests that read `ARGUS_VM_TEST` only in a disposable VM. `vm_registration_security` and `vm_ambiguous_account_principal` register temporary scheduled tasks. `vm_dump_reach` creates a dump of a specified process. `an_animated_window_pauses_without_a_compositor` terminates Desktop Window Manager and briefly suspends `winlogon.exe`.

| Variable | Value | Crate | Test |
| --- | --- | --- | --- |
| `ARGUS_SERVICE_SOAK_SECONDS` | Integer 5–300 | `argus-service` | `slow_native_reads_leave_the_pipe_responsive_and_keep_recent_snapshots` |
| `ARGUS_TASKBAR_SAMPLES` | PNG output path | `argus` | `cargo test -p argus --lib taskbar_samples -- --ignored` |
| `ARGUS_TASKBAR_PARTS` | Positive integer (sample count) | `argus` | `cargo test -p argus --lib read_this_desktops_taskbars -- --ignored` |
| `ARGUS_TASKS_HOST` | Built `argus.exe` | `argus-app` | `live_shell_helper` |
| `ARGUS_TEST_LAUNCHER` | Built release launcher | `argus-service` | `release_launcher_runs_normally_and_after_debug_detachment` |
| `ARGUS_PAWNIO_SAMPLES` | Extracted official installer sample dir | `argus-service` | `official_driver_samples` |
| `ARGUS_VM_TEST` | `1` | `argus-service`, `argus-core`, `argus-app`, `argus` | Scheduled tasks, process dumps, cross-account environments, and Desktop Window Manager termination |
| `ARGUS_VM_ACCOUNT` | Lab account name | `argus-service`, `argus-app` | Both scheduled-task tests and cross-account environment test |
| `ARGUS_VM_COM_MODE` | `fixed`, `identify`, or `anonymous` | `argus-service` | `vm_registration_security` |
| `ARGUS_DUMP_EXPECT` | Comma-separated `pid=result` | `argus-core` | `vm_dump_reach` |
| `ARGUS_DIAGNOSTIC_TEST_IDENTITY` | Shared file path across two runs | `argus-service` | Diagnostics module VM test |
| `ARGUS_HISTORY_TEST_REAL_FILES` | `1` | `argus-core` | `damaged_files_through_queries_and_reopen` |
| `ARGUS_HISTORY_TEST_SECOND_VOLUME` | Directory on another volume | `argus-core` | Cross-volume history move test |
| `ARGUS_TEST_PROGRAM_WATCH_OUTPUT` | Output file path | `argus-core` | Program watch test |

Purpose of each test variable:

- `ARGUS_SERVICE_SOAK_SECONDS` enables timed runs and sets the slow-read phase duration in seconds.
- `ARGUS_TASKBAR_SAMPLES`: Renders sample sheets for all taskbar monitor styles plus a 4x zoomed image.
- `ARGUS_TASKBAR_PARTS`: Reads part positions and query durations across taskbars on the current desktop read-only, without modifying the taskbar.
- `ARGUS_TASKS_HOST`: Tests launching its helper process through the desktop shell.
- `ARGUS_VM_ACCOUNT`: `vm_ambiguous_account_principal` requires this account name to match the computer name.
- `vm_reads_the_other_accounts_loaded_environment`: Runs under standard privileges with the target lab account's profile loaded, user environment variable `ARGUS_VM_PROFILE=loaded`, and a one-time password passed on stdin.
- `ARGUS_VM_COM_MODE`: Defaults to `fixed`; `identify` and `anonymous` call `CoInitializeSecurity` with the corresponding impersonation level first.
- `ARGUS_DUMP_EXPECT`: Expected outcome is `snapshot`, `direct`, or an action-error kind (such as `accessDenied`). The test's own child process is always checked against `snapshot`.
- `ARGUS_DIAGNOSTIC_TEST_IDENTITY`: Written by the elevated test and read back by the standard-account test.
- `ARGUS_HISTORY_TEST_REAL_FILES`: Runs all corruption cases against real files.
- `ARGUS_HISTORY_TEST_SECOND_VOLUME`: Places the move destination in this directory to cover cross-volume moves.
- `ARGUS_TEST_PROGRAM_WATCH_OUTPUT`: Writes the observation view as JSON.
