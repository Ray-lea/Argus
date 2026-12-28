# Frame Trace and Resource Counters

This page documents the measurement result format, frame trace, and diagnostic event fields used to isolate frame-rate drops and rendering overhead. For values and purposes of all diagnostic and rendering switches, see [Environment Variables](../environment.md#rendering-and-frame-diagnostics); for formal comparison switch requirements, see [Measurement Conditions](../performance.md#measurement-conditions).

## Result format

The current result format is `measurementVersion: 3`. Phase boundaries use each frame's own QPC timestamp, and layout inspections run during the pre-timing stabilization wait. The probe calibrates the window against actual client-area dimensions, and scripts also verify the renderer viewport. When comparing runs, keep the format, actual dimensions, and display cadence identical.

`uiThreadCpuMsPerSecond` records cumulative CPU time of the window thread to pinpoint UI-thread overhead before and after optimizations; whole-app CPU continues to use the aggregated Job value. `missedRefreshes` estimates missed refresh intervals from actual capture intervals while preserving maximum interval and frame rate.

The probe forwards application diagnostics as complete lines so they never interleave with frame samples. If an unparseable structured record appears, the measurement script preserves the raw output and fails the run rather than treating a missing sample as a long frame.

## Frame trace records

When investigating frame-rate drops, set `ARGUS_GPUI_FRAME_TRACE=1` to record timestamps for display sync, paint, present, texture upload, and text layout, along with per-phase durations of full paints (excluding UI content). `ARGUS_GPUI_VIEW_TRACE=1` additionally emits detailed view timing breakdowns. Because the display queue may drop submitted frames, actual presentation remains authoritative from window capture.

Frame tracing emits the following records:

| Record | Contents |
| --- | --- |
| `gpu-frame-trace` | Timestamps for display sync, paint, present, and other stages; see [Frame trace stages](#frame-trace-stages) |
| `frame-phases` | Microsecond durations of each full-paint stage, paint completion timestamp, and per-view timings |
| `frame-present` | Timestamp and duration of each present call |
| `ui-work-slice` | Non-paint work on the UI thread exceeding 0.3 ms, such as command results, sample handling, test controls, and row rebuilds |
| `chart-raster` | Physical dimensions, worker thread count, and duration of each chart texture rasterization |
| `chart-wait` | Time spent waiting for a texture during paint on a newly shown chart, and whether the texture completed before that frame |
| `layout-work` | Layout node count, root layout count, measure callback count, and durations for layout calculation (including measurement), measurement, bounds queries, and cleanup |

Fields in `frame-phases`:

- `atQpc`: performance counter timestamp at paint completion in 100 ns units, on the same clock as window capture.
- `renderUs`: total duration of view `render` calls.
- `reused`: number of cached views replayed.
- `rendered`: views re-rendered in this frame.
- `views`: self time of each view per stage, recorded by unqualified type name. Common regions are `Region<Page>`, `Region<Details>`, `Region<Vitals>`, `Region<Toolbar>`, `Region<Navigation>`, and `Region<Header>`. The History page also has `Region<HistoryChart>` and `Region<HistoryTable>`.

Aligning these records with window-capture presentation timestamps by `atQpc` distinguishes whether a slowdown occurred in a specific paint stage, a specific view, or outside painting.

## Frame trace stages

Each entry in `gpu-frame-trace` is `[stage, qpc_100ns, extra]`, with stages defined as follows:

| Stage | Meaning |
| --- | --- |
| 0 | Sync signal |
| 1, 2 | Paint request start, end |
| 3, 4 | Present start, end |
| 6 | Encoding start |
| 7 | Cached tree commit |
| 8 | Full frame committed through the same root node |
| 9 | Per-frame updated pixels of partial-redraw surfaces |
| 10, 11 | Texture upload |
| 12, 13 | Text layout |
| 14 | New scene reused unchanged composition tree |
| 15 | Background updated pixels outside chart bounds |
| 16 | Client dimensions pre-painted during `WM_NCCALCSIZE` |
| 17 | `WM_SIZE` |
| 18 | Renderer resize begins; extra value packs `(width << 16) + height` |
| 19, 20 | Swap-chain `ResizeBuffers` start, end |
| 21 | Render-target view recreated; extra value `1` indicates the outputless-adapter resize policy |
| 22 | Cached frame restoration plan, with reason bits described below |
| 23 | Microseconds spent waiting for the GPU to finish a submitted frame while handing off the composition root or binding a swap chain |
| 24 | Pixels in the restoration plan before subtracting regions that will be redrawn |
| 25 | Tile allocation completed, with the texture index |
| 26 | Texture writes submitted, with the byte count |
| 27, 28 | Atlas texture creation starts and ends. At stage 27 the upper 32 bits hold the width and the lower 32 bits hold the height. |
| 29, 30 | Full frame write to the composition bitmap starts and ends. Stage 29 gives the update rectangle count, with zero for the whole window. |
| 31 | After two consecutive busy presents in an animation, attempt to submit the latest complete frame with sync interval 0. See stage 4 for the result. |

For sync entries, the extra value is wait duration in microseconds multiplied by two, with the lowest bit indicating whether sleep fallback was used.

For a successful upload from stage 10 to 11, the interval from 10 to 25 covers page lookup, allocation, and resource view creation. New textures also produce stages 27 and 28. The interval from 25 to 26 measures UI thread time spent submitting writes. From 26 to 11 the renderer finds valid pixel rows and registers the tile. Asynchronous timestamps measure GPU execution.

For a full frame presented through a composition bitmap, stages 29 to 30 cover bitmap updates and copy command submission. Stages 30 to 8 cover the composition commit and, on the first handoff, removal of the old layer and visual reclamation. After switching back to the swap chain, use stages 3, 4, and 23 to distinguish the present call, a busy queue, and GPU waits before switching roots.

At stage 22, bits 0–4 indicate whole-window handling, a flip buffer missing a complete frame, full-window changes, disabled partial updates, and a required backdrop redraw. Bits 5–8 indicate a previous path or base color mismatch, no suitable single repair rectangle, a rectangle larger than half the window, and unknown animated suffix bounds. Bits 9–12 indicate prefix repair, suffix drawing, a matching prefix key, and changed partition records. Whole-window restoration from cache requires bit 0 set and bit 4 clear. See `copyPixels` in `gpu-timing` for actual pixels copied.

During continuous animation, estimate wake latency from stage 0 to the next stage 1. Forced draws, draws spanning refresh cycles, and separate windows may share one sync entry. Stages 3 to 4 measure the present call. Stage 23 isolates the handoff wait.

## Display sync and window surface

`gpu-frame-clock` records the active sync source: `compositor` by default on Windows 11, and `dwm-flush` on Windows 10. If the compositor clock falls back after consecutive wait timeouts, it emits another event with `source: "dwm-flush"` and `reason: "compositor-timeout"`. For comparison and timeout-fallback verification, use `ARGUS_GPUI_USE_DWM_FLUSH` and `ARGUS_GPUI_TEST_STALL_COMPOSITOR_CLOCK` (see [Environment Variables](../environment.md#rendering-and-frame-diagnostics)).

Per-second GPU fluctuations can be sampled using `probe: "mark tick"` with one-second waits in [scenario files](../performance.md#scenario-files), computed from adjacent QPC timestamps and cumulative engine time while keeping GPU clocks and DWM counters.

`gpu-window-surface` records the created swap-chain type, format, and alpha mode. After window resizes, `gpu-flip-buffers` records physical client dimensions and actual swap-chain buffer count.

## Chart composition layers

When inspecting Windows chart composition, set `ARGUS_GPUI_DISABLE_CHART_LAYERS=1` to switch back to the swap-chain path for comparison. With diagnostics enabled, `gpu-chart-policy` records device capability queries and active HAGS state, and `gpu-chart-layers` records committed curves and layer counts.

In supported SDR environments, pass `--retained --require-chart-layers` to `scripts/ui-smoke.mjs` to confirm per scenario that layers are enabled and verify actual rendered output.

On HAGS-capable Windows 11 devices, chart composition caching is enabled by default under both scheduling modes after checking SDR output and VRAM budget. Actual driver allocations are captured by the probe's per-process dedicated VRAM counter.

Fields in `gpu-chart-layers`:

| Field | Contents |
| --- | --- |
| `images` | Number of visible curve images |
| `opaqueImages` | Number of images already composited with their backdrop |
| `opaqueStrips` | Number of strips already composited with their backdrop |
| `imageSheets` | Number of texture surfaces holding those curves |
| `imageBytes` | Trimmed curve surface bytes |
| `untrimmedImageBytes` | Untrimmed full-image curve surface bytes |
| `groupBytes` | Intermediate buffer for chart composition regions, estimated at 8 bytes per pixel and counted toward budget |
| `sparseImages` | Number of curves using virtual surfaces to patch local backgrounds |
| `foregroundBytes` | Foreground cache bytes |
| `foregroundGrouped` | Indicates the grouped foreground composition path |

## Foreground and surface reclamation

`gpu-chart-overlay-patch` records partial foreground updates, with areas measured in device pixels:

| Field | Contents |
| --- | --- |
| `readoutDots` | Number of readout dots moved by the compositor |
| `foregroundPixels` | Redrawn foreground area |
| `bakedPixels` | Portion of the redrawn area re-blended onto the backdrop outside chart clip bounds |
| `backdropPixels` | Area copied directly from the static backdrop |

Both `ARGUS_GPUI_CHART_DECISIONS=1` and full renderer diagnostics emit `gpu-chart-admission`. On state changes, `reason` reports motion detection, scrolling, prefix readiness, background scan, budget rejection, or successful installation. `installed` and `tree-budget` include the full-tree estimate and device budget in bytes. `gpu-chart-charge` logs per-stage DXGI local and non-local usage (bytes) for this process on adapter node 0.

In full diagnostics, `gpu-chart-scan-rows` reports the vertical span and horizontal column transitions of complex background rows. `gpu-chart-row-bands` reports the adopted band count and surface bytes. `stage` in `gpu-chart-window-copy` distinguishes swapping into layers from returning a full frame, `full` marks a whole-window copy, and `pixels` reports background pixels updated.

`rect` in `gpu-chart-static-island` is the static foreground rectangle copied from the full frame into the background (client device pixels), and `revision` matches that frame's layer record.

When hardware rendering compares the two foreground layouts, `gpu-chart-foreground-cost` records the in-strip composition estimate `inlineBytes`, the separate foreground-layer estimate `overlayBytes`, `budget`, and the choice `preferOverlay`. Setting `ARGUS_GPUI_TEST_MAX_CHART_BUDGET=1` on an isolated test instance applies a 256 MiB budget to retest scenarios where both layouts fit.

During window resizes, `create`, `release`, and `submitted` in `gpu-chart-surface-pool` record chart surface-factory creation, app reference release, and commit of the release transaction. `separate` indicates whether a dedicated factory was obtained, and `oldFrameAttached` records whether the old frame was still attached to the window when releasing the factory reference. `gpu-chart-detached` records committing the return to the swap-chain frame. `gpu-scroll-texture` records creation and idle expiration of the full-window scroll backup. Correlating these events with the window probe's local VRAM residency timestamps for the same process shows when resources are returned.

Set `ARGUS_GPUI_DISABLE_CHART_BACKDROP_CACHE=1` to compare per-frame in-window compositing cost for filled curves. Compare on the same release binary in both default mode and `--opaque-window`. Keep window capture and tracing disabled for resource comparisons, and measure actual frame rate separately with window capture. Enable `ARGUS_GPUI_FRAME_TRACE=1` alone to compare paint counts and Present1 counts for the same scenario.

## Chart composition diagnostic switches

To compare chart backdrop composition with the same executable, use `ARGUS_GPUI_DISABLE_PREFIX_COMPOSITION` and `ARGUS_GPUI_DIAGNOSTICS`. The latter logs fallback reasons through `gpu-composition-reject`. See [Environment Variables](../environment.md#rendering-and-frame-diagnostics).

## GPU timestamps

`ARGUS_GPUI_GPU_TIMING=1` enables D3D11 GPU timestamp sampling: one sample every 17 operations, read back at least 4 operations later using `DONOTFLUSH` queries, leaving unfinished queries for later reads. The query pool and log queue have fixed capacities and drop samples when full.

Primary fields in `gpu-timing`:

| Field | Contents |
| --- | --- |
| `kind` | `kind=render` for render samples; `kind=atlas-upload` for texture allocation and upload |
| `gpuUs` | For `kind=render`: background restore, instance upload, static prefix draw and cache, dynamic suffix draw |
| `totalGpuUs` | Sum of all segments |
| `presentCpuUs` | CPU time spent in Present1 |
| `valid` | `valid=false` when frequency is disjoint or counters are discontinuous |
| `path` | Rendering path; see [Rendering paths and partial redraws](#rendering-paths-and-partial-redraws) |
| `repairedPixels` | Area of partial redraw |
| `suffix` | Whether the dynamic suffix was redrawn on this frame |
| `localPrimitives`, `scenePrimitives` | Primitives uploaded and drawn by partial redraw versus total scene primitives |
| `cpuStepsUs` | Cumulative CPU microseconds at the end of each render-function step (primitive diff, culling, upload, draw) |

Each timestamp set is converted using its own query's `Frequency`. Timestamps are paired with [TIMESTAMP_DISJOINT](https://learn.microsoft.com/en-us/windows/win32/api/d3d11/ns-d3d11-d3d11_query_data_timestamp_disjoint) and should be interpreted separately from presented FPS.

Render samples also record draw, background-copy, and clear call counts and pixel totals, instance and texture upload bytes, dirty area, and cache branch. Texture counts are deltas between adjacent render calls, including resources prepared before the frame; texture uploads are sampled independently.

The first segment includes render-target and pipeline-state preparation. Timestamp spans include GPU queue stalls and resource dependency waits and must be analyzed alongside command counts and engine busy time—for example, a long first segment with zero copies and zero clears points to swap-chain or scheduling waits.

## Rendering paths and partial redraws

`gpu-timing.path` distinguishes two rendering paths:

- `whole`: used on pages without an animated suffix; diffs all primitives against the previous frame and clears/redraws only changed rectangles.
- `cached` stores the static prefix of pages with curves in a texture and patches it locally.

Both paths replay changes missed by the current swap-chain buffer since its previous paint. To compare full redraws on every frame, see `ARGUS_GPUI_DISABLE_SCENE_CACHE` in [Environment Variables](../environment.md#rendering-and-frame-diagnostics).

Process selection changes, continuous pointer movement across the list, header, and details pane, details scrolling, and chart scale transitions are measured separately. When a fixed snapshot updates readings via `sample.set`, keep the one-second sampling cadence. Scale-transition tests include the steady phase after the transition ends to verify composition-layer recovery, actual presented frame rate, and memory.

`gpu-chart-dynamic` records the count, space, and budget-fallback status of partial-redraw surfaces, while per-frame updated pixels appear in frame-trace stage 9. Isolated `--test` instances can set `ARGUS_GPUI_TEST_DYNAMIC_CHARTS=1` to force this path while still enforcing backdrop, opacity, and budget checks. Compare against full redraws using fixed data, then measure actual frame rate and resource overhead separately.

## Stale frames during resize

Stale-frame retention after resizing is measured with `ui-shots`: record the title-bar band (`crop` to the top few dozen rows of the window) while stepping width via `probe: "size W H"`. Recorded frame timestamps reflect display time, one refresh later than composition time.

Interpret recorded frames by these signs:

- Frame width is already the new size, while the close button's distance from the right edge differs from steady state: new size with stale content.
- Frame width is still the old size, while button positions have moved: new content shown ahead of the new size.

Stage 16 records the client dimensions painted in advance during `WM_NCCALCSIZE`. Stage 17 records `WM_SIZE`.
