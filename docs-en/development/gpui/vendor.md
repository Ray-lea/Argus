# Vendored GPUI Patches and Upgrades

This page explains how vendored GPUI snapshots and local patches are organized, as well as how to inspect patches, initialize the upstream branch in a fresh clone, and upgrade to a newer upstream version.

[`vendor/gpui`](../../../vendor/gpui), [`vendor/gpui_platform_windows`](../../../vendor/gpui_platform_windows) and [`vendor/gpui_renderer_d3d11`](../../../vendor/gpui_renderer_d3d11) are snapshots of the crates.io packages of the same names plus local patches. They are the official GPUI, Windows platform layer, and Direct3D 11 renderer that GPUI Kit depends on. Local patches are documented in `ARGUS-PATCHES.md` inside [GPUI](../../../vendor/gpui/ARGUS-PATCHES.md), [the Windows platform layer](../../../vendor/gpui_platform_windows/ARGUS-PATCHES.md) and [the Direct3D 11 renderer](../../../vendor/gpui_renderer_d3d11/ARGUS-PATCHES.md). Before GPUI Kit 1.0, the dependencies were `gpui-pre` and `gpui-pre-windows`, the latter containing both the platform layer and the renderer.

Snapshots omit files added by Cargo during packaging: `Cargo.lock`, `Cargo.toml.orig`, and `.cargo_vcs_info.json`. `gpui` also omits standalone examples, their assets, and benchmarks, while keeping the EXIF sample images read by upstream source tests. See `VENDORED` in [`scripts/lib/vendor-patches.mjs`](../../../scripts/lib/vendor-patches.mjs) for the exact rules.

Locally added types, functions, and self-contained logic live in separate files, leaving only hook points in upstream files. For example:

- Under `gpui_renderer_d3d11/src`: `scene_cache.rs`, `chart_composition.rs`, `retained_frame.rs`, `scroll_copy.rs`, `batch_constants.rs`
- Under `gpui_platform_windows/src`: `paint_messages.rs`, `pointer_messages.rs`, `direct_write_rtl.rs`, `frame_clock.rs`
- Under `gpui/src`: `window/argus_*.rs`, `elements/text/argus_text.rs`, `util/argus_layout.rs`, `text_style_stack.rs`

