# Design principles

This page outlines Argus's UI design principles, covering information layout, colors, units, list interaction, window and typography, motion, and keyboard navigation.

The interface follows these principles:

- **Overview and details**: the overview band displays system-wide load in large numerals. Process tables use tabular figures and sort by displayed precision. The **Performance** page allocates space for live readings and key specifications first, then uses the remaining space for charts. CPU details present temperature, power, and sensors separately.
- **Colors**: cyan for CPU, periwinkle blue for E-cores, green for LP E-cores (purple shades are nearly indistinguishable from E-core blue under red-green color vision deficiency), purple for memory, amber for disks, green for network, rose for GPUs, and yellow-green for battery. Selection and focus use the system accent color, and destructive actions use coral red.
- **Units**: capacities and byte rates default to base 1024 using KB and MB labels; the **Byte units** setting can switch to IEC symbols (KiB, MiB) or base 1000. Bit rates always use base 1000. Disk and I/O use bytes per second, network uses the unit configured in **Network speed unit**, and the network performance page displays both units.
- **List interaction**: hovering over the process list or opening a menu or confirmation dialog holds row positions while values continue updating. Once sorting resumes, rows sort by the active column and direction.
- **Window and typography**: Windows 11 uses Mica and the system accent color, and the title bar supports system Snap Layouts. The UI uses Segoe UI Variable and Microsoft YaHei UI.
- **Motion**: when switching pages, opening dialogs, or reflowing chart grids, elements transition from their current positions to their targets. When a feature toggle collapses or expands its dependent settings, the card height follows the Fluent motion curve while its contents fade and slide, and neighboring cards close in smoothly without abrupt jumps. Live charts scroll by sample time and reuse cached textures. Rendering changes are checked for overhead according to [Performance measurement](../development/performance.md).
- **Keyboard**: Ctrl+1–9 switch pages, Ctrl+Tab and Ctrl+Shift+Tab cycle to the next or previous page, arrow keys select or expand items, Enter opens details, and Ctrl+F searches. For additional shortcuts, see [Keyboard controls](../guide/README.md#keyboard-controls).
