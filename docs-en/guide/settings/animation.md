# Animations

This page describes the settings in the **Animations** section on the Settings page: defaults and effects of window transitions, interface animations, chart animations, hardware acceleration, and rendering GPU.

This section contains the following settings:

| Setting | Default | Effect |
| --- | --- | --- |
| Window transitions | Follows Windows **Animation effects** | Fade when showing, hiding, minimizing, or restoring the window |
| Interface animations | Follows Windows **Animation effects** | Page and dialog transitions, sliding selection marker, dot-matrix animations, and icon motion |
| Chart animations | Smooth; Off when Windows Animation effects are off | Chart animation preset: Smooth, Balanced, Power saving, or Off |
| Hardware acceleration | On | Draws the interface on the GPU; when off, falls back to CPU rendering |
| Rendering GPU | Automatic | Chooses which GPU draws the interface when hardware acceleration is on |

The three animation settings are independent, take effect immediately, and save automatically. **Hardware acceleration** and **Rendering GPU** do not alter the animation settings.

## Window transitions and interface animations

When **Window transitions** is turned off, Windows or third-party window managers handle window transitions; maximizing and restoring from maximized always use Windows' own window animation. If you use a third-party window animation tool, turn off this setting alone while keeping interface and chart animations enabled.

**Interface animations** also controls expanding and collapsing dependent settings alongside their toggles, as well as micro-motions on toolbar and button icons.

## Chart animations

**Chart animations** offers four presets—Smooth, Balanced, Power saving, and Off—and also governs scale-ceiling transitions on charts. For differences and overhead across presets, see [Chart animations](../../design/charts.md).

## Hardware acceleration

When **Hardware acceleration** is on, the GPU draws the interface; when off, Windows' WARP software renderer draws the interface on the CPU, including the tray hover card and quick panel. Switching takes effect immediately without restarting. Computers without an available GPU always render on the CPU.

Turn off hardware acceleration (and lower **Chart animations** if needed) if full GPU load causes UI stutter or you want to reduce GPU usage during gaming, rendering, or training workloads. During software rendering, Windows still composites the window to the screen, so small amounts of system GPU activity may remain. In both modes, main-window rendering stops while minimized or hidden in the tray, while active Desktop and Taskbar monitors continue updating.

When the graphics driver enables NVIDIA Smooth Motion for Argus, Argus first tests the selected GPU in an isolated child process: if the test passes, that GPU renders with a solid window background; if the test fails, times out, or the previous startup was interrupted abnormally during rendering, Argus temporarily falls back to another GPU or CPU rendering for that session without altering saved settings.

## Rendering GPU

On multi-GPU computers, **Rendering GPU** selects which GPU draws the interface, taking effect immediately. Available GPUs are re-enumerated whenever you enter Settings or expand the dropdown:

- **Automatic**: Follows Windows' adapter order and system graphics settings.
- **Specific GPU**: Pins rendering to the chosen GPU regardless of adapter order changes after sleep/wake or connecting and disconnecting external displays.

On hybrid-graphics laptops, picking the integrated GPU keeps interface rendering off the discrete GPU; if the selected GPU is disconnected or unavailable, the list labels it "(unavailable)" and automatically falls back to another available GPU. While **Hardware acceleration** is off, this setting collapses while preserving the chosen GPU so it resumes once hardware acceleration turns back on.
