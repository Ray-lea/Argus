# Build and Cache

This page describes the Windows build toolchains and release profile, build scripts, application resources and icons, development profile and compile times, build cache, `quick` builds, and isolated worktrees.

## Toolchain and Release Profile

Windows builds use `stable-x86_64-pc-windows-msvc` or `stable-aarch64-pc-windows-msvc`. On x64 development machines, the former is selected via the repository directory's rustup override.

The release profile enables LTO, statically links the VC runtime, and uses the system Universal CRT. `build-support/windows-runtime.rs` configures the runtime by target architecture (x64 or ARM64) for the application, service, and tests.

`argus-core`, `argus-view-logic`, and `argus-app` separate cross-platform data models and interfaces from `#[cfg(windows)]` implementations. The following commands run Clippy on these three crates targeting macOS to verify platform boundaries:

```powershell
rustup target add aarch64-apple-darwin   # Only needed once
pnpm check:portable
```

CI's `check.yml` runs the same check; `pnpm verify` runs it whenever any of these three crates change.

## Build Scripts

`scripts/build.mjs` builds the Task Manager launcher and recovery helpers first, then embeds them into `argus.exe`. `scripts/bundle.mjs` invokes NSIS to produce the installer and verifies the main binary's PE architecture and that all functions imported from `comctl32.dll` exist in the system's built-in version 5.82 (see [Application Resources and Icons](#application-resources-and-icons)).

Arguments for both scripts:

| Argument | Applicable scripts | Purpose |
| --- | --- | --- |
| `--arch x64`, `--arch arm64` | `build.mjs`, `bundle.mjs` | Specify the target architecture; defaults to the current Windows architecture |
| `--skip-helpers` | `build.mjs` | Reuse already-signed helper binaries; used by the signing pipeline |
| `--quick` | `build.mjs` | Build with the `quick` profile; see [Quick Builds](#quick-builds) |

When cross-compiling for another architecture, `build.mjs` outputs to `target/<triple>/release`. `bundle.mjs` generates the installer for the corresponding architecture.

## Application Resources and Icons

GPUI provides the application's Windows manifest, declaring standard privileges, PerMonitorV2 DPI awareness, and Common Controls. The application build script embeds icons and version resources.

The main executable does not rely on Common Controls 6 from the manifest to start. The installer runs a copy of the main executable (`argus-version.exe`) from a temporary directory to compare versions, and on some machines that process loads `comctl32.dll` 5.82 from `System32`. Importing a function missing from 5.82 causes the executable to fail at startup with a missing entry point error.

`GetWindowSubclass` is therefore imported by ordinal 411, matching the Windows SDK import library (see `src-gpui/src/subclass.rs`). `TaskDialogIndirect`, which exists only in 6.0, is looked up dynamically when showing a dialog (see `src/task_dialog.rs` in vendored GPUI).

### Icon Sources

Icons at each size are generated via `node scripts/icons.mjs` from the following sources:

- 16, 20, 24, 30, 32, 36, 40, 42, 48 px: integer-pixel masters in `resources/icons/logo-<size>.svg`.
- 64 and 256 px: `resources/logo.svg`.

In-app logos select from the same set by device pixel size: below 64 px, the largest pixel master not exceeding the target size is centered; at 64 px and above, the vector logo is used. The tray's **App icon** style loads icon resources at the system small-icon size, likewise selecting the matching pixel master.

### Refreshing the Icon Cache

File Explorer caches icons by path and index. When an update replaces `argus.exe` and the administrator-launch `argus.ico` in place, File Explorer does not automatically switch to the new icons.

At the end of installation and updates, the installer runs the new `argus.exe --argus-refresh-icons`. It notifies the shell to discard its icon cache, then instructs the taskbar to reload each shortcut pinned by the current account. Desktop shortcuts, Start menu entries, and pinned taskbar items (including running buttons merged into pinned items) then pick up the new version's icon.

This notification must be sent by a process matching File Explorer's bitness; sending it from the 32-bit installer has no effect. The tray icon is loaded directly from the running executable's own resources and bypasses this cache.

## Development Profile

The development profile compiles dependencies, `argus`, `argus-view-logic`, and `argus-core` with `opt-level = 2` to maintain table scrolling and sampling performance. Project crates retain line tables for backtraces.

`cargo test` inherits the development profile, except `argus-view-logic` tests compile at `opt-level = 0`.

DirectX shaders in development builds enable optimization while retaining debug info. Performance comparisons use release builds with consistent window size, visual settings, and display conditions.

## UI Logic Compile Times

UI logic that does not depend on GPUI lives in `argus-view-logic` (see [Native UI](../architecture/frontend.md)), so its tests do not go through the UI crate.

The following timings measure incremental compilation after editing a single function body under the development profile (i5-13500HX, with concurrent builds on the machine):

- **Test compilation**: When the function is in `argus-view-logic`, `cargo test -p argus-view-logic --lib --no-run` takes about 4 seconds. The same change in the UI crate takes about 22 seconds with `cargo test -p argus --lib --no-run` (measured across 4 alternating pairs).
- **Development build**: When the function is in `argus-view-logic`, `cargo build -p argus` takes about 15 seconds, reusing almost all incremental state in the UI crate; the same change in the UI crate takes about 68 seconds.

Building `argus-view-logic` standalone compiles dependencies with its own feature set once (about 2 minutes initially), then reuses that cache.

## Build Directory and Cache

The development script launches copies from `target/native-dev/runs` so the compiler can continue updating build outputs. Project checks use a separate `target/rust-analyzer` directory.

> [!IMPORTANT]
> Changing the linker, `RUSTFLAGS`, or toolchain invalidates the dependency cache and triggers a full recompile.

## Quick Builds

`node scripts/build.mjs --quick` builds `target/quick/argus.exe` with the `quick` profile, also building and embedding the helper binaries. `target/quick` maintains its own full dependency cache.

### Profile and Compile Times

The `quick` profile inherits from the release profile: no debug assertions, and shaders are compiled at build time. It disables cross-crate LTO, uses 16 codegen units, and retains line tables and symbol files.

Release builds re-run LTO across the entire dependency graph after any change, which accounts for nearly all rebuild time; `quick` skips this step.

After editing a single UI source file, `quick` rebuilds in about 1 minute 40 seconds, compared to about 7 minutes 30 seconds for a release build. Clean builds take about 8.5 minutes and 16 minutes respectively (i5-13500HX, running at below-normal priority under concurrent machine load).

Thin LTO still required 3–4 minutes per rebuild and was therefore not adopted.

### When to Use Quick Builds

`quick` builds are used for in-development performance comparisons, probe call-stack sampling, and test binaries shared for trial on other machines.

Call-stack sampling cannot use release builds because symbols are stripped. Binaries shared with other machines cannot use development builds because development builds compile shaders at startup from the build machine's source directory and fail to run elsewhere.

> [!IMPORTANT]
> Baselines, differences within 10%, and numbers written into commit messages must still be measured with release builds.

For measured differences between `quick` and release builds, see [Performance Measurement](performance.md#building-and-running).

## Isolated Worktrees

Builds and edits that need to be isolated from the main workspace should run in a separate worktree. The main workspace's development script rebuilds on every save, and uncommitted changes from others can temporarily break compilation.

Subcommands of `node scripts/worktree.mjs`:

| Subcommand | Purpose |
| --- | --- |
| `add <name> [<ref>] [--branch <branch>] [--seed <profile>]` | Create a worktree at `target/worktrees/<name>` |
| `remove <name>` | Remove a worktree |
| `list` | List existing worktrees |

Worktrees live inside the repository directory and inherit its rustup override. Without `--branch`, the worktree checks out the specified commit (default `HEAD`).

`--seed quick` (or `debug`, `release`) copies precompiled dependencies for that profile from the main workspace. The first build in the new worktree only needs to recompile workspace crates, vendored GPUI, and the UI component library depending on it.

Under the `quick` profile, seeding copies about 3.4 GB in a dozen seconds, cutting the first build from about 8.5 minutes to about 3 minutes 20 seconds (i5-13500HX, running at below-normal priority under concurrent machine load).

## Dependencies and Version Numbers

After changing dependencies, run `node scripts/notices.mjs`. Version numbers are modified exclusively by `pnpm release`.
