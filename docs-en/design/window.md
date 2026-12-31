# Window appearance

The window uses GPUI Kit's `TitleBar` and native Windows window management. This page explains the design trade-offs and measured evidence behind window materials, title bar, sizing, render cadence, z-order, and overlays.

## Material and backdrop

Windows 11 22H2 (build 22621) and later use Mica by default; Windows 11 21H2, Windows 10, or systems where OS version detection fails use an opaque background. Mica capability detection shares the exact same version boundary as the renderer's `DWMWA_SYSTEMBACKDROP_TYPE` so no transparent surface is left when the backdrop API is unavailable. Window theme stays synchronized with the UI palette; color definitions are in [Theme configuration](../../resources/theme.json).

The Windows launch flag `--opaque-window` selects an opaque HWND-bound swap chain where Argus draws the theme background itself. Systems supporting Mica retain it by default. Both window modes blend chart fills over their background before display.

## Graphics device and hardware acceleration

Recovery after a graphics device error copies the window list, releases the list lock, and then synchronously notifies windows to rebuild rendering resources and repaint, allowing windows to be created or closed during recovery. Diagnostic logs record the device-lost error code, recovery start, replacement device creation, and per-window recovery completion so any stalled phase can be pinpointed.

**Hardware acceleration** and **Rendering GPU** determine which adapter hosts the rendering device. With **Hardware acceleration** on and **Rendering GPU** set to "Automatic", the first available GPU in system adapter order is chosen. With **Hardware acceleration** off, the software-flagged adapter (Microsoft Basic Render Driver, i.e., WARP) is chosen so the CPU executes the same Direct3D 11 pipeline; if that adapter is unavailable, selection falls back to system order.

When a specific GPU is selected, `D3DKMTOpenAdapterFromLuid` reads the kernel-recorded adapter type and PCI address without waking a discrete GPU sleeping in D3. Matching prefers PCI address plus device ID, falls back to a unique device ID if the card moved slots or ports, and falls back to system order if unavailable.

