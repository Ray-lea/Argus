# Architecture

This page outlines Argus's layers, directory responsibilities, and data flow.

Argus is a native Windows (x64 and ARM64) application. `argus-core` reads system data, `argus-app` schedules sampling and manages settings, and `src-gpui` renders the interface inside the desktop process with GPUI Kit. For GPUI platform boundaries, see [GPUI Development](../development/gpui.md).

## Directories and Responsibilities

Each directory has the following responsibilities:

| Directory | Responsibility |
| --- | --- |
| `crates/argus-core` | Domain models, native Windows data collection, history recording, and system actions |
| `crates/argus-service` | Optional privileged service, fixed sensor modules, and Task Manager helper executables |
| `crates/argus-app` | Use-case orchestration, port boundaries, sampling scheduling, settings, UI preferences, task launching, and installer helpers |
| `crates/argus-view-logic` | Pure UI logic independent of GPUI, OS interfaces, and `argus-app` |
| `crates/argus-update-signature` | ML-DSA-65 post-quantum signatures for updates: client verification and signing tool generation |
| `src-gpui` | GPUI views, window lifecycle, system tray, shortcuts, platform adapters, and updates |
| `resources` | Application metadata, icons, themes, animation parameters, and hardware metric definitions |
| `tools` | Standalone window-capture probe and release signing tools |

`crates/argus-view-logic` contains process rows and grouping, process columns, visibility filters, UI preferences, regional formatting, history series bucketing, disk health sheet layout, monitor projections, and taskbar monitor layout. The `argus-core` domain layer, `argus-view-logic`, and `argus-app` form a cross-platform clean dependency closure verified by compilation checks against the `aarch64-apple-darwin` target.

## Data Flow

The sampling thread chooses its interval based on foreground, minimized, or tray state and produces an immutable `Arc<Snapshot>` passed directly to the UI layer. The view model organizes process groups and trees with zero-copy indices rather than serializing JSON or cloning process rows on every tick, while preserving the current sort order and row selection; connection lists and full rows for automatic column width measurement are prepared on background threads. Charts use sample timestamps, and animations render on the display cadence.

## System Operations and Permissions

File-lock queries and process actions are dispatched by the host to worker threads. Process actions verify both PID and creation time before modifying a process. Sensor readings that require kernel privileges are obtained through the privileged service and fixed PawnIO modules, with missing values marked as unknown.
