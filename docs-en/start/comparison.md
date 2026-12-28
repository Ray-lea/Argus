# Comparison with Windows Task Manager

This page compares Argus with the built-in Windows Task Manager, covering shared features, responsiveness, functional differences, and when each tool is the better fit.

## Shared features

Both tools provide the core capabilities needed for everyday process management and performance monitoring:

- View per-app resource usage and end individual processes or process trees.
- Monitor real-time charts for CPU, memory, disk, network, and GPU.
- Start and stop services; enable and disable apps that run at sign-in.
- Set process priority, turn on efficiency mode, and create memory dump files.
- Run new tasks and restart Windows Explorer.

Equivalent actions in Argus behave consistently with Windows Task Manager. For example, efficiency mode likewise schedules processes onto efficiency cores and lowers priority, and startup app toggles share the same underlying state as Windows Task Manager.

## Responsiveness

For the same operations, Argus responds significantly faster than Windows Task Manager. The table below shows the median time from the mouse click (for a cold start, from launching the program) until the window shows the complete target view, measured on an idle PC and on a busy PC:

| Operation | Idle PC: Argus | Idle PC: Task Manager | Busy PC: Argus | Busy PC: Task Manager |
| --- | --- | --- | --- | --- |
| Processes → CPU performance | 30 ms | 204 ms | 70 ms | 604 ms |
| CPU performance → Processes | 33 ms | 236 ms | 88 ms | 441 ms |
| Services → Processes | 28 ms | 159 ms | 86 ms | 293 ms |
| Processes → Services | 29 ms | 127 ms | 78 ms | 302 ms |
| Sort by PID | 52 ms | 871 ms | 73 ms | 2550 ms |
| Select another row | 28 ms | 251 ms | 71 ms | 4858 ms |
| Cold start | 739 ms | 2970 ms | 1015 ms | 6215 ms |
| Start again while running | 192 ms | 616 ms | 339 ms | 1332 ms |
| Restore from minimized | 177 ms | 253 ms | 117 ms | 1246 ms |

Switching pages, sorting and selecting another row take Argus no more than 90 ms on either PC; on the idle PC Windows Task Manager needs 127–871 ms, 4 to 17 times as long. On the busy PC, sorting and selecting another row in Windows Task Manager take 2.5–4.9 seconds while Argus stays under 100 ms. Cold starts are 4 to 6 times faster; restoring from minimized on the idle PC is close between the two.

The idle PC is an AMD Ryzen 9 9950X desktop (3840×2160, 150% scaling, 165 Hz) with about 12% CPU in use during the runs; the busy PC is an Intel Core i5-13500HX laptop (3200×1800, 125% scaling, 100 Hz) that kept running its usual programs, with about 76% CPU in use.

Both run Windows 11 26H2, the same Argus release build (0.8.0+1736) and their own Windows Task Manager, both programs as administrator, with a 1240×800 DIP client area and the CPU performance page showing overall utilization. Page switches, launches and restores were measured 6 times each, sorting and row selection 12 times each. See [homepage benchmark data notes](../../website/src/data/README.md) for methodology and raw data.

## Feature comparison

The table below highlights differences in information and actions between the two tools:

| Feature | Argus | Windows Task Manager |
| --- | --- | --- |
| Resource usage history | Keeps 30 days by default; inspect busiest processes at any past moment | Performance charts show only the last 60 seconds |
| CPU temperature and power | Displayed; temperature requires kernel sensors, and so does power on some processors | Does not display CPU temperature |
| Disk health | Shows health status, remaining life, and SMART attributes | Not available |
| Network connections | Lists TCP and UDP endpoints with owning processes; can close IPv4 TCP connections | Not available (viewable in Resource Monitor) |
| File locks | Drag in a file or folder to list processes holding it open | Not available (searchable via Associated Handles in Resource Monitor) |
| Services | Start, stop, restart, change startup type, and delete services | Start, stop, and restart |
| Startup apps | Enable, disable, delete, and highlight broken entries | Enable and disable |
| Resource leaks | Highlights programs that may be leaking handles or leaving stray processes | Not available |
| Persistent monitors | Tray icon, hover card, desktop monitor, and taskbar monitor | No desktop or taskbar monitor |
| Automatic rules | Automatically applies priority and other settings each time a program starts | Not available |
| Display language | 15 built-in languages independent of Windows, plus [language plugins](../guide/settings/language-plugins.md) | Follows Windows display language |
| Availability | Download installed or portable version | Included with Windows |

See the [User guide](../guide/README.md) for how each feature works and [Hardware data sources and limits](../guide/hardware-data.md) for data sources and limitations.

## When to use each

Windows Task Manager comes built into Windows with no download required, making it convenient for quick one-off process checks or terminations on any PC.

Argus is a better fit when you need to:

- Switch pages and sort frequently with faster response times.
- Look back at which program consumed resources at a specific moment in the past.
- Monitor CPU temperature, power draw, or disk health.
- Change service startup types or delete services and startup entries.
- Diagnose network connections, file locks, or resource leaks.
- Keep live readings visible on the desktop or taskbar.

## Replacing Windows Task Manager

Argus can replace Windows Task Manager: once enabled, pressing Ctrl+Shift+Esc or choosing Task Manager from the taskbar menu opens Argus instead. Replacement requires the privileged service; see [Replace Task Manager](../guide/settings/task-manager.md) for how to enable and restore it.

You can still open Windows Task Manager on demand while replacement is active, and restore it at any time. See [Task Manager replacement](../architecture/task-manager.md) for how replacement works and how uninstalling handles it.
