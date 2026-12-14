# Tech Stack

This page lists the languages, frameworks, platform interfaces, and tools used in each layer of Argus. For directory responsibilities, see [Architecture](README.md).

| Layer | Technologies |
| --- | --- |
| [Desktop UI](#desktop-ui) | Rust, GPUI Kit, `argus-view-logic`, Direct3D 11, DirectComposition, DirectWrite, WARP |
| [Process Table and Real-Time Charts](#process-table-and-real-time-charts) | `DataTable`, `TimePlot`, tiny-skia |
| [Collection and System Operations](#collection-and-system-operations) | `argus-core`, `argus-app`, `argus-service`, NT and Win32 APIs |
| [Local Storage](#local-storage) | `settings.json`, `preferences.json`, daily history files |
| [In-App Updates](#in-app-updates) | reqwest, system TLS, Minisign |
| [Build and Release](#build-and-release) | Rust stable MSVC toolchain, NSIS, Node.js, pnpm |

For Rust dependency versions, see [Cargo.lock](../../Cargo.lock); for script dependencies, see [pnpm-lock.yaml](../../pnpm-lock.yaml). For build commands, see the [Development Guide](../development/README.md).

## Desktop UI

The desktop UI is built with Rust and GPUI Kit, with framework- and OS-independent view logic extracted into `argus-view-logic`. The Windows platform layer uses Direct3D 11 and DirectComposition for rendering and compositing, and DirectWrite for text. When **Hardware acceleration** is turned off, the same rendering pipeline runs on the CPU via WARP.

## Process Table and Real-Time Charts

`DataTable` provides the header and column framework, while Argus virtualizes and paints visible rows itself. `TimePlot` implements GPUI's `Plot` trait; curves are rasterized with tiny-skia and cached textures are translated during scrolling.

## Collection and System Operations

`argus-core` reads system state through NT and Win32 APIs; see [Collection Layer argus-core](core.md). `argus-app` orchestrates application use cases, schedules sampling, and evaluates rules, while the optional `argus-service` executes authorized operations; see [Privileged Service](privileged-service.md).

## Local Storage

`settings.json` stores application settings, `preferences.json` stores UI preferences and window placement, and history records are written daily to the local data directory.

## In-App Updates

reqwest downloads manifests and packages using the system TLS stack. The client verifies Minisign signatures and their bound version numbers against the embedded public key, as well as ML-DSA-65 post-quantum signatures. For the rollout stages of post-quantum signatures, see [Post-Quantum Signatures](../development/release.md#post-quantum-signatures).

## Build and Release

The Rust stable MSVC toolchain builds Windows x64 and ARM64 binaries, and NSIS generates the installer; `argus-core`, `argus-view-logic`, and `argus-app` also pass compilation checks on the `aarch64-apple-darwin` target. Node.js and pnpm run development, verification, website build, and release scripts.
