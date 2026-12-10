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

For the same operations, Argus responds significantly faster than Windows Task Manager. The table below shows median latency from mouse click to the target view appearing on the same machine:

| Operation | Argus | Windows Task Manager |
| --- | --- | --- |
| Processes → CPU performance | 139 ms | 567 ms |
| CPU performance → Processes | 92 ms | 1405 ms |
| Services → Processes | 232 ms | 1475 ms |
| Processes → Services | 231 ms | 269 ms |
| Sort by PID | 41 ms | 458 ms |
| Select another row | 37 ms | 45 ms |

Switching between Processes and CPU performance, returning from Services to Processes, and sorting take only 1/15 to 1/4 the time of Windows Task Manager. Switching from Processes to Services and selecting another row are similar between the two.

Measurements were taken on a physical machine (Intel Core i5-13500HX, Windows 11 26H2, 960×620 client area), comparing an Argus 0.3.4 GPUI dev build against Windows Task Manager 10.0.26100.9549, both running as administrator. Each operation was measured alternately 12–16 times, timed from mouse click until the target view first appeared in the window. See [homepage benchmark data notes](../../website/src/data/README.md) for methodology and raw data.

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
| Display language | 9 languages, selectable independently of Windows display language | Follows Windows display language |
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
