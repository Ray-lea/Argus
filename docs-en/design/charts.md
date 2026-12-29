# Charts and timelines

This page describes the design of live and historical charts: sampling and display cadence, texture caching, chart layers and grid layout, Windows compositing, partial repaints, the **History** page timeline, and disk and network rate scales.

## Sampling and display

Charts use each snapshot's sample timestamp. Adjacent valid readings are connected with monotone cubic Bézier curves, while explicit missing readings create gaps. If minimizing or hiding the window only lengthens the sampling interval, restoring the window still connects surrounding samples by their actual timestamps. Device history is keyed by stable identifiers, and process and app CPU and memory histories start recording on their first sample.

[Motion configuration](../../resources/motion.json) controls the time window, display delay, and render cadence. The four modes of **Chart animations** render at the following cadences:

| Mode | Render cadence |
| --- | --- |
| **Smooth** | Follows the display refresh rate |
| **Balanced** | Targets 60 Hz, waking after an integer number of display periods to skip intermediate vblanks |
| **Power saving** | Schedules a timed wakeup for the next physical-pixel step |
| **Off** | Updates only when a new sample arrives |

**Balanced** mode skips unnecessary intermediate refresh cycles on high-refresh-rate displays via `Window::on_next_frame_after_vblanks`; **Power saving** mode uses a high-precision background timer when time remains before the next whole-pixel step, avoiding over a hundred idle `WM_PAINT` cycles per second. Pausing updates freezes display time, and hiding the window or stale data stops continuous rendering.

Live charts compute the hover dot's position every frame and draw its height to one-eighth of a device pixel. When a flat curve keeps the height at the same subpixel position, the already-drawn dot is reused. While the pointer is stationary, text refreshes every 100 ms, and immediately when a new sample arrives or the pointer moves. In **Power saving** and **Off** modes, text updates along with the chart.

A fully visible dot with no foreground occluding it can cache eight vertical subpixel variants. As the chart scrolls, the Windows compositor moves the dot and selects the matching variant. When the dot is clipped, overlaps other foreground elements, or exceeds the cache budget, it is drawn with the tooltip at its exact position for the current frame.

When chart animations are turned off, live charts advance only on sample arrivals. When new data arrives, the old texture may translate once before being replaced by the new texture. The chart layer marks the current frame via `Window::mark_sample_only_charts`, allowing the software renderer to clear its motion record and skip rebuilding compositor layers for a transient shift. Once animations are re-enabled, the renderer evaluates sustained chart motion starting from a fresh frame.

## Visible range and texture cache

The rasterizer first clips segments to the visible time window with one-eighth of a window of scroll margin on each side, then computes dash patterns, strokes, and bitmap dimensions. Even if two samples are days apart, bitmap width is determined solely by the display area. Texture rows are allocated only for visible curves, fills, and filter fringes. Sidebar previews clipped outside the viewport retain their clip bounds and render once they re-enter the viewport.

### Texture dimensions and VRAM budget

A single bitmap is at most 16,384 texels per side, and output pixels plus temporary parallel-drawing buffers reserve at most 128 MiB combined. Oversized viewports step down rasterization density progressively. In-flight builds and completed textures waiting for the UI share a 192 MiB budget across all charts, resuming once space is freed.

When a Windows process overview card's chart reaches 65,536 physical pixels, vector anti-aliasing runs at native device-pixel density; smaller overview charts continue at 2x density. Native-density large charts store horizontal phases at device-pixel spacing over uniform backgrounds, while thin lines and complex background columns keep finer sampling.

On Windows, color images and single-channel charts larger than standard 1024 px atlas pages receive dedicated pages aligned to 64 texels. History zoom often cycles through similar sizes of single-channel strips over 1024 texels wide and up to 128 texels high. Reusing empty pages by physical dimensions and pixel format preserves tile origins and sampling precision.

Small long-lived icons, dots and sparklines stay off dedicated wide pages to avoid pinning large VRAM allocations across page switches or chart redraws. Dots and card fade sprites have separate caps and are reclaimed on hide.

Removing the final tile takes a page out of the active atlas. Within the same upload batch, a new tile of matching physical dimensions and pixel format can reuse the texture and its shader resource view. Staging holds up to 16 pages totaling 16 MiB.

Empty single-channel pages wider than 1024 texels can survive multiple frames. Strips up to 128 texels high share 6 MiB. Taller charts share 5 MiB. Each class is retained only while images of that class remain visible. Drawing releases pages idle for 560 ms. Other empty pages are released before drawing. Hiding or resizing the window or recreating the device clears the retained pages.

Standard 1024 px image pages survive only within one upload batch. Small charts remove all old tiles before drawing the new batch for a sample, briefly leaving the page empty. Reusing that texture avoids recreating atlas textures for process overview cards and multi-core grids on every sample.

Windows draws vector paths using the upstream path-tile pipeline instead of allocating a full-window MSAA texture. Full-frame repaints allocate a depth buffer on demand for upstream opaque-rectangle pre-passes and unbind it once drawn; it is freed on hide and recreated on resize. Partial repairs, scroll copies, static-prefix/animated-suffix split draws, and chart compositing draw in painter's order without a depth buffer.

### Rasterization

When data, scale, stroke width, color, or display density changes, the background normally re-rasterizes curves at 2x device-pixel density. On Windows, a single chart reaching 1,048,576 physical pixels renders with anti-aliasing at native device resolution to avoid storing four texels per screen pixel. When the combined visible area of a chart layer reaches the same threshold, any chart in it of at least 65,536 physical pixels also renders at native resolution. This bounds multi-core grid overhead as a group while keeping sidebar previews supersampled.

Large textures are trimmed horizontally to valid readings and time tick lines, preserving strokes and scroll margins. Small charts keep a fixed width so they can reuse same-sized atlas pages when sampling begins. The left edge of each texture aligns to an integer texel on the timeline, keeping the same sampling phase for a given timestamp across subsequent samples.

Windows preserves premultiplied color and performs 2D area-coverage filtering per destination pixel, treating out-of-bounds samples as transparent. At native density, interior texels filter in a single bilinear tap. Fill masks ramp linearly across the full chart height from the series opacity at the top (30% by default) down to zero at the bottom.

