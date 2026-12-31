# UI Comparison Scenarios

This page describes how to test individual rendering scenarios: the flags of `scripts/ui-smoke.mjs`, and comparisons covering partial updates, charts and layers, list scrolling, hover interactions, and sample updates. See [Frame trace and resource counters](frame-trace.md) for frame-trace stages and diagnostic event fields.

`scripts/ui-smoke.mjs` tests different rendering scenarios based on its flags:

| Flag | What it checks |
| --- | --- |
| `--retained` | Pixel-for-pixel comparison between partial updates and full redraws |
| `--live --fluid --move --exercise-updates` | Continuous sampling, hover, window movement, resizing, and hide/restore |
| `--chart-gap` | Chart dimensions and peak parallel raster builds across samples separated by over eight days |
| `--chart-scroll` | Frame-by-frame tracking of a fixed CPU peak while the pointer stays outside the chart |
| `--missing-preview` | Other curves continue scrolling when the GPU preview lacks readings |
| `--clipped-preview` | Clipping of partially visible mini-charts |
| `--require-chart-layers` | Verifies that chart layers are actually enabled in every scenario |
| `--software-rendering` | Layer path on the software renderer with **Hardware acceleration** turned off |
| `--opaque-window` | Opaque solid-color window |
| `--scroll-copy` | Pixel-for-pixel comparison against a full redraw after stepping through process-list scrolls |
| `--hover-retained` | Top charts, list column tooltips, and CPU chart readouts in light and dark themes |
| `--require-readout-cache` | Paired with `--hover-retained`, verify that readout dots use a dedicated composition layer |
| `--interactions` | Cross-row hover, column tooltips, process selection, details tooltips, and related interactions |
| `--snapshots` | Redraw boundaries on sample updates and History page visuals |

Some flags require companion flags: `--hover-retained` requires `--retained`, and `--missing-preview` and `--clipped-preview` require `--chart-scroll`. If a required companion flag is missing, the script exits with an error before launching the test instance.

## Running partial-update comparisons

The following command uses a fixed fixture, advances animation time across the Processes page, CPU overview, and logical-processor view, and compares partial updates against full redraws pixel for pixel. The probe must be built with the `capture` feature.

```powershell
node scripts/ui-smoke.mjs <tag> --retained --executable <exe-path> --probe <probe-path>
```

Standard mock-fixture checks cover pages, themes, languages, sorting, and layouts; `--live --fluid --move --exercise-updates` checks continuous sampling, hover, window movement, resizing, and hide/restore. Static captures also cover minimum and maximum font sizes and UI scaling.

The pointer-exit test control is deferred until a paint frame executes, so allow an extra paint before capturing to avoid mistaking a lingering hover tooltip for a visual diff.

The `fullPaint` test control clears platform render caches and redraws everything, serving as an independent pixel reference for cached output. Frame-trace stage 14 records when a new scene reuses an unchanged composition tree.

Run renderer geometry regression tests with:

```powershell
cargo test --locked -p gpui_renderer_d3d11 --lib --target-dir target/rust-analyzer retained_tests
```

## Chart dimensions and atlases

`node tools/window-probe/scenarios/chart-memory.mjs <mode> <output.json>` generates scenario files for `perf-native.mjs --scenario`. Reuse the same file when comparing two binaries.

| Mode | What it measures |
| --- | --- |
| `resize` | Toggles the Processes page between a small window and 4K for ten rounds, recording residency at roughly 1, 10, and 30 seconds after restoring, then hides to tray and restores |
| `resize-cpu` | Runs the same steps on CPU overview to observe private commit and job peak during rebuilds |
| `restore` | Hides the 4K Processes page to tray for four seconds, then observes layers and VRAM per second while the notice is visible and after it expires |
| `pages` | Compares memory, VRAM, and presentation cadence across 4K Processes, CPU overview, logical-processor view, and Settings |
| `idle`, `churn` | Stays on the process list or periodically opens logical-processor and details views, returning to the list at roughly 6, 30, and 120 minutes to read process memory and caches |

