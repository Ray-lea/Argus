# Tech Stack

This page lists the languages, frameworks, platform interfaces, and tools used in each layer of Argus. For directory responsibilities, see [Architecture](README.md).

| Layer | Technologies | Notes |
| --- | --- | --- |
| Desktop UI | Rust, GPUI Kit, `argus-view-logic`, D3D11, DirectComposition, DirectWrite, WARP | Pure UI logic lives in `argus-view-logic`; D3D11/DirectComposition composites the window, and turning off **Hardware acceleration** renders via WARP |
| Process table and real-time charts | `DataTable`, `TimePlot`, tiny-skia | `DataTable` provides the header and column framework while Argus virtualizes and paints visible rows; `TimePlot` rasterizes curves with tiny-skia and translates cached textures while scrolling |
| Collection and system operations | `argus-core`, `argus-app`, `argus-service`, NT and Win32 APIs | `argus-core` collects via NT/Win32 (see [Collection layer](core.md)), `argus-app` orchestrates use cases and scheduling, and the optional [Privileged service](privileged-service.md) runs authorized operations |
| Local storage | `settings.json`, `preferences.json`, daily history files | Stores non-default settings, UI preferences and window placement, and daily history and observation files in the local data directory |
| In-app updates | reqwest, system TLS, Minisign, ML-DSA-65 | Downloads manifests and packages over system TLS, verifying Minisign version-bound signatures and ML-DSA-65 post-quantum signatures against embedded public keys (see [Post-Quantum Signatures](../development/release.md#post-quantum-signatures)) |
| Build and release | Rust stable (MSVC), NSIS, Node.js, pnpm | Builds Windows x64/ARM64 binaries and installers (cross-platform layers are checked against macOS); Node/pnpm runs development and release scripts |

For Rust dependency versions, see [Cargo.lock](../../Cargo.lock); for script dependencies, see [pnpm-lock.yaml](../../pnpm-lock.yaml); for build commands, see the [Development Guide](../development/README.md).