On Windows, monochrome charts (where the line, fill, and tick lines share one color) merge on the CPU into a 1-byte-per-texel R8 coverage atlas. The chart color is applied after sampling and rounded once at the end (using non-premultiplied blending for regular draws), paired with column-invariant per-row ordered dithering to eliminate gradient banding and prevent alternating flicker between full repaints and composited frames. Charts with multiple RGB colors use premultiplied BGRA without dithering (see comments in `vendor/gpui_renderer_d3d11` for shader details).

### Drawing tasks and presentation

Large textures are rasterized in horizontal strips in parallel on a persistent `BandPool` thread pool (one thread per 128K pixels, up to 8 threads, reclaimed after 5 seconds idle), avoiding per-sample thread creation and `d3d10warp.dll` attach overhead. Each chart's series set has at most one in-flight task; window resizes or content changes cancel stale tasks while preserving the displayed curve and last valid dash phase.

On first display, presentation waits up to 250 ms so the new texture appears in the same frame as the page. When **Chart animations** is **Off**, the curve, fill, hover reading, and timeline hold the previous sample until the new texture is ready, then swap together on the same frame. Switching series discards stale results.

## Page transitions and grid layout

Pages and charts lay out at their target positions. `ChartLayer` reuses each chart's bounds and clip and updates translation in the same frame as the page. The details pane and its charts share the same opacity throughout a fade.

### Overview cards

Charts on the **Processes** page overview cards fade out beneath the numeric readings. During texture generation, the line and fill begin appearing at 22% of chart width and reach full configured opacity at 66%. The page draws matching faded scale lines with the scale label on the right.

Each card draws an opaque hover or active background beneath the chart, and the chart layer draws text above the chart. Fading modifies only curve-pixel alpha, so blank regions keep the exact same background color across full repaints and composited scrolling. The page lays out transparent text in the same positions to provide tooltips and hit targets.

The chart spans the full width of the card with its bottom edge 8 px above the card bottom, clearing the window backdrop showing through the rounded corners.

No moving endpoint dot is drawn at the tip of the curve: in 165 Hz **Smooth** mode, five moving dots noticeably raise process CPU and GPU usage (lifting busiest GPU engine usage from ~0.1% to ~1% in a development build at an 1800×900 client area).

### Frames and labels

On the **Performance** page, the outer frame draws all four borders while the grid draws only interior dividers, aligning stroke widths and positions to device pixels under scaling. When card space is tight, scale and time labels move inside the frame.

### Initial grid display and reflow

When first displaying the logical processor or GPU engine grid, the available area is measured before drawing cards and textures at their actual dimensions, holding the previous complete frame while awaiting layout.

CPU overall and multi-core views cross-fade, while core-type filtering and column-count changes reflow via `Window::with_live_transform`. Resizing the window or device list under the same layout scales cards proportionally in the same frame without a transition. Cards move along their target rectangles while keeping title font sizes and border widths constant; transitions start from the first drawable frame. When **Interface animations** is off, the new arrangement applies immediately.

When charts share a drawing layer, the layer bounds equal the union of visible chart clips. While the process details pane or main list scrolls, still-visible rows are copied first and newly exposed or changed regions are repainted while charts keep translating; hardware chart compositing resumes once scrolling stops. Charts undergoing a live transform keep full-window draw bounds to cover intermediate positions.

### Logical processor grid columns

The logical processor grid chooses its column count by chart readability (`model::core_grid_columns`). Charts are most readable around a 1.4:1 width-to-height ratio, similar to Windows Task Manager's tiles; before the page scrolls, charts are kept no flatter than 2.8:1, with that constraint lifted once height reaches 64 px. At equal readability, full grids without trailing empty slots are preferred, with more trailing empty slots penalized more heavily.

The grid records its column count only after layout in a visible window, avoiding sizes from a hidden startup window. During resize it usually keeps the previous count when two layouts score within 8%. If only one layout makes charts more than 1.4 times as tall as they are wide, the other takes precedence.

As a card narrows, its header drops frequency first, then gives the entire row to the chart. The header appears only when it leaves enough chart height. In automatic layout a headerless arrangement must make the chart substantially larger to take precedence. Turning off **Show per-core metrics** skips header measurement and selects the column count for full-card charts. Hover reveals omitted frequency and utilization.

Header changes transition together with column-count changes: headers and frequencies fade in or out while chart frames yield or claim the header row in the same live transform, without re-rasterizing chart textures during the transition.

Available grid height is the space it receives without page scrolling (grid height minus page overflow), so it does not depend on the chosen arrangement. When that height is under 300 px, the grid takes at most 300 px within the visible area, live metrics and specs move beneath it, and the page scrolls.

## Kernel time layer

After transitions, CPU charts draw kernel time and utilization in one texture. The overall chart uses a dashed line in the same color with a light fill. Smaller multi-core charts use a solid line at 60% opacity with fill because they lack space for dashes.

**Show kernel time** toggles this layer with the UI's 167 ms transition. Turning off **Interface animations** makes the switch immediate. The overall chart varies the opacity of kernel time and its legend in six steps. The legend retains its space so the chart height remains unchanged.

During a multi-core transition, utilization and kernel time temporarily use separate textures with a common time axis, scale and clip. The chart layer updates a shared opacity each frame without rerasterizing the textures. When the transition ends, it releases the extra texture and resumes single-texture translation.

Fade timing is independent of logical processor count and core type filters. New samples retain current progress. Reversing a fade starts at the current opacity and takes time proportional to the remaining change.

## Device list transitions

When an item is hidden in the device list, it collapses and fades out over 250 ms while items below it and the selection indicator move up along the same curve, reversing when restored; when the selected item is hidden, the indicator stays in place as the next item moves into it. Row preview charts are drawn by the chart layer using each row's clip rect and opacity. During the transition, the page re-lays out every frame and returns to texture-translation-only rendering once finished; when **Interface animations** is off, it switches immediately.

## Windows compositing

When SDR output, draw order, and VRAM budget conditions are met, Windows hands scrolling charts to DirectComposition. HAGS-capable Windows 11 GPUs reuse caches in both scheduling modes.