For fixed-fixture streaming, pass `--fixture tools/window-probe/fixtures/desktop.json --stream-fixture`. Add `--width 1240 --height 800` for the two resize modes; an optional round count can follow the output path. Add `--width 3840 --height 2160` for `pages`. Choose `--ui-scale` based on the monitor's Windows DPI so effective window scaling reaches 150%. Use `--no-capture` for memory and VRAM comparisons, and measure presentation cadence separately with window capture enabled.

`restore` uses the same 4K dimensions as `pages`, inspecting the notice at `tray-restored` and the list at `notice-expired`. While the notice is shown, take the median residency across `after-show-2` through `after-show-8`, sum dedicated VRAM by test-process PID, and record private commit and private working set separately. Frame rate, frame intervals, and per-frame process cycles use the QPC span between those two marks. Run separately with `ARGUS_GPUI_DIAGNOSTICS=1` to inspect static foreground rectangles and full-tree estimates.

`idle` and `churn` use live sampling, `--history --no-capture`, and identical client dimensions. Compare runs by actual mark timestamps.

`ui-chart-work.memory` deduplicates by image ID: `displayedBytes` includes current chart caches plus older images still referenced on screen, while `readyBytes` holds other finished source pixels waiting for UI pickup; both are CPU-side bytes. `reservedBytes` is the global in-flight build reservation right now, including canceled tasks whose worker threads are still exiting; `peakRasterBuildBytes` is the process-lifetime peak of that reservation. Process memory and atlas residency are read independently.

`scripts/ui-smoke.mjs <tag> --chart-gap` replays samples more than eight days apart inside a memory-constrained job to verify chart sizes and parallel build peaks across CPU overview, logical-processor charts, and Processes overview. `ui-chart-work.peakRasterBuildBytes` reports the peak reservation for bitmaps and masks.

Under `ARGUS_GPUI_DIAGNOSTICS=1`, `gpu-atlas-page` events record actual creation, release, dimensions, and byte size for each atlas page kind. When an empty page of the same dimensions is reused during upload, `gpu-atlas-reuse` is logged separately.

## Chart scrolling and previews

`scripts/ui-smoke.mjs <tag> --chart-scroll --require-chart-layers` tracks a fixed CPU peak frame by frame while the pointer rests outside the chart. The test covers both normal sampling and full-frame redraws inserted between samples, recording the maximum backward shift in physical pixels. Append `--opaque-window` for an opaque window.

Append `--missing-preview` to verify that other curves continue scrolling when the GPU preview lacks readings and that the preview reappears once readings return.

`--chart-scroll --clipped-preview` uses a multi-device sidebar to test clipping of partially visible mini-charts, verifying smooth CPU scrolling, extra redraws, and reappearance of clipped curves after scrolling the sidebar. `ui-chart-states` lists clip bounds, bitmap bounds, and current draw state per chart to identify previews blocking fast scrolling.

Frame-trace stage 7 records cached tree commits, and stage 8 records full frames committed through the same root node. Count both separately from Present1 when comparing GPU commit overhead.

## Composition layers and software rendering

`--retained --require-chart-layers` compares scrolling frames against full redraws across the Processes overview, details pane, CPU logical-processor grid, and each Performance device page. On the logical-processor view, also check `images`, `opaqueImages`, actual presented frame rate, and process GPU usage.

Append `--software-rendering` to turn off **Hardware acceleration** in the test instance's settings and verify the layer path on the software renderer with the same tolerances. `gpu-chart-layers.sparseImages` records how many curves use virtual surfaces to patch local backgrounds; see [Chart composition layers](frame-trace.md#chart-composition-layers) for other fields.

## List scroll copy

`--scroll-copy` scrolls the process list one mouse wheel step at a time using a fixed snapshot. The pointer stays over the list as the hovered row changes. Coverage includes both themes, the details pane, 125% and 150% interface scaling, and direct jumps with animations off.