During upgrades, only patches inside upstream files can conflict with upstream changes; their size is the `M` line count reported by `stat` (see [Patch script](#patch-script)).

The local branch `vendor-upstream` stores pristine upstream packages using the same paths and exclusions, one commit per version, with the package SHA-256 recorded in the commit message. This branch exists only locally and is not fetched by cloning or pulling; see [New clones and switching machines](#new-clones-and-switching-machines) to create it.

`git diff vendor-upstream -- vendor/gpui vendor/gpui_platform_windows vendor/gpui_renderer_d3d11` produces the complete patch set.

## Patch script

Commands in `scripts/vendor-patches.mjs`:

| Command | Purpose |
| --- | --- |
| `node scripts/vendor-patches.mjs init [--force]` | Create the branch from the versions in the `vendor/` manifests |
| `node scripts/vendor-patches.mjs stat [<path>…]` | List added and deleted lines per file relative to upstream, sorted by change size |
| `node scripts/vendor-patches.mjs diff [<path>…]` | Output the patch diff |
| `node scripts/vendor-patches.mjs import <version>` | Add that version's pristine packages as a new commit on the branch |
| `node scripts/vendor-patches.mjs upgrade <version>` | Import that version and merge local patches into the working tree; see [Upgrading upstream](#upgrading-upstream) |

Additional details:

- `init`: fetches packages from the Cargo registry cache, or runs `cargo fetch` in a temporary project when missing from cache. `--force` rebuilds an existing branch.
- `stat`: also prints per-crate and combined totals. `A` marks locally added files and `M` marks modified upstream files. `--limit N` shows only the top N files, and `--json` outputs JSON.
- `diff`: additional arguments starting with `-` (such as `--stat` or `-U10`) are forwarded to `git diff`.

`stat` and `diff` compare the working tree by default; `--rev <commit>` compares that commit instead. The upstream side selects the commit on `vendor-upstream` matching the compared side's manifest version, or `--upstream <ref>` can specify a ref directly.

Paths are relative to `vendor/` or the repository root; omitting paths compares all three crates. Rename detection is disabled, so code moved out of an upstream file counts as added lines in the local file.

## New clones and switching machines

`vendor-upstream` is not hosted on GitHub, so neither `git clone` nor `git pull` brings it in. Re-cloning the repository on a new machine (rather than copying the repository directory) requires recreating the branch.

Building, running, and testing Argus do not require this branch; it is needed only for inspecting patches (`stat`, `diff`) and upgrading upstream (`import`, `upgrade`). If the branch is missing, the script prompts you to run `init`.

### Creating the branch

> [!IMPORTANT]
> `init` requires network access to download pristine packages. When the Cargo cache is empty, the measured download size is about 830 MB.

Run once in a fresh clone:

```powershell
node scripts/vendor-patches.mjs init
```

`init` reads the crate versions from each manifest under `vendor/`, obtains the pristine packages for that version, verifies their SHA-256 against the crates.io index, and commits them to the new branch.

Because Argus builds these crates via path dependencies in `vendor/`, they are usually absent from the Cargo cache. `init` therefore runs `cargo fetch` in a temporary project to download these crates from crates.io; their dependencies are fetched alongside them, skipping any already cached.

The same version produces identical branch contents (same tree hash) on any machine. Only commit author and timestamp differ, so commit hashes differ; comparisons inspect contents only and are unaffected.

### Updating and sharing the branch

After someone commits a vendored GPUI upgrade, other clones do not yet have the new version on their local branch, and `stat` and `diff` prompt you to run `import <new-version>`. If the branch is corrupted or needs a clean rebuild, run `init --force`.

To share the same branch across clones, you can also push it. The branch contains only pristine source for each crate and shares no history with `main`.

```powershell
git push origin vendor-upstream                    # Push the branch
git fetch origin vendor-upstream:vendor-upstream   # Fetch the branch in another clone
```

## Upgrading upstream

[`argus-gpui`](../../../crates/argus-gpui/Cargo.toml) directly depends on GPUI Kit's `gpui-base`, `gpui-component`, and `gpui-kit-assets`, and creates the app through `gpui_platform_windows`. `src-gpui` imports this workspace member as `gpui_kit`. Cargo resolves only the host's platform entry point, avoiding the Linux desktop backend brought in by the cross-platform launcher.

Upgrade these three packages together and check which `gpui` version they require. When the official GPUI version changes, update `gpui` and `gpui_platform_windows` in `argus-gpui` along with the corresponding `gpui_test` and `gpui_windows` aliases in `src-gpui/Cargo.toml`. The following steps upgrade the three vendored snapshots.

Perform upgrades inside a worktree under `target/worktrees/` so the main workspace's dev script does not repeatedly rebuild mid-upgrade. `upgrade` requires `vendor/` to have no uncommitted changes.

Upgrade steps:

1. Run `node scripts/worktree.mjs add <name>` to create a worktree, and perform all remaining steps inside it.
2. Run `node scripts/vendor-patches.mjs upgrade <new-version>` to import the new version and merge local patches; see [How merging works](#how-merging-works).
3. Resolve conflicts and pending files. For files rewritten wholesale upstream, start from the new upstream file and re-apply the patch using `ARGUS-PATCHES.md` and the previous diff.
4. Once merging is complete, update the source version in all three `ARGUS-PATCHES.md` files. Subsequent `stat` and `diff` runs compare against the new version and should show a patch footprint comparable to before the upgrade.
5. Verify the result following [Verifying an upgrade](#verifying-an-upgrade).

To abandon an upgrade, run `git restore --source=HEAD --staged --worktree -- vendor/`. Running `upgrade` again reuses the version already imported onto the branch.

### How merging works

`upgrade` commits the new version's pristine packages to `vendor-upstream`, then updates the working tree file by file:

- Files without local patches are replaced with the new upstream version; newly added upstream files are added to the working tree and registered with `git add --intent-to-add`, and deleted upstream files are removed.
- Files with local patches that also changed upstream are three-way merged via `git merge-file --diff3` using the old pristine package as the base, leaving conflict markers where needed.
- Files deleted upstream while patched locally, deleted locally while changed upstream, or newly added on both sides with the same path are left untouched and reported as pending.

Results remain unstaged and uncommitted in the working tree. If any conflicts or pending files exist, `upgrade` exits with a non-zero status.

### Verifying an upgrade

1. Run `node scripts/ui-smoke.mjs` with both the pre-upgrade and post-upgrade builds, specifying the old build with `--executable`. At every layout check, the script verifies the title-bar drag region and minimize, maximize, and close buttons, re-verifying title-bar buttons after cached replay.
2. Run `node scripts/ui-shots.mjs <tag> tools/window-probe/steps/localization.json` with both builds as well.
3. Run `node scripts/compare-shots.mjs` to compare screenshots pixel for pixel; pages should differ only where expected.
4. Run `node scripts/perf-ab.mjs` to compare the old and new release builds.
5. Run `node scripts/ui-smoke.mjs <tag> --live --fluid --move --exercise-updates` with the new build to re-verify window movement and resizing.
6. Run `cargo test -p argus --lib theme::tests::cjk` to re-verify Chinese and Japanese UI text line wrapping.
7. Run the Windows platform layer's and renderer's own tests with `cargo test -p gpui_platform_windows -p gpui_renderer_d3d11 --lib` to re-verify Windows rendering. See [UI comparison scenarios](../performance/scenarios.md) for screenshot comparisons across rendering paths.
8. Run `cargo tree -d -p argus` to check duplicate dependencies, then `cargo tree -p argus -i windows@<version> -e features` to check how many versions of `windows` are present. Vendored GPUI, the GPUI Kit component library, and `accesskit_windows` currently use 0.62 while the workspace uses 0.101, so two copies coexist; once upstream moves to the workspace version they should collapse to one, and a third copy should never appear.
9. Run `node scripts/notices.mjs`.