The CPU overall chart, multi-core grid, process overview and details, device previews, GPU engines, and VRAM charts all composite their fill over an opaque chart-frame background before blending with the window backdrop. Static history charts likewise draw an opaque surface inside the chart frame, while the rest of the window keeps the theme backdrop.

### Column-wise compositing

The Windows renderer has the GPU partition each column of the chart's background into row segments and inspect each segment's pixels in parallel. On readback, the renderer merges per-segment flags by column, reusing size-matched scan render targets and readback textures via `ScanPool`. Adjacent columns that match row-for-row and are fully opaque share a single background strip. Dense regions such as text edges share a clip rect and pack all columns of that range into contiguous blocks per one-eighth-pixel scroll phase, each column already composited over its corresponding background, with one adjacent padding column on either side of each block.

Column scanning and strip filtering draw viewport-covering quads using a 5-vertex triangle strip with a degenerate trailing triangle, working around steady default-heap growth caused by NVIDIA D3D11 drivers retaining per-draw records for 4-vertex full-screen passes.

Uniform segments interpolate between adjacent samples by offset as they scroll while text and grid lines stay fixed. Dense regions stack two 1:1 visuals inside the same clip rect, selecting two adjacent one-eighth-pixel phase blocks by integer offsets each frame and setting the upper visual's opacity to the fractional phase to interpolate between them. When the desktop resolution is scaled by the OS or the window is shown as a thumbnail, each layer samples adjacent columns from the same phase block.

Segments are packed side by side in an opaque BGRA8 surface. When the total scanned chart area reaches 1,048,576 physical pixels, 2x-density charts store horizontal phases at half-device-pixel spacing and native-density charts store texel-center colors directly, while thin lines and dense text keep finer phases. Both the default Mica window and `--opaque-window` use this optimization.

Identical backgrounds separated by vertical grid lines can share a single scrolling base bitmap. The GPU compares background columns row-by-row, and the renderer clips and composites only segments that differ from the reference column, reserving extra pan space only for those segments. When a multi-core grid has many clip regions, correction columns can also be placed in a virtual surface so each core chart moves only two layers. The renderer picks between layouts by size and budget, and both keep grid lines fixed on screen.

Under hardware rendering, when all moving content in a large chart region consists of opaque strips with no extra foreground, the strips overlay the background bitmap directly. This saves an offscreen compositing surface covering the chart area. Regions with translucent layers or extra foreground still composite as a group.

When peaks in process overview charts touch faded scale lines, adjacent columns with identical backgrounds can split on the few rows containing the scale line. The Windows renderer first checks the full-tree budget at full chart height. Once it passes, if complex column boundaries concentrate in a few horizontal scan bands, dense scroll phases are allocated only for those rows while identical columns above and below merge independently. Draw bounds and scroll positions remain identical before and after row splitting.

### Fallback to frame-by-frame redraw

Charts fall back to drawing in the window scene when:

- The background lets window backdrop material show through (`translucent-prefix` in diagnostic event `gpu-chart-backdrop-limit`)
- The fill would cover an earlier dynamic primitive
- RGB subpixel glyphs drawn after the chart do not fall entirely onto an opaque solid-color box in the foreground (diagnostic event `gpu-chart-foreground-subpixel`); see [Static foreground](#static-foreground)
- The cache exceeds budget

Static content stays outside the compositor tree only when drawn after all overlapping moving chart textures and using only solid fills or ordinary images. Gradient fills or static content between moving charts also trigger frame-by-frame redraw. Small images moving with the chart every frame noticeably increase CPU and GPU cost.

Whenever a window contains a vector path (`window.paint_path`), the renderer disables static-frame caching, stops handing charts to the compositor, and repaints the whole window every frame. Pages with moving charts (including the **History** page, which translates textures with `TimePlot::glide`) therefore render small charts into images via tiny-skia (`charts::sparkline_image`).

### Static foreground

Text and readings in the top overview band composite with the chart foreground. When static content such as a tray-restore notice is separate from the chart band, the renderer copies its rectangle from the finished current frame into the background bitmap, preserving the final blended text and background pixels. Subsequent changes use partial background repair. This layout is used only when the rectangle avoids all moving clip rects and retained foreground and saves more area than the extra copy.

Under hardware rendering, when isolating the entire foreground as a separate layer exceeds the minimum budget, the renderer also checks whether strips within the original bounds fit the budget. If both exceed budget, it stays on swap-chain rendering to avoid spinning up full compositor surfaces for a brief notice after window restore. This check uses scan results from small nearby textures.

When a static tooltip coexists with charts, the renderer separates moving content from static foreground by primitive type and checks draw order across intersections. The reading dot is filtered at its subpixel position and drawn with the tooltip while curves keep using their scrolling layers. The foreground rasterizes only its visible bounds into textures aligned to 16 texels, reusing same-sized allocations. Solid fills, grayscale text, underlines, and icons use this path.

RGB subpixel glyphs carry separate coverage for each color channel, whereas a foreground layer has only a single alpha channel per pixel. The main window uses RGB subpixel anti-aliasing according to system settings: opaque-background windows (`--opaque-window` windows and windows on systems without Mica) do so, and so do Mica windows (see [ClearType on Mica windows](window.md#cleartype-on-mica-windows)). When every pixel of such a glyph lands on an earlier opaque solid-color box in the foreground, it can remain in the foreground layer: the box sets alpha to 1 there, so the blended glyph color matches a full redraw. Tooltip and menu text meet this condition; anti-aliased box edges and rounded-corner squares do not.

Subpixel glyphs drawn directly over curves or translucent backgrounds cannot be layered separately. The chart layer therefore renders text above curves in grayscale—namely in-frame labels, process overview card text, and chart readout box text (whose background is translucent)—so full repaints and composited frames use the exact same glyphs.

Under hardware rendering, a single background scan records column boundaries with and without foreground. The renderer estimates VRAM for both layouts from actual strip widths, surface heights, group bounds and foreground textures. It places the foreground on a separate layer above the charts when the savings are significant or only that layout fits the budget. Otherwise it composites foreground into the strips. Foreground resources count toward the compositor tree budget and are reclaimed on hide, resize or device change.

### Compositing under software rendering

With **Hardware acceleration** off, chart surfaces are drawn on the CPU by WARP while layers are still handed to the system compositor to move on the GPU attached to the window's display; capabilities and VRAM budget are evaluated for that GPU. If no GPU is attached to the display, rendering falls back to frame-by-frame swap-chain drawing.

Because chart surfaces live in system memory and integrated GPUs report little dedicated VRAM, the budget is at least the 48 MiB used for GPUs that report no dedicated VRAM. The CPU redraws these surfaces only when content changes (roughly once per sample) instead of repainting chart regions every frame.

Text and masks above charts always use a foreground layer above the compositing group. Column-wise compositing would split text edges into narrow columns stored at one-eighth-pixel phases, making process overview chart surfaces about ten times as large and forcing the CPU to redraw them on each sample. The foreground layer covers only chart clips. The rest of the foreground composites into the background to match full repaints pixel for pixel. Static changes outside the clips still update only background rectangles.

While displaying chart readouts, if the static background and scan bounds remain unchanged, the background scan initiated on the previous frame can be reused. When the dot lies entirely inside the separate foreground layer, the compositor moves it. When a readout box crosses a chart boundary, the renderer re-blends only the changed portion outside the clip rect onto the clean background. Layers are rebuilt whenever the static background changes.

### Root visual and background bitmap

When the physical client area reaches 4,194,304 pixels, a single BGRA back buffer occupies at least 16 MiB. In that case the swap chain uses two buffers, while smaller windows use three. On resize, the renderer re-tracks valid regions per buffer according to the actual rotation count.

Large-window chart background bitmaps track regions that differ from the static prefix. Handoffs between layers and full frames update old foreground, new charts, and changed background together. On initial setup, unknown pixel provenance, or differences covering at least half the window, the entire background is copied.

When a header and table change together, one enclosing rectangle can span the window. During a full repaint of the static prefix on the same base color, the renderer can combine added, removed and changed primitives into at most four regions if the cached texture and both snapshots are available. If their total area is below three quarters of the window, only those regions update the prefix cache. A returning swap chain buffer then needs only missed updates and the animated suffix. Scrolling and layer handoff retain their own recovery paths.

Continuous zoom may repaint the static prefix near a chart on the next frame. When a hardware composition swap chain presents a complete frame directly, copying a repair rectangle back to the cache can wait if it covers at least 262,144 pixels, the merged area is at most half the window and the animated suffix needs no prefix texture reads. The current frame still shows every change.

The cache records the pending rectangle. The next frame merges it with new changes and redraws the combined area. When changes stop, the renderer completes the cache too. The compositor tree cannot use the texture until then. Active chart layers, scrolling and partial layer updates still write back immediately. If contents cannot be verified, the entire prefix is redrawn.

### Handoff between composition bitmap and swap chain

Full-frame repaints and layer scrolling share a root visual and background bitmap. For sample updates, hover and cache waits, the renderer switches the background and child layers in the same commit. Peaks continue moving from their current positions when scrolling resumes.

After 48 consecutive full frames on the background bitmap, hardware rendering prefers switching back to the swap chain on a frame without new tile uploads to reduce copies and composition commits. Continuous uploads or software rendering retain the 2-second limit. A successful handoff releases the old chart surface pool. Minimizing or hiding frees active layers. Device and size changes trigger cache checks.

During hardware animation on the composition swap chain, a busy queue preserves the current buffer and dirty regions for the next refresh. After two consecutive busy responses, the renderer submits the latest full frame without blocking at sync interval 0, allowing Windows to combine queued frames. The first success restores interval 1. The next four flips still report the entire window to replace stale compositor regions. Root visual handoff and new device binding retain synchronized presentation.

Operations such as starting a scroll or expanding and collapsing rows switch the display from chart layers or the dialog scrim back to the swap chain. DWM composes the screen into its own few buffers and redraws only the regions reported as changed each time. If only the current frame's dirty rectangles are reported after the switch, buffers that have not yet been fully redrawn still hold the pre-switch image elsewhere: rows before expansion or sidebar values before scrolling flash on screen for one refresh cycle. Window capture does not see this frame; only filming the screen does. The 4 flips after switching back to the swap chain therefore report the whole window, after which dirty rectangles resume.

On switching back, the swap chain still holds the image from its last flip, which may be several seconds old. DWM waits for this flip's frame to finish drawing before showing it, but the root visual commit takes effect at the next composition. The renderer therefore waits for the GPU to finish the current frame before committing the root visual, for at most 50 ms; the first binding of a new swap chain after changing the rendering device also waits and reports the whole window. On an i5-13500HX with an RTX 4060 Laptop GPU, one wait takes 0.06–1.4 ms; without waiting, 11 of 14 switches had not finished drawing at commit time.

When Windows supports an independent surface factory, chart bitmaps share their own allocation pool. The pool is returned when the window shrinks to half or less of the pool's maximum viewport area, when leaving a chart page or when hiding the window. Leaving a page with moving charts also immediately frees the full-window static prefix texture and staged empty atlas pages. The old image stays visible during handoff. The renderer commits old surface releases asynchronously after the new frame commits. Switching back to the swap chain during scrolling also requires an extra commit. Chart output is discarded after the switch commit, and subsequent frames only flip the swap chain. Without the extra commit, the background bitmap would retain VRAM until the next chart-layer commit.

When hiding or minimizing the window—regardless of whether the last visible page used chart layers—prefix and scroll-copy textures, backup snapshots, batch constant buffers, and grown instance buffers are freed, resource bindings are cleared, and `IDXGIDevice3::Trim` is called. One second after scrolling ends, a window timer frees the full-window scroll backup even if the page has stopped repainting.

## Partial repaints and display cadence

The Windows renderer caches the static frame prior to the first animated primitive and reuses it via raw pixel copies, blending subsequent primitives in original order. Pages without animated primitives likewise diff against the previous frame and repaint only changed rectangles. Static snapshots retain at most 20,000 primitives and are freed when the window hides.

For large scenes that need a static prefix repair and an animated suffix together, the renderer uploads only prefix primitives that can touch the repair rectangle, followed by the entire suffix in order. Clearing the repair area is optional when the interior of the first opaque solid rectangle covers it fully. Clip edges, rounded corners and borders are excluded from that interior. When a scroll copy expires, the window also releases temporary scroll matching tables and excess spare snapshots.

### Static primitive diffing

New scenes diff static primitives in segments grouped by primitive kind and scene sort key `(order, texture_id)`: unchanged prefixes and suffixes within each segment are trimmed first, followed by monotonic lookahead resynchronization so inserting or removing primitives earlier in the scene does not mark unchanged sibling regions dirty. The lookahead window decays with consecutive mismatches and tightens reverse upper bounds from recent hits, keeping local insertions/deletions constant-time to resync while falling back to a linear scan for wholesale changes.

Local changes clear only old and new bounds, filter batches by dirty-rect bitmasks, pre-resolve sprite views, deduplicate consecutive pipeline bindings, repaint affected primitives, and update the corresponding cached pixels. Moved or deleted content also restores its previous bounds, with dynamic curves restoring their previous-frame clip rects.

Identical primitives whose atlas texture was re-uploaded since the previous frame are also treated as changed, because reclaimed texture IDs are reused by the next same-sized image.

A full redraw is used when:

- Window size or graphics device changes
- Widespread changes occur
- The prefix contains paths or external surfaces
- Repairs cover more than half the window (a full redraw copies less)

Shadows participate in diffing by their blur extent (three times the blur radius beyond bounds), so light-theme card shadows no longer force full-frame repaints. During continuous widespread changes (such as scrolling a list), the full frame is no longer copied into the cache every frame.

### Batches crossing the animation boundary

Draw batches that span the static/animated boundary are split in original order. The animated portion repaints only when its primitives change or intersect a region being restored. Frames that change only static content (such as hover backgrounds) no longer redraw charts: changed regions repaint only with the static primitives touching them, and the cache updates only the repaired rectangles.

When the same frame needs a background repair and a chart redraw, the renderer clears and repaints the background inside the repair rectangle. Full-window back buffer restoration subtracts the repair area and copies only the remainder. Partial restoration also excludes fully covered repairs. Outside the independent image composition path, the renderer can extend the draw clip to the whole restoration rectangle if its thin outer edges total at most one eighth of the repair area and at most 131,072 pixels. This avoids copying those edges. Cache writeback stays within the original repair rectangle and the compositor receives the complete changed region.

Translating curves still cover their full clip bounds to prevent trails. New samples and window changes recheck drawing order, bounds and resources.

### Compositor tree updates

The first full redraw marks the dynamic bounds of charts. When a new scene has identical static content and image resources, the compositor tree is reused and only positions update; pointer-move notifications determine repaint bounds from actual pixel changes.

Charts scrolling at the same speed share one translation transform: each layer updates its own matrix only when its offset differs from the majority, so each scrolling frame usually updates just that single offset. When a new sample arrives and a full-redraw frame replaces the compositor tree, the tree's visuals, clips, and transforms are retained while chart bitmaps are freed in the same commit; when the next compositor tree has the same group bounds, it adopts those objects in draw order and updates only changed clips, content, offsets, and transforms. Trees containing reading dots or dynamic images are not retained. In the multi-core view with over twenty charts, each sample previously created and committed ~60 visuals and set every matrix every scrolling frame.

A compositor tree is built when chart motion has been detected within the last 3 seconds. While hovering over a performance chart, the dot redraws every frame with the curve; when the same chart texture translates horizontally within a fixed clip rect, the renderer still reuses scrolling layers. When **Chart animations** is **Off**, charts update only with repaints on sample arrival without such motion. Previously, stationary charts still rendered offscreen foregrounds and launched a background scan on every repaint, only for the next repaint to restart before the scan finished, more than doubling the app's GPU usage during hover and icon animations.

When changes such as hover backgrounds fall outside all dynamic layer bounds, only the corresponding background rectangles of the compositor tree are updated while committing current chart positions. When a tooltip is already on its own foreground layer and both the curves and underlying background are reusable, the renderer repaints only the tooltip's old and new bounds on the foreground texture. When the background beneath a chart changes, affected charts are re-composited.

On frames where the compositor tree displays the charts and only background rectangles update, charts are not presented from the render target and are therefore skipped, to be filled in on the next full-present frame.

### Scale transitions and phase caching

Scale transitions animate via the height and position of existing textures. During scale transitions or when phase caches exceed budget, eligible charts can redraw within their own clip rects and update opaque surfaces in the same compositing group; process overview, details, and the **Performance** page share this path.

Backgrounds are verified by the GPU and copied from the static cache while curves use the existing area sampling; other charts keep their own caches. Position-only updates resume after the transition; on budget fallback, same-sized local textures and surfaces are continuously reused. Both cache types share the VRAM cap, freeing non-reusable surfaces first on replacement and clearing on hide, resize, or device change. Specific budgets and pixel coverage bounds are documented in [Windows renderer patches](../../vendor/gpui_renderer_d3d11/ARGUS-PATCHES.md).

Steady-state regions at 2x texture density use four equally weighted linear taps instead of computing general per-pixel area weights; scale transitions and texture edges continue weighting by actual coverage area. Both branches share premultiplied color and transparent-border rules.

### Swap-chain buffers

A three-buffer swap chain returns the buffer presented three commits ago, and DWM reads all pixels of a buffer when recompositing the window. Each frame therefore paints both the current frame's changes and any changes that buffer missed since it was last drawn, while `Present1` reports only the region changed since the previous present. After a non-`S_OK` present, resize, hide, or device loss, the next several frames rebuild the entire buffer.

### Scroll copy

During wheel scrolling, each smooth-scroll frame lands on an integer device pixel; during page switches, the incoming page also moves by integer device pixels and stays fully opaque throughout. Scroll containers and sliding pages register their visible bounds and offsets in the scene, and the renderer retains the previous frame's image and primitives for 1 second after content moves.

#### Selecting repaint regions

When a new frame shifts from the previous frame by integer pixels only, the renderer copies pixels within the visible bounds by that offset and inspects primitives one by one:

- Primitives that moved intact are supplied by the copy.
- Solid backgrounds that stayed stationary, have no rounded corners or borders inside the visible bounds, and sit beneath all moving content have identical color before and after the copy.
- All other stationary primitives (including those in newly exposed regions or where old pixels were copied over them), screen-space dithered gradients, newly appearing, disappearing, or changed primitives, and newly exposed rows are repainted. Repainting covers their current bounds, original bounds outside the copy region, and where old pixels landed after copying, in at most 8 clipped passes.

Comparison checks only each primitive's actual painted bounds: masks round outward to device pixels, so as a list moves, a truncated text mask's edge can shift by 1 pixel outside the glyphs without changing painted output and is not treated as a change.

Rectangles to repaint first merge overlapping or contained rects; if more than 64 scattered rects remain, merging down to 8 is skipped and normal drawing is used so merging itself does not take too long. If the area to repaint exceeds three-quarters of the visible bounds, or a large jump exceeds the reusable region, snapshot matching is skipped early in favor of normal drawing; horizontal table scrolling moves rows independently and also uses normal drawing. Matching reuses a `ScrollScratch` buffer and resynchronizes the scan cursor via a lazy hash index when whole rows scroll past the linear window; during scrolling, compositor chart-tree promotion and full-window prefix copies are deferred, and software rendering avoids reusing in-flight textures that would block the UI thread.

#### Cache writeback and partial recovery

During vertical list scrolling, the renderer wraps rows circularly within the visible bounds of the cache texture; horizontal page slide-ins wrap columns in the same way. Shifted pixels are still copied to the display buffer while the cache texture only adjusts its offset, writing back only newly exposed regions and other repainted areas afterward.

Reverse scrolling and partial repaints both keep the current mapping. Diagonal motion, or changing visible bounds or scroll axis while the offset is non-zero, writes back all changed regions; if one of those regions covers the entire previous visible bounds, it is written back in window coordinates so the next frame can reuse the cache along the new axis. A full-frame copy also resets the offset to zero.

When a sibling view repaints while an unmoved scroll container replays from a cached view (`scene.scroll_regions` omits that container), the renderer keeps the valid `ScrollCopy` and last-seen container offset. Subsequent partial repaints (`render_whole`) restore stale regions outside the changed area (`stale \ change`) on the back buffer directly from `ScrollCopy`, avoiding discarding the backup or repainting unchanged primitives during alternating pans and scrolls.

During this retention window, local changes such as charts or hovered rows also update the cache. Under hardware acceleration, a regular draw resets the offset to zero with a single full-frame copy. Under software rendering, if the cache matches the previous frame and its backdrop mode, only the cumulative regions changed since the last present are written back; full-window presents, more than eight regions, or a combined area exceeding three-quarters of the window still use a full-frame copy.

Smooth scrolling draws one final frame after the last step so elements that read scroll position during rendering (such as sticky group headers) settle into place. [List scroll copy checks](../development/performance/scenarios.md#list-scroll-copy) compare the result pixel-for-pixel against a full redraw. Under fractional scaling, glyph-edge sampling positions can affect results: hardware acceleration requires exact agreement across all channels, while WARP allows up to 2 levels per channel.

On an i5-13500HX at 1240×800 in a release build with **Hardware acceleration** off, scroll copy reduces CPU usage from ~8.3–9.5 s/s to 2.7–3.6 s/s when scrolling the process list and from ~3.9 s/s to 2.4 s/s when switching pages; with **Hardware acceleration** on, GPU usage is unchanged.

### Background copy and region merging

Under fractional scaling, rounding a clip rect outward can extend 1 pixel past image bounds. The background compositing shader covers the full clip rect and restores pixels outside the image from the static cache, preserving this compositing path; overlapping regions and unsupported primitives still fall back as before.

Separate chart regions are copied and submitted individually, while regions in the same row or column are merged to bound GPU command count. Unchanged glyph, shadow, and underline instances and viewport parameters remain in GPU buffers and update only on new scenes, resizes, or device changes.

Grid lines are cached with the static background. Isolated chart regions can read the background directly and blend with the same coverage; overlapping regions or temporarily unavailable textures fall back to background copies and standard blending. Both paths share texture density, stroke widths, and sampling rules.

### Pixel comparison tolerances

Allowed 8-bit per-channel rounding differences for pixel comparisons are:

- **Composited chart frames**: at most 2 levels; monochrome fill interiors match pixel-for-pixel.
- **Hovered overview cards**: charts follow the composited-frame tolerance; blank card regions match pixel-for-pixel.
- **Other repaints**: at most 1 level.

### Compositor clock

Windows 11 prefers the compositor clock to drive animations, capping each wait at twice the refresh interval clamped to 36–100 ms; Windows 10 uses `DwmFlush`. If a variable-refresh-rate display idles and times out the wait, that frame skips extra sleep, and two cumulative timeouts switch to `DwmFlush`. When the display is off or occluded, only the remaining refresh interval is slept while keeping the compositor clock.

When Desktop Window Manager (`dwm.exe`) crashes or exits, DirectComposition windows count as hidden until it restarts. The frame clock suspends drawing for those windows and retains pending requests. Rendering resumes within about one second of compositor recovery. During the outage the compositor clock still signals and `Present1` succeeds, but the frame has no destination. On Windows build 26100 and later each submission leaves two handles in the process until graphics device destruction. Occasional draws outside the frame clock, such as direct `WM_PAINT` and resize handling, still submit.

The swap chain presents with sync interval 1 and acknowledges the current request when drawing starts so the next sync signal arriving during drawing still takes effect. See [DCompositionWaitForCompositorClock](https://learn.microsoft.com/en-us/windows/win32/api/dcomp/nf-dcomp-dcompositionwaitforcompositorclock) and [IDXGISwapChain1::Present1](https://learn.microsoft.com/en-us/windows/win32/api/dxgi1_2/nf-dxgi1_2-idxgiswapchain1-present1).

## History charts

History charts are drawn as step curves, while live charts on other pages continue to use monotone cubic Bézier curves.

### Following latest

While following the latest readings, windows up to 6 hours query newly added readings after every sample, and longer windows query once a minute. Series queries and point-in-time queries each allow at most one in-flight request: samples arriving in the meantime trigger an immediate follow-up once the reply arrives, and stale replies are discarded before issuing the current query.

The right edge of the window trails the current time by two sampling intervals plus 250 ms—matching live charts—so the latest reading is already drawn before the window edge reaches its timestamp. Querying on an exact 1-second cadence would skip early-arriving samples, and trailing by only 1 second would let the curve tip periodically detach from the window edge for about a second.

While following the latest readings, merged buckets are drawn only through the last completed bucket. Because the in-progress bucket's average changes with every sample, drawing it would make the rightmost segment bounce up and down. Each newly completed bucket animates left-to-right over 450 ms, easing from the previous bucket's value to the new value; at most one bucket (~3–4 px) stays blank at the right edge.

When the latest reading has not updated for more than 10 seconds (recording off or sampling paused), the window edge advances in whole seconds. Advancing by milliseconds would change the curve tip on every draw, re-rasterizing the texture as soon as each build finished and repainting continuously.

### Moving with the clock

When the window is 15 minutes or shorter, **Interface animations** is on, and **Chart animations** is not **Off**, the window moves continuously with the clock. The curve texture is rasterized for the window of the latest reading and re-rasterized once per second as new readings arrive. In **Smooth** and **Balanced** modes, intermediate frames only shift the painted texture to the current time (`Window::update_painted_bounds`) without re-layout. Time tick lines are drawn into the same texture and move with the curve.

Time labels, selection ranges, and cursors are drawn with the chart card: the card repaints independently using the sub-millisecond window while the rest of the page replays. When the window moves slowly, the card repaints every quarter device pixel (glyphs are positioned to quarter pixels); when moving faster, roughly 30 times per second at up to one device pixel per repaint. **Power saving** mode repaints the card only on whole device pixels.

Time labels draw text directly at their timestamps without layout rounding. Selections and pinned cursors lay out on the device pixel at or before their position and translate by the remaining fractional pixel; borders, text, and icons stay on integer pixels. Unrecorded gaps are drawn into the curve texture (see the next section).

Moving curves are translated by the Windows compositor, and moving labels update only the compositor tree's background rectangles. To enable this, chart cards use an opaque chart background and process-table sparklines rasterize into images at device resolution, preventing backdrop bleed-through or vector paths from forcing full-window repaints every frame. At 1240×800, 165 Hz, and a 5-minute window (development build), this approach raises presented frame rate from ~6 fps to ~150 fps, lowers busiest GPU engine usage from ~2.5% to ~0.3%, and reduces process memory by ~15–20 MiB.

### Unrecorded gaps in a moving window

While the window is moving, hatching and labels for unrecorded gaps are drawn into the curve texture above time tick lines and beneath curves (`charts::Hatch`). Drawing them on the page beneath curves would move them on every card repaint: the renderer would repeatedly rescan and reinstall the compositor tree for narrow gaps, while wide gaps would exceed the estimated VRAM budget and abandon compositing every frame. Fading gaps during range transitions and stationary windows continue to be drawn by the page.

Hatching evaluates the page pattern's shader formula at device-pixel centers (device pixels, 45°, one stripe every 7 px), assigning the same value to all texels belonging to one device pixel in supersampled textures; sampling at individual texel centers would dim the line core by about one-fifth after averaging. As the texture translates by fractional pixels, hatching interpolates just like tick lines, leaving line cores slightly softer than when stationary.

Gap labels are laid out by DirectWrite in the UI font with grayscale anti-aliasing into device-resolution images composited into the texture, with baselines on integer device pixels, and are reported to assistive technologies. Because the texture translates as a unit, labels no longer stay centered within the visible portion of a gap: gaps no wider than half the plot width center the label in the gap, while wider gaps place it one-quarter of the plot width before the gap's end.

Drawing unrecorded gaps into the curve texture restores once-per-second compositor tree installation (dropping GPU 3D usage from ~1% to ~0.2% in a quick build at 1684×1102 and 125% scaling, matching gap-free windows).

### Switching to the History page

When switching to the **History** page, the window and navigator start directly at their target positions rather than easing from where they were left (or initial defaults on first visit): easing would sweep the timeline across the entire intervening span during the 250 ms slide-in.

Hovering over the **History** tab starts the query early, so the page usually has curves and readings from its first frame.

#### Drawing during slide-in

During the slide-in, query results and command completions wait until the slide finishes before repainting the whole page; when a curve texture finishes, only the chart card repaints, and charts pause texture translation to move with the page. Previously, every full-page paint (~15 ms in a development build) stalled the first few frames of the slide-in.

Curves stay stationary relative to their cards during slide-in. The card therefore draws the time window for the end of the transition so scrolling can resume from the same position. Using draw time would apply 250 ms of motion in one step at the end, about 1.1 device pixels on a 5-minute chart roughly 1,360 pixels wide. Slide timing restarts after the first frame and the card redraws once with the revised end time.

Y-axis range, secondary reading and latest time bucket start at their destination during slide-in. The first draw of a query still pending on entry also skips easing. Subsequent changes ease normally. Overlapping easing and slide-in would regenerate textures each frame, increasing measured draw time from about 1.2 ms to 5–8 ms.

#### Memory for readings and textures

Each history reading occupies 8 bytes. Finite values retain their double-precision bit pattern. Missing and nonfinite values share a marker. Tracks and the navigator share the active window's readings, copying only when combining ranges or truncating the final bucket.

After successful Windows texture uploads for history tracks and the navigator, the chart cache keeps only atlas keys and draw parameters for the current window and releases CPU pixel data immediately. Color images retain the same precision for ticks, curves and unrecorded intervals. Prepaint checks tile image IDs and regenerates invalidated textures from current readings after device recreation. On upload failure the renderer retains pixels and uses ordinary image drawing.

Leaving **History** retains current window data and active table results. It releases trend sparklines, fading curves, temporary readings for other ranges and results from the other table mode. If the current readings cover the entire navigator range, the separate overview data is released too.

After leaving **History** or **Performance** for 2 seconds, a background thread reclaims idle heap space. While off **Performance**, it first releases hidden chart series, device previews and layout data, keeping still-visible charts such as process overview and details charts. Another page switch during the delay cancels the pending reclamation.

History records the departure time. After 2 seconds on the new page, the background thread first releases daily indexes, decoded data and recent file fragments last queried before that time. Later reads retain their indexes. If a lock is busy or the page changes again, the sampler still enforces its normal idle expiration.

### History curve prefetching

A time range change waits up to 500 ms for readings. Prefetched or cached readings start zoom immediately while a background query fills in new data.

After 450 ms on the visible system history page, Argus can prefetch a three-day curve once for the current width and channel. This requires an unchanged range, over a day of records, a live window of one hour or less and enough available memory. Opening the range list reuses cached readings and pending requests. Process trends are queried only after selecting a range.

When following the latest readings, the **Moment** table also retains up to 500 rows of process trends for the previous range. Returning to that range with the same trend metric and no pending request checks freshness from the original query time. Ranges up to six hours refresh every 10 seconds, longer ranges once per minute. Switching preserves the original deadline. Leaving releases the previous range's results.

The trend column indexes by process name and aggregates only visible rows. Expanded instances match by name, PID and creation time. Changes to trends alone reuse grouping, sorting and cell text. New process snapshots update row data.

### Time-range and Y-axis transitions

Window width changes by a common factor each frame, easing in and out over 250–420 ms with longer transitions for larger ratios. The shared timestamp stays fixed, using the latest reading when following. Curves for both ranges move, scale and crossfade by timestamp. The outgoing curve shares readings with the cached range. When narrowing the window, the new curve covers only the trailing portion and fades in proportionally to its coverage.

On returning to a range that moves with the clock, tracks and the navigator rasterize textures at sample time and adjust position and scale each frame. If sample time differs from the target window end by more than 1/16 of its span, drawing uses the target window to avoid exceeding texture margins.

While the new curve is fully transparent, a background thread begins rasterization and the UI can present the original curve. Once the new curve becomes visible, the first-draw waiting rules apply. After switching to a moving range, ticks and recording gaps draw separately for 100 ms before joining the curve texture. This avoids creating large color images immediately discarded during consecutive switches.

A ready texture can upload before it becomes visible and join the scene when needed. While following the latest readings, a range change updates only labels and charts if the live process table's snapshot and trend results are unchanged. A change to either redraws the table.

Y-axis grid lines, labels, and the navigator cross-fade between old and new sets in the same way.

Re-rasterizing the texture every frame for the zooming window lagged one to two frames behind in the background, leaving the old texture too short to cover the new window with intermittent blanks on the left and blocky stretching at large ratios.

When the Y-axis maximum changes due to data, the bounds ease to the new values over 420 ms, curves re-rasterize for the easing bounds, grid lines and labels shift accordingly, and old ticks fade out while new ticks fade in. Easing uses geometric interpolation—matching live-chart scale transitions—anchored at the value that sits at the same height in both ranges (usually zero).

### Steps and gaps

Each point's value stays horizontal across the interval it covers (one sample to the next, or a merged bucket's span) and steps vertically at the start of the next point. Corners are rounded with a radius up to 2.5 px, or half the edge length for edges shorter than twice the radius.

At gaps, the preceding point extends to the start of the unrecorded gap and the resumed point starts at the end of the gap. Hover lookups match the drawn steps (`Points::index_at`): the space between two points belongs to the earlier point, and unrecorded gaps have no point.

Step breaks across unrecorded gaps are sorted by gap start and located via binary search over prefix maximum end times (`Points::gaps_across`), avoiding per-gap linear scans over wide 3-day ranges that would stall per-frame card construction (dropping from 40–55 ms to 2–4 ms in a development build).

### Hover and selection

The hover vertical rule stays on the pointer's device pixel rather than translating with the curve. On every card repaint, the timestamp is recomputed from the pointer position and the dot is drawn on the rule at the step value for that timestamp. While following the latest readings, the curve glides beneath the stationary pointer and the dot, reading, and tooltip update with at most one card-repaint lag behind the texture.

Positioning the rule and dot by data point would make them drift with the curve and then snap back to the pointer on the next point, appearing to jitter.

The hover tooltip has a fixed width and truncates long names with an ellipsis. When the primary metric has per-process usage records, the tooltip lists the top 5 processes; the process-count track counts processes per program.

Hover rankings come from the process fields of single frames or merged buckets. Dedicated GPU memory ranks same-named processes by the sum of their peak VRAM across all GPUs and notes that scope in the tooltip. Because per-process dashed overlay lines require the trend metric to match the primary metric, the dedicated GPU memory track shows the ranking only. The process table's trend column names its metric explicitly—for example, when the top track displays compressed memory, the trend column still shows each process's memory usage.

Fewer processes leave blank lines, and the previous timestamp's list stays visible until the new ranking arrives. Moving or leaving with the pointer, or receiving a point-in-time ranking, refreshes only the chart card.

Clicking and keyboard navigation select on-screen data points, and Esc clears selection. History continues recording while live updates are paused.

## Rate scales

Disk and network chart Y-axes choose the smallest step that covers the peak of the current time window. The **Processes** page overview, **Performance** page main charts and network sidebar previews, and history charts share the same rule; disk sidebar active-time charts stay at 0–100%. Scale transitions follow **Chart animations**.

Each rate steps up from its minimum tier as follows:

- **Disk transfer rate**: 100 KB/s, 200 KB/s, 500 KB/s, 1 MB/s, 10 MB/s, 50 MB/s, 100 MB/s, 200 MB/s, 500 MB/s, 1 GB/s, 10 GB/s, …
- **Network throughput (bits)**: 100 Kbps, 500 Kbps, 1 Mbps, 5 Mbps, 10 Mbps, 50 Mbps, 100 Mbps, 500 Mbps, 1 Gbps, 5 Gbps, …
- **Network throughput (bytes)**: 100 KB/s, 500 KB/s, 1 MB/s, 5 MB/s, 10 MB/s, 50 MB/s, 100 MB/s, 500 MB/s, 1 GB/s, 5 GB/s, …

From MB/s upward, disk tiers use 1, 10, 50, 100, 200, and 500 per unit magnitude; from Mbps or MB/s upward, network tiers use 1, 5, 10, 50, 100, and 500 before advancing to the next unit.

Switching network units keeps these numeric tiers and re-selects the tier for the actual throughput; conversion remains 8 bits per byte. Byte units scale according to **Byte units** (1024 by default, 1000 for **Decimal SI**) without changing the tier numbers; bit units always scale by 1000. Other dynamic scales such as power continue to use integer or round-ten ceilings.
