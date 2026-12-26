# GPUI Development

This page describes the code structure and platform boundaries of the native GPUI interface, and summarizes UI verification tools and vendored GPUI patches; verification scripts, test controls, probe commands, and upgrade steps are documented in the subpages.

## Code Structure

`start.bat` launches the GPUI development instance via `scripts/desktop.mjs`, and `start.bat build` builds the release binary via `scripts/build.mjs`.

UI code lives in [`src-gpui/src/frontend`](../../src-gpui/src/frontend). Application metadata, palettes, fonts, animation parameters, and shortcut tables live in [`resources`](../../resources).

Sampling, storage, and system operations run in background Rust modules. The UI updates readings on snapshot timestamps while animation frames translate existing chart textures.

When adding a new chart, preserve sampling timestamps, missing-data breaks, and window visibility checks; see [Charts and Timelines](../design/charts.md).

### Icons

UI icons come from the [Lucide](https://lucide.dev/) catalog bundled with the component library. The `product_icons!` table in `frontend/assets.rs` lists each UI icon name and its corresponding Lucide icon; only icons in this table are embedded in the binary.

On load, icon stroke width is adjusted to 1.25 px at 16 px; icons whose names end with `FilledIcon` also fill their outlines.

To add an icon, add an entry to the table and draw it by name with `theme::icon` or `theme::glyph`.

### Icon Motion

Icons on controls are drawn with `moving_icon` alongside an `icon_probe` inside the control, which must be `relative`. On pointer hover, the icon plays a one-shot motion defined by `Motion::of` in `frontend/icon_motion.rs`; when a control switches to another icon, the new icon pops in.

Icons are single rasters, so motions apply only whole-icon rotation, translation, and scaling, returning to the untransformed rest state without looping. Disabling **Interface animations** turns off icon motion.

`btn`, `tool_button`, segmented controls, page navigation, and settings groups already use icon motion. In test instances, `icon_probe` registers an anchor by control name that can be triggered with `hoverAnchor`.

### Process Columns

Process columns are defined in `columns.rs` in `argus-view-logic` and referenced by the UI through `frontend/columns.rs`. The header column menu and the **Choose columns** dialog live in `frontend/columns/dialog.rs`.

`processColumns` persists column selection, order, and widths; the Name column is fixed. For table rendering, scrolling, and text layout, see [Native UI](../architecture/frontend.md).

## Platform Boundaries

The Windows platform layer handles HWNDs, window visibility, and system events; the host manages the system tray, global shortcuts, single-instance coordination, installation, and task launching.

The current build target is Windows (x64 and ARM64). Plans for collection and system integration on other platforms are tracked in the [Roadmap](../roadmap.md).

### Touch Input

Windows touchscreen `WM_POINTER` messages are translated into GPUI `TouchEvent`s, with coordinates scaled by window DPI and UI scale, and each contact assigned a distinct ID.

GPUI handles tap, double-tap, swipe, inertia, and long-press; on Windows, long-presses not claimed by text selection or tooltips enter the context-menu path. Losing pointer capture, system cancellation, hiding the window, or losing focus cancels active contacts.

Touch text input in the foreground window requests the system touch keyboard via `InputPane`.

### Hit Testing and Remote Pointers

The window distinguishes the title bar from the client area using coordinates in `WM_NCHITTEST`, allowing touch points to operate independently of the system mouse cursor.

For remotely forwarded pointer messages, the Windows platform layer queries the device type and input source first. When both are missing, a pointer-down message carrying primary, in-contact, and left-button flags can start a gesture, and subsequent messages are tracked by the same pointer ID. The `touch_input` test exercises this path in a hidden window at 150% UI scale.

## UI Verification

UI changes are verified against isolated test instances: the window probe in `tools/window-probe` launches a hidden, non-activated test instance with a separate identifier and captures only the target window. For launch flags, smoke checks, screenshots, and recordings, see [UI Verification](gpui/verification.md); for controls sent in step files, see [Test Controls](gpui/test-controls.md); for probe commands and platform-path tests, see [Probe Commands and Related Tests](gpui/probe.md).

## Vendored GPUI Patches and Upgrades

`vendor/gpui`, `vendor/gpui_platform_windows`, and `vendor/gpui_renderer_d3d11` are snapshots of the crates.io packages of the same names with local patches applied. For patch script usage, setting up the upstream branch in a fresh clone, and upgrading upstream, see [Vendored GPUI Patches and Upgrades](gpui/vendor.md).
