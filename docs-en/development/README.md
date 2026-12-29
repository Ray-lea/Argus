# Development Guide

This page lists development environment requirements and common commands, explains how development builds run, and describes tools for verifying collected data and analyzing crash dumps.

## Environment Requirements

Developing on Windows requires the following tools:

- Visual Studio C++ Build Tools.
- Rust with the stable MSVC toolchain. See [Cargo.toml](../../Cargo.toml) for the minimum version and [.rust-version](../../.rust-version) for the CI version.
- Node.js: see [.node-version](../../.node-version) for the version.
- pnpm: see [package.json](../../package.json) for the version.
- NSIS 3.13: required for building installers. Install to the default directory, or point `ARGUS_NSIS` to `makensis.exe`.

Set the MSVC toolchain override in the repository directory:

```powershell
rustup override set stable-x86_64-pc-windows-msvc
```

Build artifacts and verification outputs are stored in `target/`; see [Build Directory and Cache](build.md#build-directory-and-cache).

## Common Commands

The table below lists commands used in daily development, all run from the repository root:

| Command | Purpose |
| --- | --- |
| `start.bat`, `start.bat dev` | Launch the native GPUI development build and watch Rust and resource changes |
| `start-website.bat` | Start the website dev server for live preview of pages, components, styles, and dev docs |
| `start.bat check` | Check locales, formatting, docs, script tests, dependency features, Clippy, and Rust tests |
| `pnpm verify [files...]` | Run only checks affected by changes; see [Running Checks by Changed Files](#running-checks-by-changed-files) |
| `pnpm docs:lint [files...]` | Lint documentation; see [Linting Tools](docs-style.md#linting-tools) |
| `node scripts/fuzz.mjs [targets…]` | Run [fuzz tests](#fuzz-testing) with a time limit |
| `start.bat build` | Build the native release executable `target/release/argus.exe` with embedded Task Manager helpers |
| `start.bat build installer` | Build the native release executable and generate the NSIS installer |
| `start.bat clean` | Clean application outputs while keeping the dependency cache |
| `start.bat clean all` | Clear the entire Cargo build cache |
| `node scripts/vendor-patches.mjs init` | Run once after a fresh clone or on a new machine to create the vendored GPUI upstream branch; see [New clones and switching machines](gpui/vendor.md#new-clones-and-switching-machines) |

## Running Checks by Changed Files

`pnpm verify` runs only the checks relevant to the specified files. When no files are passed, it inspects all workspace changes, including untracked files.

Checks mapped by file type:

- Locales: Biome and translation checks.
- Scripts: Syntax checks and script tests.
- Rust changes trigger formatting checks, Clippy, and tests. Clippy also checks dependent crates. Tests use the English locale used in CI. Changes to `argus-plugin`, `argus-core`, `argus-view-logic`, or `argus-app` also trigger Clippy for a macOS target. See [Toolchain and Release Profile](build.md#toolchain-and-release-profile).
- Dependency manifests trigger [dependency feature checks](build.md#dependency-feature-alignment) and verification of third-party notices.
- UI: Affected UI step files.
- Docs: Documentation lint.

Arguments for `pnpm verify`:

| Argument | Purpose |
| --- | --- |
| `--since <commit>` | Also include commits since `<commit>` |
| `--no-ui` | Skip running UI step files |
| `--plan` | List the checks to run without executing them |
| `--local` | Run everything locally even when a build machine is configured |

Path-to-check mappings are defined in `scripts/lib/verify.mjs`.

With a build machine configured, Clippy and Rust tests run there. See [Building and testing on a remote machine](remote-build.md).

## Module Dependency Cycles

`node scripts/module-cycles.mjs` lists dependency cycles among top-level modules in each crate, along with the files and lines forming each cycle. Currently no crate has cycles and the baseline `scripts/module-cycles.json` is empty. Script tests enforce this baseline, and `pnpm verify` runs the check whenever source files in those crates change.

When a module introduces a cycle, the check fails and prints the offending references. Break one direction of the cycle instead of adding it to the baseline, typically in one of three ways:

- Move shared types into a module both sides already depend on, keeping re-exports at the original path (for example, `error.rs` in `argus-core`).
- When a lower layer needs to notify an upper layer, pass a callback from the upper layer at installation time (such as `window_motion::install`); place multi-module flows at the crate root (such as `exit_now` in the host).
- Keep the top-level state owner referencing only state types that do not depend back on it: the host's `Host` references `hotkey.rs` and `update_state.rs`, while system integrations that need `Host` live in `shell/hotkey.rs` and `updater.rs`.

The script scans source text for `crate::` and `super::` paths outside test-only code. A path to a name imported or re-exported by the crate root counts as a reference to the module defining that name.

The result is a lower bound on dependencies. The scan omits these references.

- Unqualified names brought into scope by `use super::*` and names re-exported with a glob in the crate root (`pub use module::*`).
- Functions and types defined in the crate root, and macros exported there.

## Fuzz testing

Fuzz tests randomly corrupt real examples of external data and pass them through parsers. They check for crashes, hangs, and excessive allocations caused by damaged length fields. A panic terminates a release build.

Each target is a regular Rust test named `fuzz_*` alongside the code under test. `cargo test` runs a fixed number of cases with a fixed seed and no time limit, so machine load does not change the case sequence. Use the script for longer runs.

```powershell
node scripts/fuzz.mjs                              # All targets, 60 seconds each
node scripts/fuzz.mjs history watch --seconds 600   # Names containing history or watch, 10 minutes each
node scripts/fuzz.mjs --list                       # List targets
```

| Option | Purpose |
| --- | --- |
| `--seconds <seconds>` | Time per target, 60 by default |
| `--seed <integer>` | Random seed, defaulting to the current time. Reuse a seed to replay cases in order. |
| `--jobs <count>` | Concurrent targets, defaulting to half the processor count, up to eight |
| `--output <directory>` | Logs and failing inputs, defaulting to `target/fuzz` |

Timed runs check for hangs. An input fails if it takes over 1.5 seconds on three consecutive attempts. The script terminates a target if it fails to return within 45 seconds.

### Reproduce a failure

A failed target prints the failure location, stack trace, and minimized input. It saves the input in `<output>/<name>/<kind>-<number>.bin`, where `<name>` is the first argument to `Fuzz::new`. Set `ARGUS_FUZZ_INPUT` to run just that input.

```powershell
$env:ARGUS_FUZZ_INPUT = "D:\Argus\target\fuzz\host-import-time\panic-0.bin"
cargo test -p argus --lib fuzz_import_dialog_time -- --nocapture
```

Commit a regular regression test explaining the failing case alongside the fix.

### Add a target

Write the target with `argus-fuzz`. The script discovers tests by name without registration.

```rust
#[test]
fn fuzz_saved_columns() {
    argus_fuzz::Fuzz::new("view-saved-columns", [r#"{"name":180}"#])
        .json()
        .run(|input| {
            std::hint::black_box(parse(input));
        });
}
```

Follow these guidelines when writing a target.

- Provide valid samples covering each variant of the format. Use `words` for keywords and `json` to mutate JSON values in half the cases.
- For checksummed data, recalculate the checksum after mutation so cases reach the parser.
- For functions that take numbers, use `Fuzz::values` and `Source` to extract values from the input.
- For slow cases, use `cases` to keep the target within about one second in `cargo test`.
- Keep the system unchanged and avoid accessing paths from inputs. They may point to network locations.

Dependency restrictions keep `argus-fuzz` out of `argus-plugin`. Its `fuzz_language_plugins` target reads the same [environment variables](environment.md#fuzz-testing).

## Development Build

The development build is started with `start.bat`. After each successful build, the dev script copies the EXE into an isolated directory and requests the previous dev instance to exit; if compilation fails, the running instance remains usable. Separate workspaces use separate settings and single-instance locks.

The terminal displays the PID, build result, and exit status while continuing to watch source files. The dev build shows the main window by default, or starts hidden when passed `--hidden`. Press Ctrl+C to end the development session.

### Development privileged service

In the window launched by `start.bat`, open **Settings → Permissions** and install or update the development privileged service once. Keep the terminal running. After each successful rebuild, the script signs the executable copy with the session key. The installed service accepts subsequent builds with compatible protocols.

> [!CAUTION]
> The development service trusts builds signed during this watch session. Enable it only in a trusted workspace and protect the sources, build tools, and output directory. Signed copies retain access after the watcher exits until the service is updated or removed.

Restarting `start.bat` generates a new key. When switching sessions or workspaces, click **Update service** in the target window. If the service is connected and the versions match, **Update manually** refreshes the service code when needed. Routine rebuilds retain access. Updating requires administrator approval.

If every rebuild prompts for an update, look for “Automatic rebuilds share that authorization” in the startup terminal. A running watcher retains its original scripts. Press Ctrl+C in the original terminal, restart `start.bat`, and update the service once from the new window.

`start.bat dev --once` and Cargo binaries launched directly use whole-file verification. The development service `ArgusPrivilegedDev` runs independently of the release service `ArgusPrivileged`. See [Client verification](../architecture/privileged-service.md#client-verification).

### Pausing Automatic Rebuilds

When a change spans multiple files or leaves source code temporarily uncompilable, pause automatic rebuilds and resume once finished:

```powershell
node scripts/dev-hold.mjs on [--minutes N] [reason]   # Pause automatic rebuilds
node scripts/dev-hold.mjs off                         # Resume automatic rebuilds
node scripts/dev-hold.mjs                             # Show current hold status
```

The script combines edits during a hold into one rebuild and restart. Holds expire after 20 minutes by default, with a maximum of 120 minutes. An active build continues. Edits queued during compilation wait until the hold ends.

### Prompt Language

Console prompts in the dev script check `ARGUS_LOCALE` first (see [Environment Variables](environment.md#language)) and otherwise follow the Windows display language (Chinese locales display Simplified Chinese; all others display English). To switch temporarily in PowerShell or cmd:

```powershell tab="PowerShell"
$env:ARGUS_LOCALE = "zh-CN"
```

```bat tab="cmd"
set ARGUS_LOCALE=zh-CN
```

Batch scripts automatically restore the console code page upon exit; files generated by scripts (third-party notices, README assets, etc.) follow their own language rules and are unaffected by the prompt language.

### Clearing Development Data

Data format and protocol version numbers change at most once since the previous release tag, and subsequent breaking changes within the same release cycle reuse that version number. Files written by earlier dev builds may therefore become unreadable. The dev script clears these files rather than the application deleting them.

How the dev script clears development data:

- `scripts/dev-data.json` records a revision number for each data category.
- Before launching a new build, the script compares revisions against `dev-data.json` in the dev config directory and deletes files in the history directory for any category whose revision changed (`history` covers daily files and sidecars; `watch` covers process-watch files).
- The script operates only on dev identifiers prefixed with the release identifier and never deletes when the history directory matches an installed Argus instance.

Outside the dev script, `node scripts/dev-data.mjs` performs the same check, and `node scripts/dev-data.mjs clear <category>` clears a category immediately.

> [!IMPORTANT]
> Exit any Argus instance using that identifier before running `node scripts/dev-data.mjs clear <category>`.

## README Assets

The following commands generate images used in all language READMEs (root `README.md` and `readme/`):

| Command | Generated output |
| --- | --- |
| `node scripts/readme-previews.mjs` | Light and dark Processes page screenshots for Chinese and English READMEs from the current release build |
| `node scripts/readme-features.mjs` | Light and dark animated feature demos for every language README, pulling UI strings from `locales/` |
| `node scripts/supporters.mjs` | Per-language supporters and acknowledgments cards from `website/src/data/supporters.json` |
| `node scripts/lang-bar.mjs` | Light and dark language navigation tiles for the top of each language README, with copy from `scripts/lib/lang-bar.mjs` |
| `node scripts/site-badge.mjs` | Light and dark website badge tiles for the top of each language README, with copy from `scripts/lib/site-badge.mjs` |

Feature demos are saved to `docs/images/features/`, language navigation tiles to `docs/images/languages/`, and website badges to `docs/images/website/`. `supporters.mjs`, `lang-bar.mjs`, and `site-badge.mjs` also rewrite the corresponding blocks or links in each README.

## User Guide Screenshots

`node scripts/guide-shots.mjs` uses a `quick` build and the README preview mock desktop to capture light and dark user-guide screenshots into `docs/images/guide/`. The window is 1280 × 800 logical pixels (physical dimensions scale with display DPI); captured pages and actions are defined in `scripts/lib/guide-shots.mjs`. For markup conventions, see [Screenshots](docs-style.md#screenshots).

## How README Previews Are Generated

README preview screenshots are generated on Windows 11 with transparency effects enabled. The probe keeps the test window at the bottom of the Z-order and sends `WM_NCACTIVATE` so Windows renders active Mica, comparing it against an inactive capture of the same theme while keyboard focus stays in the active app.

On export, the probe samples the window in 16-bit float to preserve the Mica backdrop gradient and writes sRGB PNGs with ordered dithering. The backdrop color is anchored to native SDR readings, while all other regions use raw window pixels directly.

The five curves replay 60 consecutive ~1-second samples from `tools/window-probe/fixtures/readme-trace.json`, preserving relative sample timestamps, CPU and GPU usage, memory ratio, disk read/write rates, and network send/receive rates. Memory ratio scales to the mock machine's capacity, and the process table distributes load according to mock process shares. Application icons are extracted from the corresponding Windows executable icon resources.

After UI updates, rerunning the same command produces directly comparable before-and-after previews from the exact same dataset.

## Verifying Collected Data

Examples in `argus-core` and `argus-service` print collected data directly. The privileged service rejects direct requests from standalone example binaries because their executable files differ from Argus. Use Argus itself for service readings and [isolated pipe tests](../architecture/privileged-service.md#unit-tests) to check concurrency, authorization, and caching.

Common examples include the following.

```powershell
cargo run -p argus-core --example dump --release                                # Processes sorted by CPU
cargo run -p argus-core --example cpu_idle --release -- 30                      # Second-by-second comparison of CPU usage vs. legacy idle counters, % Processor Time, Utility, process totals, and idle cycles
cargo run -p argus-core --example process_columns --release                     # Extra process counters and sampling duration
cargo run -p argus-service --example process_users                              # Compare counts of locally and service-resolved usernames without printing names
cargo run -p argus-core --example sampling_cadence -- 120 --trace               # Snapshot intervals, per-stage durations, and stale process counts
cargo build -p argus-core --example process_sources --release                   # Build standard-user process source comparison tool
node scripts/process-sources.mjs comparison --samples 60 --interval 1000        # Alternating 3-way collection and value verification
cargo run -p argus-core --example gpu_memory --release -- <PID>                 # Per-process GPU memory vs. native budget usage
cargo run -p argus-core --example hardware --release                            # CPU, sensors, memory, disks, network, GPU, NPU, battery, plus all energy meters and thermal zones (sensor sources line)
cargo run -p argus-core --example hardware --release -- --details               # Per-slot memory parameters and six consecutive GPU detail samples
cargo run -p argus-core --example disk_details --release -- 0                   # Single-shot details and query latency for disk 0
cargo run -p argus-service --example network_cadence --release -- 500           # Compare network sampling paths
cargo run -p argus-service --example sensor_cadence -- 60                       # Sensor client polling and service unavailability
cargo run -p argus-core --example m3 --release                                  # Services, startup items, connections, and one file-lock query
cargo run -p argus-core --example lockers -- C:\Windows\System32\ntdll.dll      # Processes locking a specific file
cargo run -p argus-core --example gpu_processes --release                       # Per-process GPU usage and collection duration
cargo run -p argus-core --example gpu_diagnostics --release -- <PID> 10         # Continuous comparison of a process's GPU engines, overall timing, and NVML
cargo run -p argus-core --example gpu_compute --release                         # NVIDIA Turing and newer: bounded CUDA test workload
cargo run -p argus-core --example app_windows --release                         # Processes grouped under Apps (with taskbar windows) and lookup duration
cargo run -p argus-core --example sessions --release                            # Signed-in user sessions, process counts per session, and enumeration duration
cargo run -p argus-core --example signatures --release                           # Count running images per signature status and time checks and cache hits
cargo run -p argus-core --example history --release -- 60                       # Record 60 seconds of history: per-sample cost, frame size, query latency
cargo run -p argus-core --example history_switch --release -- <history-copy>    # Query latency across History page ranges (5 min to 7 days) at chart width
cargo run -p argus-core --example cpu_identity --release                        # CPU model, base clock and source, processor counts, and Windows idle-state residency
cargo run -p argus-core --example process_watch --release                       # Live process observation test using a self-spawned helper process
cargo run -p argus-core --example snapshot_trace --release -- record <seconds> <output-file> # Record one anonymized snapshot per second for history write replay; use check <file> to validate, keys to list fields
cargo run -p argus-service --example sensor_bridge --release                    # Sensor snapshot serialization latency, bridge overhead with kernel sensors off, and GPU vendor library readings
cargo run -p argus-service --example pawnio_package --release -- <installer>    # Verify PawnIO installer digest and Windows signature without running it
```

Passing `--download-check` to `pawnio_package` verifies the official downloaded installer. For privileged-service examples (`sampling_bridge`, `handle_lockers`, `inspect_process`, `network_provider`, and `admin_startup`), see [Example Programs](../architecture/privileged-service.md#example-programs).

The subsections below detail arguments and outputs for selected examples.

### Process Collection

`sampling_cadence` samples once per second for `<count>` iterations (1–300). `--trace` logs start, end, and duration of fixed collection stages, outputting only timestamps, sequence numbers, and counts so native query latency can be separated from UI refresh issues. Native queries and snapshot collection may run on different threads, so stage records are paired by name.

`process_sources` compares three collection paths: full `SystemProcessInformation` snapshots, identity-only `SystemBasicProcessInformation` enumeration, and a lightweight roster plus cached-handle per-process counters. `process-sources.mjs` runs forward and reverse rounds, discarding three warm-up samples per leg, and records wall-clock time, thread and process CPU time, permission coverage, memory, and handle overhead. On timeout, it terminates only the collector process it spawned.

Results are written to `target/process-source-validation/<tag>/report.html` and JSONL in the same directory; append `--report-only` to regenerate the report from existing logs. The tool runs with standard privileges, adjusts only its own power throttling, makes no system configuration changes, and does not contact the privileged service.

Coverage differs across the three paths:

- The lightweight roster provides only PID, parent PID, and instance sequence.
- The per-process path collects cumulative CPU time, EX2 private working set, working set, commit, generic I/O, and handle count. Disk-specific bytes, cycle-based CPU usage, thread count, and suspended state still require other sources.
- A separate `compare` phase brackets per-process readings between two full snapshots, matching instances by creation time to check cumulative CPU/I/O counter bounds and memory deltas; the test process itself is excluded from numerical checks.

Each path's capability is determined from actual call outcomes, preserving raw error codes when an API is unsupported.

`node scripts/test-process-roster.mjs <tag> target/debug/argus.exe` launches an isolated, non-activated development test window and delays full-counter replies. It creates and terminates only its own idle Node child processes to verify prompt roster additions and removals, selection persistence once counters arrive, that late replies never resurrect exited processes, and that system curves keep updating. The test-delay hook is exposed only in debug `--test` instances; window captures and results go to `target/native-validation/<tag>`, and test config is cleaned up on exit.

### Disks and Sessions

`disk_details` runs once with standard privileges for a physical disk index, prints JSON along with each query's status and latency, and exits. It is independent of the application and background sampling and never alters device settings.

- Serial numbers are redacted by default; pass `--include-serial` when verifying device identity.
- `--extended` executes the fixed read-only ATA, SAT, and SCSI queries used by the privileged service under the current process's privileges, returning the corresponding status when permissions are insufficient.

`sessions` replaces account names with letters by default so output can be attached directly to bug reports; pass `--names` to display `DOMAIN\Account`.

### Sensors

`sensor_cadence` polls through the nonblocking client once per second by default. The argument sets the sample count (1–300). Development and release builds contact their respective services. The example leaves services and drivers untouched. A service with client verification rejects the example, so an unavailable result in this case is independent of driver health.

Output includes sensor status, package temperature, valid counts per core field, core indices, metric kinds, and request latency. Arguments for `sensor_cadence`:

| Argument | Purpose |
| --- | --- |
| `--direct` | Compare against raw service replies |
| `--memory` | Print memory timings, temperatures, and collection status from regular sampling; combine with `--direct` to measure combined latency across both service requests |
| `--collector` | Include full process and device collection on the client path to test the impact of long queries |
| `--pause` | Pause consumption mid-run for 20 seconds to verify independent polling |

### Network

Running `network_cadence` with no arguments launches the native diagnostics entry point, writing `network-launcher.log` and a `network-results-*` directory alongside the executable (or in the system temp directory if the program directory is read-only). It sequentially compares the existing service, local full snapshots, half-second refreshes, and raw ETW byte counts using loopback-only traffic with a 60-second timeout per test. Local ETW collection requires appropriate permissions.

Single-test arguments are `<interval-ms> <duration-s>`, and automated runs can pass `--suite --no-wait`. Additional arguments for `network_cadence`:

| Argument | Purpose |
| --- | --- |
| `--collector` | Re-collect a full process snapshot on every round |
| `--local` | Use an independent ETW session |
| `--local --raw-local` | Print raw byte counts |
| `--local --dual-local` | Start two independent sessions simultaneously, stop one at second 8, and verify the other keeps collecting |
| `--alternating` | Alternate test traffic every 500 ms to verify rates are recalculated on each refresh |

Low-latency event delivery uses the [ControlTrace FLUSH operation](https://learn.microsoft.com/en-us/windows/win32/api/evntrace/nf-evntrace-controltracew) on a dedicated thread.

The `network_provider` example compares raw manifest-provider subscriptions, synchronous enablement, full filtering, and private system network channels, logging event metadata, lost-event counts, and test-process send/receive bytes:

```powershell
cargo run -p argus-service --example network_provider --release -- --no-wait
```

For system channel isolation, see [Configuring and Starting a SystemTraceProvider Session](https://learn.microsoft.com/en-us/windows/win32/etw/configuring-and-starting-a-systemtraceprovider-session).

### GPU

`gpu_diagnostics` outputs timestamped JSONL containing the target process's engine identities, counter intervals, system-wide utilization, and available NVIDIA core readings. Keep the workload constant when comparing, and verify matching adapters, engines, and sampling intervals.

`gpu_compute` repeatedly submits 40 ms CUDA bursts over 12 seconds with 160 ms pauses between bursts. Actual GPU utilization is governed by the hardware counters.

### Startup Diagnostics

The standalone startup diagnostics tool reuses the host's static VC runtime configuration. Build the helper binaries required by release host builds first, then build the diagnostics tool:

```powershell
cargo build -p argus-service --bins --release
cargo build -p argus --example startup_diagnostics --release
```

Specify `--stage collector|gpu-windows|nvml --output <new-log-file>` when running; each invocation runs a single branch:

- `collector`: Create the full collector and take one snapshot.
- `gpu-windows`: Run Windows GPU queries without loading NVML, ADL, or IGCL.
- `nvml`: Initialize only the NVIDIA SDK and run its existing queries.

The tool creates no UI, does not contact the privileged service, and does not enable network ETW. Stage entries flush synchronously to disk; it refuses to overwrite an existing output file and skips collection if required arguments are missing. For isolated UI-side graphics checks, see `--fixture` and `--startup-trace` in [Startup arguments](gpui/verification.md#startup-arguments).

## Analyzing Crash Dumps

When a user reports a BSOD or GSOD, ask for the dump file from `C:\Windows\Minidump` and analyze it with `triage-dump.mjs`. The script requires no debugger and only reads the dump file:

```powershell
node scripts/triage-dump.mjs <dump-file>
```

> [!CAUTION]
> Output contains driver and process names from the reporter's machine and is for triage only. Never paste it verbatim into public issues or commits, and never commit dump files or triage output to the repository.

### Output Contents

The output includes:

- Stop code and parameters
- System time and uptime
- Image name of the faulting thread's process
- Processor context and trap frame location
- Addresses on the faulting thread's stack pointing into loaded drivers (`module+offset`, collapsing consecutive addresses from inner to outer; includes stale stack values, so read the overall driver chain)

### Subcommands

Additional subcommands support deeper inspection:

| Subcommand | Purpose |
| --- | --- |
| `drivers [regex]` | List loaded drivers and their address ranges |
| `stamps [regex]` | Print driver link timestamps and checksums to identify driver versions |
| `trap` | Read the trap frame and exception record for stop code 0x139 |
| `mem <address> [length]` | Read memory saved in the dump |
| `blocks`, `find`, `scan`, `tail` | Inspect the raw dump layout |

### Storage Controller Drivers

Storage-related crashes also require the reporter's storage controller driver info. Ask the reporter to run this in a standard-privilege PowerShell window:

```powershell
Get-PnpDevice -PresentOnly | ? { $_.Class -in 'DiskDrive','SCSIAdapter','HDC' -or $_.Service -match 'nvme|stor|vmd' } | ft Class, FriendlyName, Service
```