When [NVIDIA Smooth Motion is active for Direct3D](../architecture/core/hardware.md#gpus), the host first [tests presentation in a separate process](../architecture/host.md#sampling-scheduling). If the test succeeds, the main window and tray flyout use an opaque background and an HWND swap chain while keeping NVIDIA hardware acceleration; the driver decides on its own whether to interpolate frames.

The host restricts eligible NVIDIA adapters for the session by adapter LUID via `register_windows_graphics_filter`. Automatic selection, explicit GPU selection, runtime switching, and device recovery all run this check before creating a device. If the test fails or the window has already chosen transparent composition mode, Argus tries GPUs from other vendors in system order and finally falls back to WARP.

Settings are read before creating windows. When toggling **Hardware acceleration** or **Rendering GPU** at runtime, the frame clock thread detects that the current device no longer matches the requested setting and runs the same recovery flow to switch devices, rebuilding rendering resources and repainting both the main window and tray popup. Because the previous device is still valid, the two post-device-loss waits are skipped.

Visible composited windows keep their previous device's composition target and last frame (`Retired`) until the new device commits its first frame, preventing blank flashes during the switch. Pending visual-tree binding (`swapchain_bind_pending`) is tracked separately from `Retired` old resources: if the window is minimized or hidden before the first present completes, old device textures and swap chains are freed immediately, and the first frame after restoring still binds the new swap chain without leaving a blank window. Already hidden or minimized windows and `--opaque-window` windows free old device resources upfront.

Software rendering devices also use chart compositing layers; see [Compositing under software rendering](charts.md#compositing-under-software-rendering). Startup diagnostic logs record `hardware_acceleration` and `graphics_adapter`, and adapter entries include `software`.

## Partial redraws and image clarity

Partial redraws reuse unchanged pixels in swap chain buffers. A filter that writes to the buffer during presentation can repeatedly process the same static text and icons. They gradually blur until that region is redrawn.

Before the first full-frame submission, the hardware renderer copies the top-left 160 × 64 pixels. It samples the same buffer when it returns and compares both RGB samples without blocking subsequent draws. It then releases the samples. A device replacement restarts the check.

If the pixels changed, the renderer redraws the entire frame and switches to a DirectComposition bitmap on the same GPU for subsequent submissions. For an HWND swap chain or if bitmap submission fails, it restores the entire buffer from clean rendered content after every flip. The `Back buffer changed during presentation` diagnostic entry records whether the renderer used the bitmap.

## Fallback to another device on window creation failure

If the renderer fails to initialize on the current device when creating a window, the window opens on another device instead of exiting the app. On hybrid-GPU laptops whose display is wired to the integrated GPU, the system may still list a render-only discrete GPU first, and certain drivers have removed the device immediately after creation (`DXGI_ERROR_DEVICE_REMOVED`). On device removal, Argus recreates the device on the same GPU model and retries once. If it still fails, that adapter is excluded for the rest of the run and Argus tries the next GPU in system order and then WARP.

Subsequent device creations (including recovery after device loss) skip excluded adapters. Once the window opens, the frame clock thread runs the device-loss recovery flow to unify all windows onto the same device. The same physical GPU may appear under multiple LUIDs (for example when rendering for a virtual display), and each listing is excluded independently.

Diagnostic logs record the failing step (swap chain, render target, pipelines, DirectComposition, etc.), HRESULT, device-removal reason, adapter ID, and attached output count, along with retries, exclusions, and replacement devices. Adapter selection logs also include the attached output count (0 indicates a render-only discrete GPU). Development test instances can simulate this failure with `ARGUS_GPUI_TEST_FAIL_RENDERER=hardware` (step file `renderer-fallback.json`).

## Title bar and page bar

Controls are separated by scope:

- **Title bar**: holds only the brand mark, current page search box, and window caption buttons.
- **Page bar**: holds page controls, the **Find window’s process** button, and the **More actions** menu.
- The **status bar** shows update notices on the version badge. Refresh controls offer pause and interval selection. Measured text widths reserve room for uptime and unresponsive warnings. Other readings appear only when each fits in full. When space runs short, refresh controls and permission badges collapse to icons and spacing shrinks. Clicking a system reading opens its details.

Separating them prevents buttons clustered in the title bar from fragmenting the drag region or forcing controls and the search box to wrap when the window narrows.

### Title bar and caption buttons

The title bar is 48 px tall. The search box takes 30% of window width, clamped between the placeholder text width and 480 px, leaving more drag area as the window narrows.

Caption buttons are drawn at Windows system caption dimensions—46×32 px each—flush with the top-right corner (`frontend/caption.rs`). From left to right they are **Always on top**, **Minimize**, **Maximize** (**Restore** when maximized), and **Close**.

The last three register as native window control areas (`WindowControlArea::Min`, `Max`, `Close`) so Windows performs native hit testing and **Maximize** preserves Snap Layouts. **Always on top** is a regular client-area control.

The 16 px strip beneath the caption buttons and the rest of the title bar register as a drag region (`WindowControlArea::Drag`), with double-click to maximize.

### Page bar compact levels

The page bar sits to the right of tabs in top navigation, and at the top of the page in side navigation. When the **Processes** page uses a compact page bar, top navigation stays on a single horizontally scrollable row; side navigation scrolls vertically when height is insufficient.

As the window narrows, the side navigation temporarily narrows without changing its saved width. When the side pane and at least 160 logical pixels of page content cannot fit together, navigation temporarily moves to the top; when width returns, navigation restores its saved position and width. At least 16 px of gap is kept between tabs or page title and controls, registered as a drag region.

When space runs short, the page bar steps through these compact levels in order:

1. Top navigation tabs show icons only.
2. If still tight, page controls move to a second row.
3. Only as a last resort do tabs wrap.

Compact levels are chosen from actual available space in the page bar (`fit_toolbar`) rather than fixed window widths, so pages with more controls collapse to icons earlier.

Tabs morph between text and icons: width follows a 250 ms easing curve while text fades out first and icons fade in afterward. During the morph, tabs do not wrap, overflow clips before the drag region, and page controls stay in place.

## Window sizing and restoration

Default launch size is 1000×680 and minimum client size across all pages is 640×480 in logical pixels, both defined in [Application configuration](../../resources/app.json). Windows adds window borders when computing minimum tracking size.

The minimum width matches the narrowest common snap region: half of a 1920×1080 screen at 150% display scaling and one-third at 100% display scaling are both 640 logical pixels wide. Narrower windows can show only a few lines of content. UI scaling does not change the minimum window size; at 150% UI scaling a minimum-sized window has a 427×320 layout space, where the sidebar narrows, the **Performance** page under side navigation collapses its device list, and the page bar enters the compact levels described above.

When saved window bounds exist, the saved size is restored. If the primary monitor's work area (excluding the taskbar) is smaller than the minimum size, the minimum size clamps to the work area. On hidden startup, the platform layer calibrates the initial client area by DPI while preserving current desktop focus. Dragging, resizing, system buttons, and hit testing are handled by the native framework.

When restoring window bounds or maximized state, native size notifications can arrive synchronously inside a UI update. Those notifications are coalesced until the update finishes, at which point the latest client size and scale factor are read to re-lay out and paint the full window; normal drag resizing still updates synchronously.

On cold launch through the Task Manager replacement entry point, the main window is created hidden and then restored to its saved position. Restoring a maximized window uses non-activating minimize and restore; on restore, the drawing buffer updates to the actual client area (reusing the existing buffer if dimensions match) so layout and paint bounds stay aligned.

## Secondary windows

Features that need space and benefit from comparison with the main window have their own windows. These include process rules and the [monitor editors](../architecture/frontend.md#monitor-editors). They use the main window's material, theme, scaling and window controls. The title bar is 40 px high and has no always-on-top button. In the rules window, it shows only the icon and title. In the monitor editor, it switches the monitor being edited and holds the tips, undo, redo and display switch.

On first open, the secondary window centers over the main window and fits within the monitor's work area. Subsequent requests activate the existing window. Minimizing the main window leaves secondary windows alone. Hiding it to the tray closes them.

## Activation and always on top

When opening Task Manager via Ctrl+Shift+Esc or the taskbar menu, the replacement launcher hands foreground activation rights to the Argus process holding the main window once the UI is ready. Cold launches and waking an existing window follow the same flow. Readiness checks when enabling replacement remain silent.

With **Run as administrator** on, when the user opens Argus directly, the original process tries to hand foreground activation rights to the bootstrap process started by the scheduled task before exiting, and the bootstrap process passes them on to the newly created UI process. Hidden launches, restarts after updates, and Task Manager replacement do not take this path. If Windows refuses the grant, startup proceeds normally.

On explicit window activation, if an independent topmost window covers the main window's center and occludes at least one-third of its area, Argus temporarily enters the topmost band and moves to the front. Detection reads window properties only without sending synchronous messages, so it still works even if the occluding window is hung.

Upon losing activation or hiding, Argus returns to the normal band; when switching to another normal window, Argus places itself behind the newly activated window to preserve z-order; when switching to the desktop, it only clears temporary topmost promotion without ordering itself behind the desktop host (`Progman` or the desktop-hosting `WorkerW`). An Argus window that was already pinned on top stays pinned. Small tooltips and popups owned by the main window keep their own z-order.

**Always on top** places the main window in the topmost band (`activation::keep_on_top`), and the `alwaysOnTop` preference applies after window creation. Enabling it ends any active temporary promotion, after which losing activation or hiding no longer reverts to the normal band; turning it off returns the window to the normal band and temporary promotion on activation resumes normally.

Test instances save the preference without changing window z-order, because pinning a bottom-most test window would cover the active desktop.

While dragging the page bar's **Find window’s process** crosshair, the main window temporarily drops to the bottom without releasing mouse capture or focus so occluded windows are exposed. The target highlight frame is drawn in an independent click-through layered window (`UpdateLayeredWindow`) without sending paint messages to the target window, working across DirectX swap chains and elevated windows. On release or cancel, the highlight window is destroyed immediately and the main window's z-order is restored according to whether **Always on top** was enabled beforehand.

## Frame clock and rendering

Native window messages drive sampling cadence and chart scheduling. Continuous rendering pauses when minimized or hidden to the system tray, and a fresh snapshot is requested upon restore.

On the next vblank, the frame clock invalidates only windows that requested a new frame: those with dirty views, running animations, or unpresented output. Chart animations below native refresh rate (such as **Balanced** mode) count down display periods on the clock thread via `FrameDemand::request_after_vblanks` to skip intermediate vblanks, while any newly arriving immediate request can advance to the very next period.

When a session locks or a display turns off, Windows still reports visible windows and `Present` may never return `DXGI_STATUS_OCCLUDED`. The host calls `set_desktop_unseen` in response to session and power notifications. The frame clock treats all windows as hidden, as it does for other virtual desktops. It releases chart layers and retains pending frame requests. Incoming samples update data only. Unlocking or turning the display back on wakes the clock immediately. The next vertical synchronization draws the latest content.

Visible windows whose content has not changed no longer receive `WM_PAINT` on every refresh; the frame clock thread sleeps and checks device state only once per second. A window currently painting still gets invalidated if a vblank passes mid-paint, so frames taking longer than one refresh start the next frame immediately upon completion.

### Painting hidden windows

When a hidden window receives `WM_PAINT`, it only validates via `BeginPaint` / `EndPaint` without painting, deferring painting until the window is shown.

Restoring opacity after a window fade-out leaves a dirty region on the hidden window. `ValidateRect` returns success on a hidden window without clearing that region, causing Windows to keep generating `WM_PAINT` and preventing the UI thread from sleeping (previously burning ~0.84 cores continuously in a release build at a 5-second background sampling interval). Validating with `BeginPaint` / `EndPaint` brings tray and minimized process CPU time to ~10 ms/s each, with no frames submitted while hidden.

### Painting during resize

When the window resizes, the platform layer usually draws and presents a frame inside `WM_NCCALCSIZE` for the incoming client size before Windows applies the new size.

When the rendering GPU has no display outputs, resizing swap-chain buffers may have to wait on another GPU. In that case, when maximizing, restoring, or doubling or halving the client area (or more), the window updates its layout on `WM_SIZE` first and resizes buffers only once for the latest dimensions right before painting the next frame. Small incremental edge drags still pre-paint.

DWM displays the new size on the very next composition after `WM_NCCALCSIZE` returns, whereas `WM_SIZE` does not arrive until `SetWindowPos` completes—4–13 ms later in cross-process resize measurements. Waiting for `WM_SIZE` to paint leaves the new size displaying old content for two to three refreshes, exposing blank background strips with caption buttons stranded at their old positions.

On the **Performance** page on a 165 Hz display, pre-painting lowers the average time spent showing stale content at the new size from 10.0 ms (release build) to 2.3 ms (most resizes show zero stale frames, and the rest at most one refresh). That remaining single refresh comes from DWM composition timing and cannot be reduced further by waiting for GPU completion before returning or presenting with sync interval 0.

## Overlays and shadows

Menus, dropdowns, tooltips, and notifications differentiate elevation via background and border with drop shadows disabled; dialogs use a backdrop scrim and shadow. Plain and wrapped tooltips share `widgets::tooltip_text`, which overrides the component library's default shadow.

Certain NVIDIA display setups exhibit a bright halo when rendering overlay drop shadows over translucent pages, which disabling shadows avoids. The halo was observed on an RTX 4080 SUPER at 4K, 150% scaling, HDR off, and disappeared whenever a screenshot tool was active.

Menus and submenus vanish immediately on close. Dropdowns open by clipping outward from their anchor edge (167 ms, decelerate) without fading in, and close by clipping back toward the anchor edge (83 ms, linear) without fading out. During a fade-out, the entire overlay is translucent and brightens as a whole in the same environments, appearing as a white flash on close.

The window's root view draws dropdown lists. Lists in the first-run guide and **Run new task** record the ID of their dialog. A list appears above that dialog only while the dialog is on top, so its closing animation cannot cover a dialog opened afterward.

## Dialog backdrop

On Mica windows, the dialog backdrop linearly animates its dimness over 167 ms. The Windows renderer draws the page and dialog into separate premultiplied-alpha surfaces with a solid scrim layer between them. DirectComposition updates the scrim's opacity per display frame while the UI thread simultaneously measures popups, lays out release notes, or refreshes the process table. Title bar buttons and the dialog panel render above the scrim while page cards keep their own opacity.

From the first panel opening until the last panel closes, the window keeps the same layer stack. On close, the panel and scrim begin fading together, with the panel removed after 100 ms; once the scrim finishes fading to full transparency, the window returns to normal rendering.

Panel scale timing is documented in [Native frontend](../architecture/frontend.md#dialogs-and-input), and layered rendering in [Windows renderer patches](../../vendor/gpui_renderer_d3d11/ARGUS-PATCHES.md).

Nested panels share one scrim. Closing an upper panel leaves the underlying panel at its existing dimness. Reversing mid-fade continues from that frame's current dimness at the same rate. Opaque windows draw the fade directly over the page. Mica windows lacking layered compositing use a fixed scrim and restore brightness when the last panel disappears. With **Interface animations** off, panels and the scrim appear and disappear immediately.

Caption buttons remain interactive while the scrim is active: their icons keep full brightness while button backgrounds dim along with the title bar.

Using a separate layered scrim avoids a brief white flash seen on certain NVIDIA setups (such as dark-theme Mica windows on an RTX 4080 SUPER), where earlier versions compositing the scrim and 3.5%-white translucent cards into the same surface flashed cards on dialog close; the layered scrim brightens smoothly without flashing. When verifying, watch both card interiors and adjacent blank Mica regions.

## Regional ClearType proposal

Text in both Mica and opaque windows uses RGB subpixel anti-aliasing per system settings; for the Mica approach see [ClearType on Mica windows](#cleartype-on-mica-windows), and for the current implementation see [Native frontend](../architecture/frontend.md#scaling-and-typography). Before that, reading areas in Mica windows used translucent backgrounds with calibrated grayscale text, and a proposal for regional RGB text on Mica windows was evaluated. That proposal was prototyped but not adopted, and is recorded below.

The alternative caches both RGB and grayscale coverage for the same glyph in the shared renderer. When drawing text, if the same render surface already has a fully opaque background covering the visible glyphs and text aligns to device pixels, RGB is used; text over Mica, near rounded corners, fading, or scaling uses grayscale. Replaying caches re-evaluates based on current background, clip, and transform.

The prototype expanded RGB coverage by placing opaque theme backgrounds behind the process table, performance details, history list, and settings cards. Doing so also blocked Mica across those areas, conflicting with the goal of preserving backdrop depth, so the proposal was not adopted. Precompositing against the backdrop color leaves backgrounds unchanged and keeps the material depth.

## ClearType on Mica windows

Text in Mica windows keeps its backgrounds and uses RGB subpixel anti-aliasing directly per system settings. The environment variable `ARGUS_GPUI_DISABLE_MICA_CLEARTYPE` makes text fall back to grayscale for comparison.

Subpixel anti-aliasing lets each color channel at a stroke edge show a different share of the background, whereas each pixel of a translucent window has only one alpha, so the compositor can only let all three channels show the same share of Mica. The renderer therefore precomposites edges against Mica's base color: a pixel's alpha takes the largest of the three channel coverages, and the extra background that this alpha blocks is filled with the theme's window background color (`#f3f3f3` light, `#202020` dark). When Mica's color equals that background color, the result matches ClearType in an opaque window; otherwise the deviation appears only at stroke edges and equals "difference between Mica and the background color × difference between that channel's coverage and the largest coverage".

- Mica in an inactive window is the theme background color, so text matches opaque windows pixel for pixel (within 2 levels, from rounding on translucent cards). This holds on the Processes page, the Settings page, the History page's pickers and menus, the Run new task dialog, and the release notes screenshots, covering both light and dark themes; on the Performance page, differences above 2 levels appear only on moving charts.
- Mica in an active window carries the wallpaper's tint. When the tint differs from the background color by at most 7 levels, the deviation at text edges stays within that value. In one reddish dark-theme background, `(52, 34, 40)`, about 8% of text pixels had a red channel below the background, by at most 10 levels, all on bright color-fringe pixels and not noticeable at normal viewing.
- Where text already sits on an opaque background (menus, popups, chart backgrounds), no prediction is involved and the result matches opaque windows; on translucent cards, only the part that shows through is predicted from the background color.
- Text above charts still uses grayscale; see [Static foreground](charts.md#static-foreground).

The renderer draws each batch of subpixel glyphs two extra times: it first adds the background showing through within the 16-pixel grid cells the glyphs occupy, blends the glyphs per channel, and then subtracts it. Grid cells do not overlap, so overlapping glyphs are converted only once; pixels not touched by glyphs cancel out with no rounding error. The implementation is in `vendor/gpui_renderer_d3d11/src/subpixel_backdrop.rs`.

Compared with grayscale text in a release build at 100 Hz with mock data (5 pairs while scrolling, 3 pairs during regular refresh, with other load on the system during measurement): when scrolling the process list, CPU cycles per frame moved in different directions across pairs with no consistent increase or decrease; on the Performance page during regular refresh, each frame cost 2%–8% more, about 0.05–0.17 million cycles. The subpixel glyph atlas uses 4 bytes per texel, adding about 5 MiB of private memory and about 4 MiB of VRAM. Strongly tinted wallpapers in the light theme, and the compositor's blending under HDR and wide-color-gamut displays, have not been measured.

## Visual verification

Theme, DPI, and resize changes are verified with target-window capture; see [Performance measurement](../development/performance.md). Observation conditions for overlay shadow halos and dialog scrim flashes are noted in [Overlays and shadows](#overlays-and-shadows) and [Dialog backdrop](#dialog-backdrop).