After each scroll, the script captures the window, forces a full redraw, and captures again. Both images must match pixel for pixel, allowing two color levels at glyph edges in software rendering. Each animated case must include frames rendered by copying. Direct jumps must have none.

The `gpu-scroll-copy` diagnostic event records moved primitive count, offset, and clipped draw count for each scroll-copy frame. `copiedPixels` is the pixel count copied to the display buffer during shifting, and `drawnPixels` is the redrawn pixel count. `changePixels` is the area of the changed region in that frame, and `savedPixels` is the pixel count actually written back to the cache; both can be used to verify cache reuse during vertical list scrolling and horizontal page slide-ins.

When regular painting refreshes the scroll cache, `gpu-scroll-refresh` records the full-window area `fullPixels` and the pixel count actually written back `savedPixels`. Under hardware acceleration the two are equal; under software rendering their difference verifies partial write-back. Set `ARGUS_GPUI_DISABLE_SCROLL_COPY=1` to disable scroll copy and compare scrolling and page-switch overhead.

## Two table-row rendering paths

Table rows are rendered by Argus (`tables::body`) by default. Setting `ARGUS_TABLE_ROWS=component` on the same binary switches to the component library renderer to compare pixels and scroll-frame overhead between the two paths.

After changing row or cell structure or styling, run `node scripts/ui-steps.mjs table-rows`. The step file `table-rows.json` declares this parity check; the suite runs the same binary under both settings and compares every screenshot pixel for pixel.

## Hover and pointer interactions

Append `--hover-retained` to compare top charts, list column tooltips, and CPU chart readouts in light and dark themes. After completing checks across all positions, the script summarizes pixel differences while preserving per-item tolerances. Combine with `--require-readout-cache` to verify readout dots in both themes, and append `--software-rendering` and `--opaque-window` separately to check software rendering and opaque windows.

`gpu-chart-layers.foregroundBytes` records foreground cache bytes, and `foregroundGrouped` identifies the grouped composition path. `gpu-chart-foreground-plan` and rejection events help diagnose draw order and primitive types, while `ink` in `gpu-chart-foreground-subpixel` reports the bounding rectangle (in client device pixels) of RGB subpixel glyphs that could not remain on the foreground layer.

Performance scenarios can use the `hover` field to observe stationary hover; see [Scenario Files](../performance.md#scenario-files). For readout-dot movement and cross-chart redraw areas, see [Foreground and surface reclamation](frame-trace.md#foreground-and-surface-reclamation).

`scripts/ui-smoke.mjs <tag> --interactions` compares cross-row hover, column tooltips, process selection and deselection, details tooltips, and pointer exit in light and dark themes. It also covers list rows and details items that recolor in place on pointer-only input (including moving the pointer to another item after scrolling the details pane).

Frame-trace stage 15 records background pixels updated outside chart bounds; such localized changes continue reusing chart layers.

## Sample updates and animation freezing

`--snapshots` uses fixed data to verify redraw boundaries on sample updates, confirm that status-bar values actually change, compare cached pages against forced full redraws pixel for pixel, and verify that the Settings page still rebuilds when sensor state changes. It also checks History page hover-in, full redraw, and hover-out visuals, and records page, device, and engine-grid entrance animations after capturing the first pre-transition frame to ensure charts do not disappear mid-transition.

During page and device switches, the script also measures luminance contrast of header and chart regions frame by frame to catch blank frames on page switches, device switches, and first display of the GPU engine grid. Resource usage is measured separately.

After toggling interface animations on the same dialog, the script compares the static backdrop against the end of the fade transition. Colors on pages, dialogs, and title-bar buttons may differ by at most 2 levels per channel, accounting for rounding during layered compositing.

The `freezeChartGroups` test control freezes chart animations by group, and an empty array unfreezes them. Valid group names:

- `vitals`: top overview charts
- `details`: details pane charts
- `other`: all other charts

While frozen, sample refreshes continue updating readings. When groups share a drawing suffix, freezing one group may still paint static primitives in that suffix; interpret results alongside commit counts, dirty area, and composition records.
