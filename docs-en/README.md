# Argus documentation

This page is the index of all Argus documentation. New users can start with [Quick start](start/quick-start.md); see the [User guide](guide/README.md) for everyday use and the [Development guide](development/README.md) for contributing.

For the project overview and download links, see the [English README](../readme/README.en.md) (switch to other languages at the top); for the Chinese source documentation, see [简体中文文档](../docs/README.md).

## Getting started

- [Quick start](start/quick-start.md): installation, first launch, and basic use of the Processes, Performance, and History pages
- [What is Argus](start/README.md): goals, main features, how it works, and license
- [Installation and updates](start/install.md): system requirements, editions, installing, updating, uninstalling, and data locations
- [Comparison with Windows Task Manager](start/comparison.md): shared features, differences, and when to use each

## User guide

- [Interface and navigation](guide/README.md): window layout, page overview, cross-page actions, keyboard shortcuts, and permissions
- [Processes](guide/processes.md): views, grouping, columns, details, and process actions
- [Performance](guide/performance.md): per-device charts and readings, plus memory, disk, and GPU details
- [Services and startup](guide/services.md): managing services and startup apps, column widths, and deletion
- [Connections](guide/connections.md): TCP and UDP endpoints, closing connections, and grouping by app
- [History](guide/history.md): recorded data, chart controls, storage location, and watching processes
- [Background mode, tray, and shortcuts](guide/resident-mode.md): system tray, hover card, desktop monitor, and taskbar monitor
- [Community language plugins](guide/community-language-plugins.md) — find, try, update and share translations
- [Settings](guide/settings.md): layout, search, general behavior, and importing or exporting settings
  - [Language and appearance](guide/settings/appearance.md): display language, regional format, theme, navigation bar, UI scaling, and Processes page display
  - [Language plugins](guide/settings/language-plugins.md) — adding third-party translations, limits and recovery
  - [Startup and background](guide/settings/startup.md): launch at sign-in, default page, system tray, and Components entry
  - [Keyboard shortcuts](guide/settings/shortcuts.md): changing and disabling global shortcuts, key combination rules, and conflict notices
  - [Permissions](guide/settings/permissions.md): running as administrator, program folder permissions, and the privileged service
  - [Kernel sensors](guide/settings/kernel-sensors.md): setting up and upgrading the PawnIO driver, troubleshooting, readings, and turning off
  - [Replace Task Manager](guide/settings/task-manager.md): enabling and restoring, antivirus interference, updates, and uninstalling
  - [Animations](guide/settings/animation.md): window transitions, interface and chart animations, hardware acceleration, and rendering GPU
  - [Data and history](guide/settings/data.md): refresh rate, units, and history contents, limits, and storage location
  - [AI access](guide/settings/ai-access.md): read-only queries from AI clients via MCP, client configuration, available data, and exclusions
  - [Rules](guide/settings/rules.md) — apply priorities, efficiency mode and CPU core assignments when programs start
  - [Updates](guide/settings/updates.md): checking and installing updates, release notifications, star reminder, and upgrading from older versions
- [Common errors](guide/troubleshooting.md): errors and fixes for folder permissions, the privileged service, and running as administrator, plus recording and startup problems caused by NVIDIA driver profiles
- [Metric definitions](guide/metrics.md): how memory, GPU, disk counters, and power usage are measured
- [Hardware data sources and limits](guide/hardware-data.md) — sensor sources, calculations and OS compatibility
- [Hardware support](guide/hardware-support.md) — missing readings and the contents of a hardware report
  - [Supported hardware](guide/hardware-support/supported.md) — processors, motherboard chips, memory controllers, drives, USB enclosures and graphics cards

## Development guide

- [Environment and commands](development/README.md): prerequisites, common commands, dev builds, verifying collection data, and analyzing crash dumps
- [Build and cache](development/build.md): toolchain, build scripts, quick builds, and build caching
- [Remote builds and tests](development/remote-build.md) — run Clippy, tests and builds on another Windows machine on the local network
- [GPUI development](development/gpui.md): code structure and platform boundaries
  - [UI verification](development/gpui/verification.md): launch flags, mock snapshots, smoke checks, and step-based screenshots, recordings, and comparisons
  - [Test controls](development/gpui/test-controls.md): roles and values of test controls, and layout check fields
  - [Probe commands and related tests](development/gpui/probe.md): window probe commands, UI platform tests, and utilities
  - [Vendored GPUI patches and upgrades](development/gpui/vendor.md): patch organization and scripts, fresh clones and switching machines, and upstream upgrades
