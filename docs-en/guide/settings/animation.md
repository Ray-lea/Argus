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

**Window transitions** controls the fade animation when showing, hiding, minimizing, or restoring the Argus window. Maximizing and restoring from maximized always use Windows' own window animation. When turned off, Windows or third-party window managers handle window transitions.

If you use another tool to manage window animations, turn off **Window transitions** while keeping interface and chart animations enabled.

**Interface animations** controls page and dialog transitions, the sliding selection marker, dot-matrix animations on the About page and welcome guide, and icon motion:

- Hovering over a button, navigation item, or settings section plays a brief icon motion, such as a turning gear or moving download arrow.
- When a button switches icons, such as pause and resume, the new icon springs in.

## Chart animations

**Chart animations** offers four presets: Smooth, Balanced, Power saving, and Off. Scale-ceiling transitions and ceiling label fades also follow this setting, switching immediately when turned off. For differences and overhead across presets, see [Chart animations](../../design/charts.md).

## Hardware acceleration

When **Hardware acceleration** is on, the GPU draws the interface. Turning it off switches drawing to the CPU (using Windows' built-in WARP software renderer) so Argus no longer uses the GPU; CPU usage increases accordingly, and lowering **Chart animations** can help offset it. Switching takes effect immediately without restarting.

Turning off hardware acceleration is useful in the following cases:

- The Argus interface stutters when the GPU is under full load.
- You want to avoid Argus using the GPU during gaming, rendering, or training workloads.

When the window is minimized or hidden in the tray, interface drawing stops and neither rendering path incurs drawing overhead; **Hardware acceleration** affects only the cost while the window is visible.

When off, Windows still composites the window to the screen and handles chart scrolling, so the CPU mainly redraws charts on each sample. The tray hover card and quick panel are also drawn by the CPU.

Computers without an available GPU always render on the CPU, and this switch has no effect.

## Rendering GPU

On computers with multiple GPUs (such as hybrid-graphics laptops or multi-GPU desktops), **Rendering GPU** selects which GPU draws the interface. Switching takes effect immediately without restarting.

Argus re-enumerates currently available GPUs when you open the Settings page or expand the GPU dropdown, so GPUs connected while Argus is running can be selected right away.

The options behave as follows:

- **Automatic**: Follows Windows' adapter order and system graphics settings.
- **Specific GPU**: Pins interface rendering to the chosen GPU regardless of adapter order changes after sleep/wake or connecting and disconnecting external displays.

On hybrid-graphics laptops, picking the integrated GPU keeps interface rendering off the discrete GPU; picking the discrete GPU keeps rendering pinned when driving a display wired directly to the discrete GPU. If the selected GPU is disconnected or unavailable, the list shows "(unavailable)" and Argus automatically falls back to another available GPU. While **Hardware acceleration** is off, this setting does not take effect, but the selected GPU is kept and resumes once hardware acceleration is turned back on.
