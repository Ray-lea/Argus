# Probe Commands and Related Tests

This page lists the commands accepted by the window probe, along with tests and tools that exercise UI platform paths or generate UI assets.

In 4K chart experiments, set `ARGUS_GPUI_CHART_DECISIONS=1` to correlate native `mark` events with adjacent layer-admission and allocation events; see [Foreground and surface reclamation](../performance/frame-trace.md#foreground-and-surface-reclamation).

## Probe commands

`run` defaults to a 10-minute timeout. When `--stop-after` is specified, the probe waits an additional 30 seconds beyond the instance exit deadline, up to 3 hours total, supporting two-hour memory comparisons within a single process.

The `probe` key of a step sends one command line to the probe; see [Step keys](verification.md#step-keys). All commands except `app`, `mark`, `observe`, `commit-limit`, and `clock` take effect only after the main window appears.

| Command | Purpose |
| --- | --- |
| `app <JSON>` | Forward one line of test-control JSON to the test instance's standard input |
| `size <width> <height>` | Resize the client area to these logical dimensions and emit `resized`. Converted to physical pixels using the window DPI and rounded up; identical to physical dimensions at 100% scaling |
| `size <width> <height> px` | Resize the client area to these physical dimensions and emit `resized`. Used by measurements that require a fixed pixel count, such as `perf-native.mjs` and its scenarios |
| `move <dx> <dy>` | Move the window by up to 32 pixels in each direction |
| `hide` | Hide the window |
| `show` | Show the window at the bottom of the z-order without activating it, emitting `restoring` |
| `close` | Send `WM_CLOSE` as if clicking the close button; when a monitor is showing and closing is set to exit, a confirmation appears instead of exiting (see below) |
| `minimize` | Minimize the window without activating another window |
| `begin-move`, `end-move` | Send `WM_ENTERSIZEMOVE` and `WM_EXITSIZEMOVE` to simulate starting and ending a window drag |
| `preview-active`, `preview-inactive` | Send `WM_NCACTIVATE` on a Mica window to toggle border appearance without moving input focus, emitting an event of the same name |
| `mark <tag>` | Immediately record a resource sample (process, GPU, threads, and capture stats) and emit `mark` |
| `watch`, `unwatch` | Start or stop observing presented frames of the window; stats are included with `sample` and `mark` |
| `stall-ui <ms>` | Suspend the UI thread for that duration (up to 10 seconds) and emit `ui-stall` |
| `observe <pid,…>` | Replace the set of additionally observed processes |
| `commit-limit <MiB>` | Set the test job's commit limit (128 MiB to 2 GiB) |
| `clock` | Install the clock hook; see [Environment variables](../environment.md#window-probe) |

`size` uses logical pixels, consistent with `window` in step files, `--width` and `--height` in `ui-shots.mjs`, and UI layout, so the same step file produces the same layout at any display scale. `width` and `height` in `resized` are the resulting physical client-area dimensions, `dpi` is the window DPI, and `qpc100ns` is when the resize took effect. `shown` also includes `dpi`.

Older probe binaries interpret `size` as physical pixels and omit `logicalSize` from `started`. Scripts such as `ui-shots.mjs` and `perf-native.mjs` require rebuilding when they encounter such a probe. When a worktree lacks its own probe, scripts borrow the main checkout's probe (`scripts/lib/window-probe.mjs`), which must likewise be rebuilt if outdated.

`record` and `stop` are sent by the scripts themselves and are not accepted by a step's `probe` key. `stop` closes the instance via `WM_CLOSE`, which shows a confirmation when a monitor is showing (as with `close`), so `ui-shots.mjs` sends the `exit` test control first. The recording command is `record [--from-first-frame] <dir> <ms> [left top width height]`. Starting a new recording writes the previous one out in the background.

Screenshot and image commands (`capture`, `capture-flyout`, `capture-window`, `capture-preview`, `compare`, `crop`, `sheet`, `frame-contrast`, `track-chart`) can be run standalone as subcommands. Process inspection commands (`inspect`, `startup`, and `latency`) can also be run standalone as subcommands.

Recording starts timing from capture-session creation by default. With `--from-first-frame`, the probe emits `recording-ready` carrying the directory and the first frame's `qpc100ns` once that frame is received and saved, and measures duration from that frame. Waiting for the first frame after starting the capture session times out after 5 seconds.

## Related tests and tools

With `ARGUS_GPUI_TEST_OUTPUTLESS_RESIZE` set on a test instance, alternate `size` commands can verify large and small resizes on outputless adapters; see [Frame trace records](../performance/frame-trace.md#frame-trace-records) for stage timestamps.

The following tests and tools verify UI platform paths or generate UI assets:

| Test or tool | Purpose |
| --- | --- |
| `cargo test -p argus --test touch_input` | Verify touch pointer-ID reuse, capture loss, multi-touch, tap, double-tap, swipe cancellation, message reentrancy, and long-press menus |
| [`touch-input.json`](../../../tools/window-probe/steps/touch-input.json) | Verify process tree, long-press targets after re-sorting, menus, charts, page scrolling at 150% UI scale, and scrollbar drag and cancel in an isolated window |
| [`cpu-sensors.json`](../../../tools/window-probe/steps/cpu-sensors.json) | Check CPU sensor groups, independent horizontal scrolling in each table, and vertical page scrolling through `inspectLayout.performance.sensorScroll` |
| [`unit-attribution.json`](../../../tools/window-probe/steps/unit-attribution.json) | Check Performance chart pinning, arrow stepping, drag scrubbing, compact toggle, GPU engine and dedicated memory attribution, and Inspect navigation through `pinnedUnit`, `pinnedTimestamp`, `unitPanelCompact`, `unitPanelFilter`, and `unitPanelRows` under `inspectLayout.performance` |
| `cargo test -p argus --test image_atlas_edges` | Read back GPU rendering in an always-hidden window to check all four edges of upscaled, downscaled, translucent, and single-texel images |
| `cargo test -p argus --test display_reentry` | Verify display-callback reentrancy during window updates, coalesced consecutive notifications, nested native message loops, and deferred handling after window close |
| `cargo test -p argus --test frame_reentry` | Verify that frame requests arriving during an app update are deferred until after the update without dropping queued next-frame callbacks |
| `cargo test -p argus --test frame_reentry_native` | Hide and re-show an off-screen, non-activated window inside an app update and verify that frame-by-frame self-rescheduling animations continue running |
| `cargo run -p argus --example display_reentry` | Send `WM_DISPLAYCHANGE` inside a hidden window's initialization callback to verify the real Windows message path |
| `tools/window-probe/steps/backdrop-fallback.json` | Simulate Windows 11 21H2 backdrop capability detection and verify solid-color fallback in light and dark themes |
| [`taskbar-font.json`](../../../tools/window-probe/steps/taskbar-font.json) | Switch taskbar monitor fonts and layouts. Check `editor.settingsScrolls` to see whether all appearance settings fit the default window. |
| `pnpm test:startup` | Run the dev script on an isolated Windows desktop to check window visibility for default launch and `--hidden` |
| `pnpm test:hold` | Run the dev script with a hidden isolated instance to check that file changes during hold do not trigger rebuilds, releasing triggers a single rebuild, and subsequent changes rebuild immediately |

`image_atlas_edges` places high-contrast colors around test tiles to verify that linear sampling stays inside tile bounds and prevents upscaled image edges from bleeding into adjacent icons. The `display_reentry` example keeps its window hidden and does not change display settings. `backdrop-fallback.json` uses `ARGUS_TEST_BACKDROP_BUILD=22000` (see [Environment Variables](../environment.md#test-instances)), and `inspectLayout` outputs `systemBackdrop` and `backgroundAlpha`. `pnpm test:hold` temporarily writes a marker file under `vendor/` that is excluded from builds.

For usage and generation rules of the README preview and user-guide screenshot scripts, see [README Assets](../README.md#readme-assets) and [User Guide Screenshots](../README.md#user-guide-screenshots).