- [Performance measurement](development/performance.md): measurement conditions, window probe, and build comparisons
  - [Interaction latency comparison](development/performance/vm.md): comparing interaction latency between Argus and Windows Task Manager in a lab VM or on a physical machine
  - [Resource and stress testing](development/performance/stress.md): accelerated-clock resource tests, fault injection, and resource stress
  - [Frame trace and resource counters](development/performance/frame-trace.md): output format, frame trace, and diagnostic event fields
  - [UI comparison scenarios](development/performance/scenarios.md): `ui-smoke.mjs` options and drawing path comparisons
- [Environment variables](development/environment.md): `ARGUS_*` variables for rendering diagnostics, window probe, test instances, and builds
- [Internationalization](development/i18n.md): locale files, usage, checks, adding languages, and glossary
- [Adding hardware support](development/hardware-support.md) — use reports, add sensors and storage devices, and compare upstream layouts
- [Writing a language plugin](development/plugins.md) — file format, translation rules and validation
- [Commits and releases](development/release.md): CI, commit conventions, versioning, release steps, and update channels
- [Website and release mirror](development/website.md): site build, release mirror, deployment, and distribution manifest
- [Windows code signing](development/signing.md): Authenticode configuration, runtime copies and release verification
- [Dependencies and security maintenance](development/security.md): toolchain and dependencies, security boundaries, and migrating unmaintained dependencies
- [Documentation style guide](development/docs-style.md): document categories, structure, writing style, formatting, and linting

## Architecture

- [Overview](architecture/README.md): directory layout and responsibilities, data flow, system operations, and permissions
- [Tech stack](architecture/tech-stack.md): languages, frameworks, dependencies, and platform APIs per layer
- [Collection layer argus-core](architecture/core.md): module index, diagnostics and localization, and example programs
  - [Process and system collection](architecture/core/process.md): process snapshots and extra counters, CPU and memory, names, icons, grouping, and per-process resources
  - [System operations](architecture/core/operations.md): process actions, services, startup apps, logon sessions, and file locks
  - [History and process watching](architecture/core/history.md): history file format, writing, maintenance, queries, and process watching
  - [Hardware collection](architecture/core/hardware.md): collection methods and query limits for CPU, sensors, disks, GPUs, and NPUs
  - [Disk details interface](architecture/core/disk-details.md): call flow, returned fields, NVMe and ATA queries, and health determination
- [Native host](architecture/host.md): startup, sampling scheduler, windows, system tray, and monitors
- [Native UI](architecture/frontend.md): data and preferences, tables, region painting, dialogs, and accessibility
- [Privileged service](architecture/privileged-service.md): installation, authorization boundaries, IPC, and verification
  - [Reading kernel sensors](architecture/privileged-service/sensors.md) — PawnIO modules, memory and motherboard sensors, SMU tables and probing safeguards
  - [Preparing the PawnIO driver](architecture/privileged-service/pawnio.md) — package verification, installation, repair and migration
- [Administrator startup](architecture/administrator-startup.md): launch channels, privilege switching, and maintenance
- [Task Manager replacement](architecture/task-manager.md): launch path, enabling and restoring, updates, and uninstalling

## Design

- [Design principles](design/README.md): UI and interaction principles
- [Charts and timelines](design/charts.md): sampling and display, texture cache, compositing, partial redraw, and history charts
- [Window appearance](design/window.md): materials, title bar, window sizing, frame clock, and overlays
- [Global shortcuts](design/hotkey.md): recording, registration, and observed `RegisterHotKey` behavior

## Other

- [Roadmap](roadmap.md): planned features and maintenance
- [Features outside the roadmap](not-planned.md) — decisions, reasons and alternatives
- [Known issues](known-issues.md): limitations in the current release
