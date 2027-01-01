# What is Argus

Argus is an open-source Windows task manager for viewing and managing processes, performance, services, startup apps, and network connections, while recording resource usage history. This page covers its goals, main features, architecture overview, and license.

## Goals

Argus is designed to be fast, modern, and information-rich: most page switches and sorts take a fraction of the time Windows Task Manager requires (see [Responsiveness](comparison.md#responsiveness)). It covers everyday Task Manager features and adds usage history, hardware sensors, disk health, network connections, and file lock detection, making it suitable for both daily monitoring and troubleshooting freezes, overheating, and resource leaks.

Argus uses Mica, follows the Windows accent color and light or dark theme, and animates charts at the display refresh rate. The 15 built-in languages are Simplified Chinese, Traditional Chinese, English, Spanish, German, Japanese, Korean, French, Russian, Turkish, Brazilian Portuguese, Italian, Ukrainian, Arabic, and Hebrew. Add other translations with [language plugins](../guide/settings/language-plugins.md).

## Main features

The table below lists Argus's main features and where to learn more:

| Feature | Description | Details |
| --- | --- | --- |
| Processes | View by apps, process tree, flat list, or distribution with search, sorting, and ending process trees; marks 32-bit, not-responding, and signature-problem programs beside their names | [Processes](../guide/processes.md) |
| Performance | Per-core CPU usage, clock speed, temperature, and power, plus memory, disk, network, and GPU | [Performance](../guide/performance.md) |
| History | Pick a time range and click any point on the chart to inspect the busiest processes at that moment | [History](../guide/history.md) |
| Services and startup | Start, stop, and delete services, change startup types; enable, disable, or delete startup apps | [Services and startup](../guide/services.md) |
| Connections | Look up connections and owning processes by port, and close connections directly | [Connections](../guide/connections.md) |
| File locks | Drag a file or folder into the window to list every process holding it open | [File locks](../guide/README.md#file-locks) |
| Process tuning | Set priority, enable efficiency mode, or add rules applied automatically on every launch | [Processes](../guide/processes.md) |
| Tray and monitors | Show CPU, memory, or another metric in the tray icon and keep readings visible on the desktop or taskbar | [Background mode, tray, and shortcuts](../guide/resident-mode.md) |
| Replace Task Manager | Replace Windows Task Manager so Ctrl+Shift+Esc opens Argus | [Replace Task Manager](../guide/settings/task-manager.md) |
| In-app updates | Stable and Beta channels, background downloads, and built-in release notes | [Installation and updates](install.md) |

## How it works

Argus is written in Rust and collects data directly through Windows NT native APIs and Win32 APIs; apart from reading processor thermal-zone temperature through exact object paths in the privileged service on ARM64, it does not use WMI. The interface is rendered with native components built on GPUI Kit.

Argus can view all processes with standard user permissions. Operations that require administrator permissions can be performed in two ways:

- **Privileged service**: An optional Windows service that carries out administrator-level operations while Argus runs with standard permissions.
- **Run as administrator**: Starts Argus itself elevated as administrator.

Both options can be enabled during the welcome guide on first launch or in **Settings → Permissions**. See [Permissions](../guide/settings/permissions.md) for the scope of each mode.

Reading internal CPU sensors (such as per-core temperatures and voltages) requires enabling **Kernel sensors**: on x64 it relies on the privileged service and the signed PawnIO driver, while on ARM64 the privileged service reads whitelisted Qualcomm ACPI thermal zones without installing PawnIO. See [Hardware data sources and limits](../guide/hardware-data.md) for data sources and limitations.

Settings are stored in `%APPDATA%\dev.argus.taskmanager`, and history records and diagnostic logs are stored in `%LOCALAPPDATA%\dev.argus.taskmanager`. See the [Privacy Policy](../../PRIVACY.md) for when Argus connects to the network and how data is handled.

## License and name

Argus is released under the [GNU Affero General Public License v3.0 or later](../../LICENSE) (AGPL-3.0-or-later), with source code hosted on [GitHub](https://github.com/Ray-lea/Argus). Its name comes from Argus Panoptes, the hundred-eyed giant of Greek mythology.
