# Commits and Releases

This page describes CI workflows, commit message and version number conventions, changelog authoring, the release procedure, update signing, update channels, and the installer for contributors and maintainers.

## Continuous Integration

The GitHub Actions workflows below handle checks, releases, code signing verification, website deployment, comment protection, and issue triage. Windows builds and tests use the MSVC Rust toolchain pinned in `.rust-version`. See [Upgrading Rust](#upgrading-rust).

| Workflow | Triggers | Purpose |
| --- | --- | --- |
| [`check.yml`](#check) | Pull requests, manual dispatch, called by nightly and release | Check commit messages, dependency security, docs, formatting, locales, Clippy, and tests |
| [`package.yml`](#package) | Manual dispatch, called by nightly | Build unsigned test installers and portable executables |
| [`signing.yml`](signing.md#verification-workflow) | Manual dispatch on `main`, called by release | Build and sign both architectures with Authenticode and verify installed and privileged copies |
| [`nightly.yml`](#nightly) | Daily at 18:23 UTC (02:23 Beijing time), manual dispatch | Run checks on `main` that cannot run on a dev machine |
| [`release.yml`](#release) | Pushing a `v*` tag | Verify tag, build, sign, and publish GitHub Release |
| [`website.yml`](#website) | Manual dispatch, called after release | Build and deploy the website from the published stable release |
| [`winget.yml`](#winget) | Manual dispatch, called after stable release | Generate, validate, and submit WinGet manifests to `microsoft/winget-pkgs` |
| [`comment-guard.yml`](#comment-guard) | Creating or editing comments on issues, pull requests, and discussions | Minimize comments asking users to run "download and execute" commands and post a warning in place |
| [`issue-triage.yml`](#issue-triage) | Opening, editing, labeling, or closing issues and pull requests, plus comments | Maintain status labels, handle slash commands, and flag missing screenshots or overlapping new files |
| [`issue-ai.yml`](#issue-ai) | New issues, manual dispatch by issue number | Detect duplicates, find likely fix commits, suggest area labels, and generate summaries |

Before routine commits and branch pushes, run verification matching the scope of your changes; results already covering current changes can be reused, and doc-only edits only need content and link checks. For an official release, the release workflow runs the steps of `start.bat check` and the third-party notices check (`node scripts/notices.mjs --check`); see [Checks in the Release Workflow](#checks-in-the-release-workflow).

### check

[`check.yml`](../../.github/workflows/check.yml) runs on pull requests, is invoked by `nightly.yml` and `release.yml`, and can be triggered manually from Actions or with `gh workflow run check.yml`. It checks:

- Commit message format (pull requests only, including the PR title)
- Dependency audits with `pnpm audit --audit-level low` and `cargo audit`. See [Rust dependency audit](#rust-dependency-audit).
- Biome, documentation lint (`pnpm docs:lint`), locale checks, and script tests
- rustfmt, x64 and ARM64 Clippy, and Rust tests
- Clippy for `argus-plugin`, `argus-core`, `argus-view-logic`, and `argus-app` targeting macOS. See [Toolchain and Release Profile](build.md#toolchain-and-release-profile).
- [Dependency feature alignment](build.md#dependency-feature-alignment) with the full workspace
- Whether third-party notices are up to date

#### Check jobs

Separate jobs run in parallel for commit messages, dependency audits, locales and scripts (including rustfmt), Clippy (including dependency features and notices), and Rust tests. Each job reports its result even when another fails.

Pull requests changing only documentation, the website, or issue forms skip Clippy and Rust tests. Other jobs still run. `scripts/ci-scope.mjs` uses the changed files and rules in `scripts/lib/ci-scope.mjs`. Changelogs are embedded in the executable, and Rust tests read `docs/guide/troubleshooting.md` and its English counterpart. These changes trigger all jobs. Nightly, release, and manual runs also execute all jobs.

Rust tests use `--no-fail-fast` to report all failing test binaries in one run. Workflows that call `check.yml` continue only after every job passes.

For first-time contributors, a maintainer must select **Approve and run** in Actions. If a pull request closes or merges before approval, the check appears as failed with no jobs or logs. The duration measures time awaiting approval. Approve the run before merging when results are needed.

#### Rust dependency audit

Workflows run `cargo audit` through `node scripts/cargo-audit.mjs`. The script downloads the x64 Linux binary published by RustSec and checks its SHA-256 digest before execution. A mismatch fails the audit.

To upgrade cargo-audit, change both the version and digest in `scripts/lib/cargo-audit.mjs`. Both workflows use those values. On a development machine, run `cargo install cargo-audit --locked`, then `cargo audit`.

### package

[`package.yml`](../../.github/workflows/package.yml) can be run manually (`gh workflow run package.yml -f arch=arm64`) and is called by nightly. It builds unsigned test installers and portable executables directly on `windows-11-arm` or `windows-latest`, runs silent install/uninstall smoke tests, and uploads the artifacts to the workflow run.

### nightly

[`nightly.yml`](../../.github/workflows/nightly.yml) runs daily at 18:23 UTC (02:23 Beijing time) and can be triggered manually with `gh workflow run nightly.yml`. Pushes to `main` do not trigger checks, so nightly validates `main` once per day.

Nightly also runs machine-mutating checks that require a disposable environment: each hosted runner job is ephemeral, runs elevated, and has UAC disabled.

When `main` has no new commits since the last successful nightly, only dependency security audits, external link checks, and issue triage run, since advisories, external URLs, and pending items do not depend on code changes. Manual runs execute all jobs by default.

Nightly jobs:

| Job | Runner | Scope |
| --- | --- | --- |
| Check | `windows-latest`, `ubuntu-latest` | Invoke `check.yml` with the pull request checks except commitlint |
| Security audit | `ubuntu-latest` | Runs `pnpm audit` and `cargo audit` alone when `main` has not changed |
| External links | `ubuntu-latest` | Checks external URLs in docs nightly with lychee (configured in `lychee.toml`) |
| [Issue triage](#issue-triage) | `ubuntu-latest` | Remind and close inactive items, lock old closed items nightly, and publish a maintenance digest every Monday |
| Package | `windows-latest`, `windows-11-arm` | Invokes `package.yml` to build unsigned installers and portable binaries for both architectures with install smoke checks |
| [Upgrade](#upgrade) | `windows-latest` | Runs `scripts/upgrade-smoke.mjs` to test in-place upgrade from the latest official release |
| [Privileged Service and Task Manager Replacement](#privileged-service-and-task-manager-replacement) | `windows-latest`, `windows-2022` | Runs `scripts/privileged-smoke.mjs` to verify the privileged service and Task Manager replacement |
| Test binaries | `windows-latest` | Compile x64 test programs, a development build, and the window probe for live tests and UI checks |
| [Live Tests](#live-tests) | `windows-latest`, `windows-2022` | Run tests requiring a real machine with `scripts/live-tests.mjs` |
| ARM64 tests | `windows-11-arm` | Run `cargo test --workspace`, all fuzz targets (30 seconds each with the run number as seed), and live tests natively on ARM64 |
| [UI Checks](#ui-checks) | `windows-latest`, `windows-2022` | Run `ui-smoke` and step files against a development build in four jobs per operating system |

`windows-2022` represents the Windows 10 generation (build 20348, pre-24H2) to cover the legacy taskbar and older OS collection paths.

Reports, logs, and screenshots are retained as artifacts for 7 days, and the job summary lists each job's outcome. Package artifacts are also kept for 7 days and can be shared directly for testing.

#### Upgrade

`scripts/upgrade-smoke.mjs` verifies upgrades in order:

1. Install and run the latest stable release once to save settings and write history. If that release is the commit under test, start from the preceding stable release.
2. Install the nightly installer over it and launch.
3. Verify settings were not reset, logs contain no panics, errors, or settings/history I/O failures, and the new version continues writing history.
4. Uninstall.

#### Privileged Service and Task Manager Replacement

`scripts/privileged-smoke.mjs` verifies in order:

1. Install the privileged service for the current account, then update it.
2. Delete the authorization record and repair it.
3. Enable Task Manager replacement and verify that `taskmgr.exe` shows the resident window. Check process start events to confirm that the launcher ran without creating another UI process.
4. Exit the resident instance and check that `taskmgr.exe` starts a UI copy. Wait for the launcher to exit before ending Argus, then restore Windows Task Manager.
5. Remove the service with the uninstaller command and verify that the registration and service files are gone.

#### Live Tests

`scripts/live-tests.mjs` runs groups of `#[ignore]` tests listed in `scripts/lib/live-tests.mjs`. They cover live collection, scheduled tasks, the Recycle Bin, test-owned child processes, cross-volume history moves, window activation on inactive desktops, and drawing while Desktop Window Manager exits. The groups also include long tests such as writing ten times the capacity of a process watch file.

Because runners execute elevated with UAC off, groups requiring standard privileges or UAC are skipped with a reason and run instead under a standard account in a UAC-enabled VM. `windows-11-arm` has only one volume, so the cross-volume group is also skipped there.

One `cargo test --no-run` builds all the binaries for the chosen groups. The script runs the binaries directly by group. Build and execution can run separately, so the test machine needs no Rust installation.

```powershell
node scripts/live-tests.mjs --build-only <directory>   # Compile binaries into the directory.
node scripts/live-tests.mjs --programs <directory>     # Run the binaries in the directory.
```

`--build-only` is safe on development machines because it only compiles. Some tests read files from the source tree, so `--programs` requires the same commit at the original build path. Groups using `argus.exe` also need `target/debug/argus.exe`. Nightly shares a single compilation across x64 live tests. On ARM64, live and regular tests build in the same job.

#### UI Checks

UI checks run `ui-smoke` and step files against a debug build. Runners have no GPU, use software rendering, and have different fonts from dev machines, so results are compared only against previous runs on the same runner rather than dev-machine screenshots.

Each job downloads the same build. Test windows share the screen, so step files run sequentially per runner. On each OS, three runners divide the step files (`ui-steps.mjs --shard K/3`). A fourth runs `ui-smoke` and scroll-copy checks. Artifact names end in `smoke` or `steps-<number>`. Locate a step file with `node scripts/ui-steps.mjs --list --skip-recordings --shard K/3`.

Adjustments on CI runners:

- Windows.Graphics.Capture rejects test windows on runners, so the probe falls back to `PrintWindow` for static captures.
- Recording step files are skipped (`ui-steps.mjs --skip-recordings`).
- Pixel comparison between the two table-row drawing paths allows a channel tolerance of 2 (`--parity-tolerance 2`), as software rendering exhibits that variance after scrolling.
- List scroll-copy pixel checks (`ui-smoke --scroll-copy`) run with `--software-rendering`, where copied glyphs can differ by up to two color levels at edges compared to freshly rasterized glyphs.
  After each scroll, the check waits for an idle UI and two consecutive matching captures. It then compares with an equally stable full redraw. Eight scenarios retain 118 captures for 59 comparisons, including direct jumps with UI animations disabled.

#### Running in a Lab VM

Upgrade, privileged-service, and live-test scripts modify the host machine and run only in GitHub Actions or in a lab VM with `ARGUS_DISPOSABLE_MACHINE=1` (for variable details and constraints, see [Build and Release](environment.md#build-and-release)). Usage inside a VM:

```powershell
node scripts/upgrade-smoke.mjs <old-installer> <new-installer>
node scripts/privileged-smoke.mjs <installed-argus.exe>
node scripts/live-tests.mjs [group...]   # --list lists all groups
```

### release

[`release.yml`](../../.github/workflows/release.yml) runs when a `v*` tag is pushed:

- Verifies the tag, version numbers, `changelog/zh-CN.md`, completed translations in other languages, and the update public key, confirming the tag is on `main`.
- Runs `check.yml`.
- In parallel, calls `signing.yml` to build and [sign Windows executables](signing.md) on native x64 and ARM64 runners and verify the installed copies.
- After checks and code signing pass, verifies Authenticode again on fresh runners for the installer and portable executable. It then signs installers with Minisign and [ML-DSA-65](#post-quantum-signatures) and verifies both signatures and version numbers.
- Runs silent install on each native architecture, verifies uninstall registry entries and package-type detection for installed files, running copies, and portable binaries, then silently uninstalls.
- Signs and verifies the release notes shown in the update dialog.
- Generates the dual-architecture update manifest.
- Runs [pre-release acceptance checks](#pre-release-acceptance-checks) on both architectures using both the new build and currently published channel versions.
- Publishes the GitHub Release once all checks pass.

### website

[`website.yml`](../../.github/workflows/website.yml) can be run manually on `main` and is also invoked by `release.yml` after release publication. It builds docs and download pages from the published stable release, syncs both update manifests, and verifies public downloads, update manifests, website pages, and domain redirects; see [Website and Release Mirror](website.md).

### WinGet

[`winget.yml`](../../.github/workflows/winget.yml) can be run manually (supporting `dry_run` to generate and validate without submitting) and is also invoked by `release.yml` after an official stable release finishes when the repository variable `ARGUS_WINGET_PUBLISH=true` is set; pre-releases do not trigger this job.

The workflow reads `SHA256SUMS.txt` and the publication date from the published GitHub Release, invokes `scripts/packages.mjs` to generate 1.28.0 multi-file manifests, runs `winget validate` on `windows-latest`, and then opens or updates a pull request against `microsoft/winget-pkgs` from a dedicated bot account's fork. See [Publishing to WinGet](#publishing-to-winget) for setup.

### comment-guard

[`comment-guard.yml`](../../.github/workflows/comment-guard.yml) inspects comments created or edited by external accounts on other users' issues, pull requests, or discussions (excluding org members, contributors, bots, and the thread author). The script detects malicious "download and execute" commands disguised as troubleshooting advice (such as `irm … | iex`, excluding quoted lines, security warnings, and official Scoop/uv/Chocolatey bootstrap commands). Matching comments are minimized and receive a one-time bilingual warning in place; false positives can be manually restored via **Unhide**.

Before matching commands, the script decodes HTML numeric character references, replacing null characters, surrogate code points, and out-of-range values with `U+FFFD` and continuing the check. Matching rules live in `scripts/lib/comment-guard.mjs`, and local verification runs via `node scripts/comment-guard.mjs <file>`.

### issue-triage

[`issue-triage.yml`](../../.github/workflows/issue-triage.yml) and the `triage` job in `nightly.yml` maintain status labels, respond to maintainer slash commands, and perform nightly sweeps via `scripts/lib/issue-triage.mjs` (sparse-checking out scripts only from the default branch and never executing PR code):

- **Status and check labels**: Automatically transitions `needs-triage`, `needs-info`, `waiting-for-author`, `confirmed`/`planned`, and closure resolution labels. Non-draft PRs touching UI, locales, or the website without screenshots or an exemption note receive `needs-screenshot`, and PRs adding new files that overlap with another open PR receive a comment notice.
- **Hardware support requests** have the `hardware-support` label. For new issues, the workflow uses the identifier of the primary issue, such as `amd-smu:004C0007`, to find issues about the same hardware. It comments with links and leaves the issue open. The identifier comes from the title or the identifier field of the form. If both lack it, the only `Primary` entry in the report summary is used. Use the [report index](hardware-support.md#check-a-report) to search for the other items. Use `confirmed` and `help wanted` for issues awaiting data to avoid the `needs-info` timeout.
- Maintainers can comment with `/dup <number>`, `/info [logs|steps|diag|shot|perfmon|report]`, `/scope`, `/wontfix`, `/confirm`, or `/plan`. A `+1` reaction indicates success and `confused` indicates failure.
- Nightly sweeps remind and close stale items awaiting replies, automatically reopening them on activity within 30 days. Closed items inactive for 90 days are locked as `resolved`. Every Monday the workflow posts a new comment to the maintenance digest discussion in **General**, creating it if needed. It skips duplicate posts on the same day.

Pass `--dry-run` for local dry runs or backfills (requires `GH_TOKEN`):

```powershell
node scripts/issue-triage.mjs event --event <event-file> --event-name <event-name> --dry-run
node scripts/issue-triage.mjs nightly --repo Ray-lea/Argus --digest --dry-run
node scripts/issue-triage.mjs backfill --repo Ray-lea/Argus --dry-run
```

### issue-ai

[`issue-ai.yml`](../../.github/workflows/issue-ai.yml) checks newly opened external issues (or manually specified issue numbers) for duplicates, correlates recent fix commits, and recommends area labels. Execution mode is controlled by the repository variable `ISSUE_AI_MODE` (`dry` writes job summaries only, `live` conditionally applies `area:*` labels and `possible-duplicate` comments, and unset skips execution) using the Secret `OPENAI_API_KEY`. Daily/monthly budgets, candidate filtering, and duplicate-chain resolution live in `scripts/lib/issue-ai.mjs`; the script never alters status labels or closes issues.

Local single-issue judgment and historical backtesting commands (omitting `--dry-run` calls OpenAI and incurs API usage; `apply` writes back to the repository when `ISSUE_AI_MODE=live`):

```powershell
node scripts/issue-ai.mjs judge --repo Ray-lea/Argus --issue 412 --out target/issue-ai.json
node scripts/issue-ai.mjs apply --repo Ray-lea/Argus --in target/issue-ai.json
node scripts/issue-ai.mjs backtest --repo Ray-lea/Argus --sample dup:3,other:2 --dry-run
```

### Build cache

Workflows use [rust-cache](https://github.com/Swatinem/rust-cache) for compiled dependencies. Repository crates rebuild on every run. The 10 GB GitHub cache allowance per repository includes CodeQL databases. GitHub evicts the least recently used entries first.

- Only runs on `main` save caches, including nightly and manual runs on that branch. Pull request and tag runs read caches only. Caches they create would consume the same allowance and be reusable only on the same ref.
- Jobs with identical cache contents share a `shared-key`.
- After a successful build, workflows set `CACHE_ON_FAILURE` to `true` to save caches even if later checks fail. Failed builds skip saving because cache entries are immutable and incomplete results would persist until dependencies changed.
- Release and signing jobs always build release binaries from scratch.
- Installing pnpm dependencies directly is faster here, so workflows skip pnpm caching.

### Upgrading Rust

All workflows install the version in [`.rust-version`](../../.rust-version), keeping checks and release binaries independent of new Rust releases. Rust releases roughly every six weeks. To upgrade, follow these steps.

1. Update the local toolchain and the build machine if configured.

   ```powershell
   rustup update stable-x86_64-pc-windows-msvc
   node scripts/remote.mjs setup rust
   ```

2. Set `.rust-version` to the version shown by `rustc --version`.
3. Run `pnpm check` and address new Clippy findings.

Each job rebuilds dependencies on the first run after an upgrade because the compiler version is part of its cache key. Raise the minimum version in `Cargo.toml` (`rust-version`) only when the code requires a newer feature.

## Commit Messages

Commit messages follow [Conventional Commits 1.0.0](https://www.conventionalcommits.org/en/v1.0.0/). Version numbers, `changelog/zh-CN.md`, and GitHub Releases are generated from commit history, so commit format directly shapes release notes.

### Format

A commit message consists of a header, an optional body, and optional footers:

```text
<type>(<scope>)!: <description>

<body, optional>

<footer, optional>
```

Formatting rules:

- `type` and `scope` are lowercase English; the description is written in Chinese (summarizing what changed) with no trailing period, and the header is at most 100 characters.
- Separate header and body with a blank line. Explain why and impact in the body, including only implementation details that aid understanding.
- Do not include routine check, test, or build pass results. Summarize performance verification with brief conclusions or key comparison figures rather than test procedures, raw artifact paths, or workflow logs.
- One commit does one kind of change; keep features, incidental refactors, and docs in separate commits.

### Types and Scopes

`type` determines whether a commit appears in release notes and how it bumps the version:

| type | Purpose | Release notes section | Version bump |
| --- | --- | --- | --- |
| `feat` | New feature or user-visible behavior | Features or Device support | Minor |
| `fix` | Bug fix (including stutter or visual defects) | Fixes | Patch |
| `perf` | Performance improvement | Performance | Patch |
| `revert` | Revert a previous commit | Reverts | Patch |
| `refactor` | Behavior-preserving refactor | — | Patch |
| `docs` | Documentation only | — | Patch |
| `style` | Code formatting only | — | Patch |
| `test` | Tests only | — | Patch |
| `build` | Build scripts, dependencies, toolchains | — | Patch |
| `ci` | GitHub Actions workflows | — | Patch |
| `chore` | Other maintenance, including release commits | — | Patch |

`scope` is optional and omitted for cross-module changes. Common scopes:

| scope | Directory |
| --- | --- |
| `core` | `crates/argus-core` |
| `service` | `crates/argus-service` |
| `host` | `src-gpui` |
| `ui` | `src-gpui/src/frontend` |
| `deps` | Dependency upgrades (paired with `build`) |

Examples:

```text
feat(ui): 进程页支持按列筛选
fix(host): 修复调整窗口大小时闪现的对角线白线
perf(core): 进程快照复用缓冲区
build(deps): 升级 GPUI Kit
docs: 补充特权服务的验证步骤
```

### Breaking Changes

For Argus, a breaking change is any change requiring user action after upgrading, such as:

- Incompatible settings or history data formats
- Privileged service IPC protocol requiring simultaneous upgrade
- Removed features or keyboard shortcuts
- Changed command-line arguments

Mark breaking changes with `!` before the colon and a `BREAKING CHANGE: <description>` footer. The description is listed separately under Breaking Changes in release notes.

```text
feat(service)!: 特权服务改用新的 IPC 协议

BREAKING CHANGE: 升级后需要在设置中重新安装特权服务
```

### Checking Commit Messages

Check commit messages locally with `pnpm commitlint`:

```bash
pnpm commitlint origin/main..HEAD             # Check unpushed commits
pnpm commitlint --message "feat(ui): 新功能"  # Check a single message
```

## Version Numbers

Version numbers follow [Semantic Versioning 2.0.0](https://semver.org/) in `MAJOR.MINOR.PATCH` format with optional pre-release suffixes (for example, `1.0.0-beta.1`).

Version numbers are stored in four places—workspace `Cargo.toml`, `Cargo.lock`, `package.json`, and `resources/app.json`—and updated together by the release script; never edit them by hand.

### Version Inference

When no version is specified, the next version is inferred from commits since the last tag:

- Any breaking change: bump major (or bump minor while below 1.0.0 during initial development).
- Any `feat`: bump minor.
- Otherwise: bump patch.

1.0.0 and pre-release versions must be specified explicitly.

### Test Build Versions

For commits without a `v<version>` tag, the build appends the commit count and short hash as SemVer build metadata, for example `0.9.2+2265.g48271ea`. The full version appears on the **About** page, status bar, **Settings → Updates**, diagnostic logs, and EXE file properties. The fourth numeric version component is the commit count. See `build-support/build-version.rs`.

Build metadata does not affect version precedence. In this example, these checks use `0.9.2`.

- Update checks, privileged service version checks, and first-launch release notes are unaffected.
- Installer uninstall entries use the release version.
- Same-version upgrades ignore build metadata.

**Settings**, status bar tooltips, and **About** display Dev, Beta, or Stable based on the actual build; the update channel independently controls where future checks look. Installer UI, file properties, and installer filenames retain the full build identifier.

`0.9.2+2265.g48271ea` has the same precedence as `0.9.2`. A pre-release such as `0.9.2-2265` has lower precedence than `0.9.2`.

The release workflow clears `ARGUS_BUILD_METADATA` before building and verifies the EXE version after silent install. Local builds can also set this variable or leave it empty to omit metadata.

The bundler reads the actual EXE version and build type via the windowless `--argus-build-info` flag and rejects debug binaries or version mismatches.

## Changelog Content

Entries generated from commits are drafts only; before releasing, edit them into user-facing release notes following these rules:

- Include only in-app features and other user-visible changes. Omit website, CI, build scripts, tests, and diagnostic-log-only changes.
- Use the previous release as baseline: if a new feature added in this cycle was later fixed or adjusted, fold those into the feature entry and describe only the final behavior. List only bugs that existed in the previous release under Fixes.
- Merge related features or fixes into a single entry where appropriate.
- **Device support** lists newly supported hardware and new device readings. Group entries by device family, and state the readings, the models covered and any required conditions. For wrong readings on devices that were already supported, use the behavior of the previous release to decide whether they belong under Fixes.
- List major dependency upgrades under Other: runtime dependencies shipped with the app (GPUI and GPUI Kit, `windows` crate, etc.) or Rust toolchain major/minor upgrades or security-advisory upgrades. State the new version and user-visible impact (or that no action is needed). Omit website, CI, or dev-tool dependencies.
- List performance improvements from refactors under Performance with the affected scenario and measured conclusion, omitting refactor internals. Omit refactors with neither behavior changes nor measurable improvements.
- Use formal written language following ASD-STE100 principles: short sentences, one idea per sentence, active voice, and terminology matching `locales/`.
- Keep each entry to two or three sentences.

The release script places a `feat` entry under Device support, after Features, when its commit also updates [Supported hardware](../guide/hardware-support/supported.md). Other `feat` entries stay under Features. When editing the draft, adjust the grouping to the actual content, and fold later corrections for devices added in this cycle into their entries. A changelog written in advance can use the level-three heading for Device support directly.

### Attribution and Issue Links

For external contributors' pull requests, credit the contributor and PR at the end of the relevant entry, linking to their GitHub profile and the PR. List multiple PRs by the same contributor in order. Maintainer PRs are not credited.

In Simplified Chinese, Traditional Chinese, and Japanese, use full-width parentheses and `、` between multiple contributors:

```markdown
（[@username](https://github.com/username) [#number](https://github.com/Ray-lea/Argus/pull/number)）
```

In other languages, precede with a space, use ASCII parentheses, and separate multiple contributors with a comma followed by a space:

```markdown
([@username](...) [#number](...))
```

Link related issues at the end using `https://github.com/Ray-lea/Argus/issues/number` with the same parentheses and separators; combine contributor and issue links inside the same pair of parentheses when both apply.

### Per-Language Changelogs

`changelog/zh-CN.md` is the Simplified Chinese changelog. Other languages under `changelog/` are named by their `locales/` tags, covering all supported languages. Each corresponds entry by entry to the Chinese changelog and is translated at release time.

Language names and section titles are maintained in `resources/changelog.json`, used by release scripts, the application, and the website to distinguish Features, Device support, Fixes, and other sections.

Match UI terminology from `locales/<locale>`. Labeled entries use `**标签**：text` (full-width colon) in Traditional Chinese and Japanese, and `**Label**: text` (colon directly after the label, with no space even in French) in all other languages so the app can parse the label.

Keep script-generated level-2 release headings `## [X.Y.Z](compare-url) - YYYY-MM-DD`, with level-3 headings inside each release. Pre-committed translations may use `## [X.Y.Z] - YYYY-MM-DD` without a compare URL so the nightly external-link check does not report 404 before the tag is pushed; the release script fills in the compare URL and date.

## Pre-Release Preparation

After deciding to cut a release and before running [Release Steps](#release-steps), complete these preparations covering all commits since the previous tag (`git log v<prev>..main`); run candidate installers only inside a VM, never installing them on a development machine.

Prepare in order:

1. Review each change in the release cycle for regressions, incomplete work, leftover debugging code, and documentation gaps. Commit fixes separately by type. Request an independent review for broad changes. Run `node scripts/smu-upstream.mjs` and `node scripts/drivedb-upstream.mjs`. Resolve differences as described in [Check upstream layouts](hardware-support.md#check-upstream-layouts) and [Check the smartmontools database](hardware-support.md#check-the-smartmontools-database).
2. Update documentation: update `docs/guide/` and `docs/architecture/` for behavior changes (shortcuts, settings, defaults, module responsibilities), and remove resolved entries from `docs/known-issues.md` and `docs/roadmap.md`. Then sync the English documentation in `docs-en/` against all `docs/` changes from the cycle.
3. Verify READMEs: keep feature lists, shortcut tables, and system requirements aligned across all language editions. If the UI changed noticeably, regenerate previews, feature demos, and guide screenshots and inspect every language:

   ```powershell
   node scripts/readme-previews.mjs
   node scripts/readme-features.mjs
   node scripts/guide-shots.mjs
   ```

4. Sync the website: keep interactive demos aligned with the dev build's UI, copy, and interactions, then build and verify affected pages per [Website and Release Mirror](website.md).
5. Draft changelogs: draft the release entry in `changelog/zh-CN.md` per [Changelog Content](#changelog-content), with matching entries in all other languages.
6. Second review: request an independent review checking for missing user-visible changes, misclassified entries, and accurate attributions and links, and apply feedback.
7. Verify the installer: build a candidate installer and verify clean install, upgrade from the previous release, uninstall, and standard-user launch in a VM.

   ```powershell
   node scripts/build.mjs --installer
   ```

Once preparation is complete, the maintainer confirms the version number and proceeds to the release steps.

## Release Steps

> [!IMPORTANT]
> Before the very first release, configure [Update Signing Keys](#update-signing-keys). The release script refuses to proceed if `resources/app.json` lacks a public key.

Switch to `main` and ensure a clean working tree. The release workflow runs the full checks; see [Checks in the Release Workflow](#checks-in-the-release-workflow). Then create the release commit and tag:

1. Preview the version number and per-language release notes (languages without pre-written entries show untranslated drafts):

   ```bash
   pnpm release --dry-run
   ```

2. Create the release commit and tag (inferred from commits by default, or specify a level or explicit version):

   ```bash
   pnpm release              # Infer version from commits
   pnpm release minor        # Or specify level: major, minor, patch
   pnpm release 1.0.0-beta.1 # Or specify explicit version
   ```

   The script updates all four version files locally, writes Chinese release notes and per-language drafts with localized section headings, and creates the `chore(release): vX.Y.Z` commit and annotated tag `vX.Y.Z` (reusing the current version on the first tag).

3. Polish `changelog/zh-CN.md` per [Changelog Content](#changelog-content).
4. Translate all other language drafts entry by entry per [Per-Language Changelogs](#per-language-changelogs).
5. Amend the release commit with the finalized changelogs:

   ```bash
   git commit --amend
   ```

6. Move the local tag to the amended commit:

   ```bash
   git tag -fa vX.Y.Z -m "Argus vX.Y.Z"
   ```

7. Verify the tag and all language changelogs locally (see [What Local Verification Checks](#what-local-verification-checks)):

   ```bash
   node scripts/release.mjs verify vX.Y.Z
   ```

   Use `node scripts/release.mjs notes X.Y.Z` to print the GitHub Release body; see [GitHub Release Body](#github-release-body).

Once step 7 passes locally, push the branch and tag atomically (pushing the tag immediately triggers `release.yml` to check, build, and publish):

```bash
git push --atomic origin main vX.Y.Z
```

When `release.yml` finishes, the release is live on GitHub Releases.

### Checks in the Release Workflow

After a tag push, `release.yml` verifies the tag and starts `check.yml` and code signing in parallel. Update signing and publication require both to succeed. If checks fail, signed binaries may exist only as artifacts of that run. `check.yml` covers `start.bat check`, [CI-only checks](#check), and an English Windows environment with administrator rights. Skip a separate local `start.bat check` or CI run on `main` before release. If checks fail, fix the issue and replace the tag as described in [When the Release Workflow Fails](#when-the-release-workflow-fails).

The release commit touches only version files and `changelog/`, which `node scripts/release.mjs verify` checks locally before push.

Private-key signing, silent install tests, and Release upload in `release.yml` run only on tag push, so their first live run after any modification is an official release—monitor their logs closely after pushing the tag. Once published, inspect `releases/latest/download/latest.json` to verify the version, `argus.releaseNotes`, and `argus.signature`, and `latest-v2.json` in the same folder to verify the languages listed in `notes`.

### What Local Verification Checks

`node scripts/release.mjs verify vX.Y.Z` performs the same checks as the first step of `release.yml`, parsing entries with the same rules as the application. Verification fails if:

- Any language's entry is missing
- Any non-Chinese entry still contains Chinese source text (excluding URLs; Traditional Chinese and Japanese are checked for Simplified glyphs)
- Section counts, entry counts, or dates differ from the Chinese entry
- The tag does not point to the current commit
- Version files or any changelog file have uncommitted changes

### Undoing an Unpushed Release

To undo a release before pushing, delete the local tag and reset the release commit:

```bash
git tag -d vX.Y.Z
git reset --hard HEAD~1
```

### When the Release Workflow Fails

Handling depends on whether the "Publish release" step has already run.

> [!CAUTION]
> Never move or delete an already-published tag. Confirm no Release exists with `gh release view vX.Y.Z` before overwriting a tag.

#### Not Yet Published

If failure occurred before "Publish release" (verification, checks, build, signing, or silent install test), no GitHub Release exists and neither manifests nor the website were updated.

For non-code transient failures (such as network glitches), rerun the failed job in Actions without moving the tag. When a code fix is required, overwrite the tag and re-release:

1. Confirm no Release exists for the tag:

   ```bash
   gh release view vX.Y.Z   # Should report release not found
   ```

2. Commit the fix on `main`.
3. Push `main` normally (fast-forward, never rewriting `main` history):

   ```bash
   git push origin main
   ```

4. Move the tag to the fixed commit (which must include the release commit):

   ```bash
   git tag -fa vX.Y.Z -m "Argus vX.Y.Z"
   ```

5. Verify locally:

   ```bash
   node scripts/release.mjs verify vX.Y.Z
   ```

6. Force-push the tag to re-trigger the release workflow:

   ```bash
   git push origin +refs/tags/vX.Y.Z:refs/tags/vX.Y.Z
   ```

#### Already Published

If "Publish release" has already run and any of the Release, manifests, or website are publicly visible, publish a new patch version after fixing. For critical issues, follow [When a Critical Issue Is Found After Release](#when-a-critical-issue-is-found-after-release).

## Release Artifacts

Each GitHub Release contains:

| File | Description |
| --- | --- |
| `Argus_<version>_x64-setup.exe`, `Argus_<version>_arm64-setup.exe` | NSIS installers for x64 and ARM64; see [Installer](#installer) |
| `Argus_<version>_x64.exe`, `Argus_<version>_arm64.exe` | Portable main executables for x64 and ARM64 (`argus.exe`) |
| `SHA256SUMS.txt` | SHA-256 checksums for the installers and portable executables above and for each language's release-notes file below, verifiable with `sha256sum -c SHA256SUMS.txt` |
| `release-notes.<locale>.json` | Signed release notes for each language; 0.9.0 and later download the one for their UI language; see [Signing Release Notes](#signing-release-notes) |
| `latest.json`, `beta.json` | Dual-architecture manifests (`windows-x86_64` and `windows-aarch64`) on the latest stable release, with release notes for 0.8.0 and as a fallback for newer builds. See [Update Channels](#update-channels) |
| `latest-v2.json`, `beta-v2.json` | Manifests read by 0.9.0 and later, without release notes, listing each language's release-notes file instead; hosted on the latest stable release |

Versions with a pre-release suffix are marked as Pre-release.

### Installed vs. Portable Version

The installer installs into Program Files with administrator elevation, checks native OS architecture on startup, and supports in-place upgrades and uninstall cleanup; for differences between the installed and portable versions, data directories, and privilege-escalation risk boundaries, see [Installation and Updates](../start/install.md) and [Risks of the portable version](../guide/settings/permissions.md#risks-of-the-portable-version).

### GitHub Release Body

`node scripts/release.mjs notes <version>` prints the GitHub Release body containing:

1. Language bar: a top line matching README style with Simplified Chinese and English bolded and remaining languages linking to that tag's changelog entries.
2. Release notes: complete "简体中文" and "English" sections.
3. Download guide: automatically appends the [bilingual download guide](../../scripts/lib/release-downloads.md) with `{{version}}` replaced by the release version.

The download guide compares the recommended `setup` installer and portable EXE across usage, updates, shortcuts/uninstallation, and synchronization of the privileged service and Task Manager replacement. Both stable and pre-release versions share this generator, while in-app update notes continue to read from the changelog entries.

## Update Signing Keys

In-app updates use keys managed separately from [Windows code signing](signing.md).

In-app updates require installers to pass both Minisign and [post-quantum signature verification](#post-quantum-signatures). Both signatures bind the version. Minisign stores it in the trusted comment's `version:` field. The client verifies the signatures again before installation. Windows SmartScreen prompts are independent of these signatures.

The repository keeps its existing release key, public key, and Actions Secrets without rotating keys. The release workflow maps Secrets to `ARGUS_SIGNING_PRIVATE_KEY` and `ARGUS_SIGNING_PRIVATE_KEY_PASSWORD`, read only inside the signer process. The signer expects the Base64 private key text, so the environment variable must hold the Base64 content.

Only the update signing step receives the updater private keys, including `ARGUS_PQ_SIGNING_KEY`. It runs only the prebuilt `target/debug/argus-update-signer.exe`. Authenticode and update signing run on separate runners. `scripts/tests/release-workflow.test.mjs` checks the execution order and credential isolation across both workflows.

### Signing Installers

The release workflow signs final installers with `argus-update-signer`, then verifies them with `node scripts/release.mjs check-signature` against the public key in `resources/app.json`. Build local installers with `start.bat build installer`.

### Signing Release Notes

Release notes displayed in the update dialog are signed the same way:

1. `node scripts/release.mjs release-notes <version> <folder>` writes the release-notes JSON into the folder (without private keys).
2. The signing step runs `argus-update-signer <version> <file…>`. It uses the same two signing keys as the installers and produces both signatures for every file in the directory.
3. `check-signature` verifies each signature (without private keys).
4. `node scripts/release.mjs notes-envelopes <version> <folder> <output folder>` wraps each language's file with its signatures into the `release-notes.<locale>.json` that is published.

The folder holds two kinds of files:

| File | Reader | Contents |
| --- | --- | --- |
| `release-notes.json` | 0.8.0, through `argus` in `latest.json` and `beta.json` | Simplified Chinese entries, with full Traditional Chinese and English translations and the other languages in full or as summaries, up to 512 KiB |
| `release-notes.<locale>.json` | 0.9.0 and later, downloaded for the UI language | Full entries in one language, up to 15 releases; at most 4 MiB |

#### Language Files and Fallback

`locale` in `release-notes.<locale>.json` is the locale tag. Each entry has already fallen back by the rules below and carries no `translations`. Each language in the changelog has a file of its own; translations that are still drafts are not used. `verify` checks the size of both kinds of files before tagging.

The application displays release notes only when the signature is valid, the version matches, and the language matches the downloaded file, selecting the translation for the active UI language. Without that translation, Traditional Chinese falls back to Simplified Chinese and other languages to English; without English, Chinese is shown. 0.9.0 and later request the UI language's file first, and when the manifest does not list that language, try Simplified Chinese and then English. Release-notes files are downloaded from the same source as the installer, up to 8 MiB; if downloading or verification fails, the update dialog shows no release notes, without affecting checking and installing.

After the UI language changes, if the release notes shown came from another language's file, the application downloads the new language's file in the background and, once verified, replaces the dialog's contents and the record of the downloaded update; on failure, the original contents stay.

#### Translations in the Earlier Manifest

Entries in `release-notes.json` come from `changelog/zh-CN.md`, with translations attached by locale tag in `translations`. Traditional Chinese and English are always attached in full.

The other languages are first attached as summaries: the entry's introduction, plus required sections such as "Breaking changes", "Upgrading" and "Known issues", ending with links to the full changelog on the website and on the GitHub Release. If the total computed with summaries exceeds the 512 KiB that earlier versions accept, older releases are dropped. Then, starting from the newest release, each release's summaries are replaced by the full text only if the total stays within 512 KiB. The number of releases kept therefore depends only on the summaries, and releases that fit carry the full text. The output of `release-notes` shows whether each release is all in full.

### Post-Quantum Signatures

Installers and release notes each carry Minisign (Ed25519) and ML-DSA-65 (FIPS 204) signatures. The client requires both to be valid, so either signature still protects against forgery if the other algorithm or implementation fails. Missing or invalid installer signatures block installation. The client checks release notes independently and hides any that fail verification.

ML-DSA signs a structured statement containing file kind (installer for a specific architecture or release notes), version number, and file SHA-512, with context string `argus-update-v1`. A signature therefore cannot be replayed across versions, architectures, or file kinds. `check-signature` also verifies the signature using Node's built-in OpenSSL as an independent implementation alongside the client's RustCrypto crate.

Post-quantum signing is controlled by:

| Setting | Contents |
| --- | --- |
| `updater.pqPubkeys` in `resources/app.json` | Trusted ML-DSA public keys: primary key and offline backup key |
| `updater.pqRequired` in `resources/app.json` | Currently `true`. Both the client and the official mirror build require a valid ML-DSA signature. |
| Actions Secret `ARGUS_PQ_SIGNING_KEY` | Primary private key text; causes the signer to emit `<file>.pqsig` for each file |

When `pqRequired` is `true`, `pqPubkeys` must contain a valid public key. `check-signature` and `manifest` stop if a release file lacks its `.pqsig`.

#### Phased Rollout

The running client determines the verification rules. Earlier clients apply their existing rules when installing the first release that requires both signatures. Once installed, each subsequent update must pass both checks.

| Phase | `resources/app.json` | Client | Release workflow |
| --- | --- | --- | --- |
| 0.7.0 and earlier | No `pqPubkeys` | Verify Minisign only | No ML-DSA signatures |
| 0.8.0 through 0.9.2 | Both public keys, `pqRequired: false` | Verify ML-DSA and log the result only | Generate both signatures and verify both strictly in the new build and published versions supporting dual signatures |
| After 0.9.2 | Both public keys, `pqRequired: true` | Require both signatures to pass | Verify both strictly in the new build and published channel versions |

When configuring post-quantum signatures for the first time, maintainers distribute public keys and enable verification in stages.

1. Generate primary and backup keys on an offline machine (prints key ID and public key; refuses to overwrite existing files):

   ```bash
   cargo run -p argus-update-signer -- pq-keygen <primary-key-file>
   cargo run -p argus-update-signer -- pq-keygen <backup-key-file>
   ```

2. Store the primary key file as an Actions Secret:

   ```bash
   gh secret set ARGUS_PQ_SIGNING_KEY < <primary-key-file>
   ```

3. Add both public keys in order to `updater.pqPubkeys`, set `updater.pqRequired` to `false`, and ship the client.
4. Confirm that installers and release notes in both stable and beta channels pass both checks. Set `updater.pqRequired` to `true` in a subsequent release.

#### Key Storage and Rotation

`cargo run -p argus-update-signer -- pq-public <key-file>` reprints a key file's public key. Keep the backup key offline and out of Secrets. If the primary key is compromised or lost, replace the Secret with the backup key to continue releasing—installed clients already trust the backup public key.

> [!CAUTION]
> Sign only with a private key whose public key has already shipped in a release. Clients trust only keys compiled into their build; versions with `pqRequired: true` cannot receive updates signed by an unreleased key.

Because `ml-dsa` is unaudited, it is pinned to an exact version. When upgrading it, run `cargo test -p argus-update-signature`, which verifies deterministic signing with fixed test keys and validates OpenSSL-generated signatures.

### Pre-Release Acceptance Checks

Before uploading a Release, the workflow runs `node scripts/update-acceptance.mjs` (the `accept` job, once each on x64 and ARM64). First it invokes the newly built `argus.exe --argus-verify-update <manifest> <dir>` to verify every installer and release-notes file in the manifest using the binary's built-in public keys. When post-quantum public keys are listed, this check requires valid ML-DSA signatures regardless of whether the client is in log-only mode.

`--split <manifest>` also gives `latest-v2.json`, which the new build verifies too, along with every `release-notes.<locale>.json` it lists.

Next, the script reads the published `latest.json` and `beta.json` manifests. If either channel points to a version before 0.8.0, the script fails before downloading any executable to avoid starting a build that lacks the verification command. It downloads the supported portable EXEs and runs the same checks. Versions 0.9.0 and later, including their pre-releases, also verify `latest-v2.json`. Any failure stops publication.

Because `SHA256SUMS.txt` lives on the same Release as the EXE (so an attacker who could swap the EXE could swap the checksums too), before running any published EXE the script also requires all of the following, failing that version otherwise:

- The matching installer passes `release.mjs check-signature` using the public keys in `resources/app.json`. Both signatures come from the channel manifest and must bind the version.
- `$PLUGINSDIR\argus-installer.exe` extracted from that installer via 7-Zip matches the portable EXE byte for byte.
- The EXE's PE machine type matches the architecture.

## Update Channels

The latest stable GitHub Release hosts `releases/latest/download/latest.json` (Stable) and `beta.json` (Beta) in the same directory. Since 0.9.0 there are also `latest-v2.json` and `beta-v2.json`: the same contents without release notes, listing each language's release-notes file instead, so the download for an update check does not grow with the number of languages. 0.9.0 and later read the `-v2` manifest first and fall back to the original manifest when that address returns 404 (for example, after rolling back to a stable release before 0.9.0).

The website mirrors the manifests at `update.argustask.com` and each language's release-notes files at `dl.argustask.com/v<version>/`, and the release pipeline verifies versions and signatures.

Publishing a stable release updates all four manifests to point to that release and uploads them with it. Publishing a pre-release updates only `beta.json` and `beta-v2.json`, replacing the manifests of the same names on the latest stable Release; see [Writing the Beta Manifest](#writing-the-beta-manifest).

Clients on the Stable channel reject pre-release versions: if any source's `latest.json` returns a version with a pre-release suffix (for example, a misrouted beta manifest), that source fails its check regardless of whether the version is higher, equal, or lower than the installed version, rather than reporting "Argus is up to date". When **Download source** is **Automatic**, the client tries remaining sources; an already-downloaded update is not discarded due to a bad manifest, and startup never restores a cached pre-release on the Stable channel.

With **Download source** set to **Automatic**, the client prefers a recent success on GitHub or the official mirror and tries proxies only if both fail. Proxies prefix GitHub URLs. The mirror uses versioned download URLs. In **GitHub only** mode, the client rewrites official mirror URLs to GitHub URLs for the same version and rejects other hosts. In **Official mirror only** mode, the updater rejects redirects. See [Settings → Updates](../guide/settings/updates.md).

### Writing the Beta Manifest

`release.yml` sets the `release-publication` concurrency group (`queue: max`) on the `publish` job only, ensuring tags publish serially without canceling one another. Before publishing a beta, the workflow compares SemVer precedence against the current `beta.json` and the latest stable release, overwriting only if the new version is higher. `beta-v2.json` is then written separately by the same rules.

`scripts/publish-beta.mjs <manifest> [beta.json | beta-v2.json]` atomically switches the given manifest (`beta.json` by default) via a two-phase rename using temporary names. For `beta.json`: it uploads `beta.json.next` first, then renames the existing manifest to `beta.json.previous` and the new manifest to `beta.json`, and finally deletes the old manifest. If interrupted mid-rename, the next run automatically recovers from `beta.json.previous` or a valid `beta.json.next`.

The temporary names of `beta-v2.json` likewise take the `.next` and `.previous` suffixes. When the latest stable release predates 0.9.0 and has no `beta-v2.json` (for example, after a rollback to an older version), that manifest is skipped with a warning.

If writing fails, download `manifest.json` and `manifest-v2.json` from the `release-publication` artifact, set `GH_TOKEN` and `GITHUB_REPOSITORY`, and backfill them:

```bash
node scripts/publish-beta.mjs manifest.json
node scripts/publish-beta.mjs manifest-v2.json beta-v2.json
```

### Manifest Contents

Manifests are generated by `node scripts/release.mjs manifest` and include `version`, `pub_date`, and per-platform `platforms` entries (installer URL and signature).

The 0.8.0 update dialog reads the signed release notes and their signature from `argus.releaseNotes` and `argus.signature`. See [Signing Release Notes](#signing-release-notes). The `-v2` manifests (`manifest --split-notes <folder>`) replace `argus` with `notes`, which lists the locale tags with published `release-notes.<locale>.json` files in order of preference.

Each `platforms` entry, the earlier manifest's `argus` object, and each localized release notes file include `signature` and `pqSignature` for Minisign and [ML-DSA-65](#post-quantum-signatures) respectively. The client treats a non-string `pqSignature` as missing and rejects the corresponding installer or hides the affected notes.

## When a Critical Issue Is Found After Release

To roll back a release with a critical defect, restore update manifests across all distribution sources first, then ship a higher-versioned patch release. Auto-update installs only versions newer than the installed one, so users who already upgraded receive the fix through the patch release.

The subsections below cover stopping rollout, handling already-downloaded updates, syncing mirrors and proxies, and shipping a patch. If the broken release is a beta, replace [Stopping Rollout](#stopping-rollout) with [Rolling Back a Beta Release](#rolling-back-a-beta-release).

### Stopping Rollout

> [!WARNING]
> Do not simply delete `latest.json` and `beta.json` from the broken release. Returning 404 causes update checks to fail, leaving already-downloaded updates installable, and when **Download source** is **Automatic** the client falls back to proxies that may still cache the broken manifest.

Mark the broken release as Pre-release, restore the previous stable release as Latest, and confirm the manifest served to clients reverts to the previous version:

1. Mark the broken release as Pre-release (optionally add a notice at the top of its release notes):

   ```bash
   gh release edit vX.Y.Z --prerelease
   ```

2. Set the previous stable release as Latest:

   ```bash
   gh release edit vX.Y.W --latest
   ```

3. Verify that both the latest release and the manifest served to clients have reverted:

   ```bash
   gh release view --json tagName                                                   # Should be the previous stable release
   curl -sL https://github.com/Ray-lea/Argus/releases/latest/download/latest.json   # version should match the previous release
   ```

GitHub excludes Pre-releases from Latest, so `releases/latest/download/` immediately points back to the previous stable release's manifests, and older clients see "up to date". When the previous stable release predates 0.9.0 and has no `-v2` manifests, 0.9.0 and later get 404 and read `latest.json` instead, also returning to the previous version.

### Already-Downloaded Updates

An update that has been downloaded but not yet installed is retracted and its cache deleted on the next successful check whose manifest reports a lower version; until then, it remains installable. Comparison uses version precedence (two versions differing only in build metadata do not count as a retraction). If the reverted manifest is still newer than the installed version, the client downloads that version and stops offering the retracted update even if the new download fails. If another process locks the cache file so deletion fails, the retracted update is hidden for the current session and restored on restart until a subsequent successful check retracts it again.

Automatic checks run roughly 1 minute after startup and daily thereafter. Startup restores any cached update first, and checks triggered during restore wait until restore finishes.

### Syncing Mirrors and Proxies

When withdrawing a release, update the manifests on GitHub and the official mirror together. Automatic mode can use a valid reply from either source. Clients on a single route depend on its manifest.

After rolling back a release, redeploy the website to sync both manifests and purge edge cache for withdrawn files if necessary. If the release was already merged into `microsoft/winget-pkgs`, open a pull request there to remove that version's manifest; `ScoopInstaller/Extras` tracks the latest stable GitHub Release and updates automatically once a higher patch release ships.

Third-party proxies may retain stale manifests. Signatures verify package integrity while proxy caches determine manifest freshness; if the broken installer still exists on the Release, clients hitting stale proxy manifests will still download it. Remove the asset if needed:

> [!CAUTION]
> Delete installer assets only in severe incidents. GitHub immediately returns 404 for the asset, though proxies may still have cached the installer itself.

```bash
gh release delete-asset vX.Y.Z Argus_X.Y.Z_x64-setup.exe
```

### Shipping a Patch Release

After fixing the issue, publish a patch release through the normal release steps. The new stable release becomes Latest and updates both channels; keep the broken release marked Pre-release and leave its tag intact.

### Rolling Back a Beta Release

Publishing a beta overwrites `beta.json` on the latest stable Release. To restore it, download `latest.json` from the latest stable release (`vX.Y.W`, identical to that release's initial `beta.json`) and write it back using the two-phase rename in [Writing the Beta Manifest](#writing-the-beta-manifest) (never use `--clobber`, which could leave the channel without a manifest if upload fails):

```bash
gh release download vX.Y.W --pattern latest.json --dir rollback
mv rollback/latest.json rollback/beta.json.next
gh release upload vX.Y.W rollback/beta.json.next
gh release download vX.Y.W --pattern beta.json.next --output - | cmp - rollback/beta.json.next   # No output means identical; continue only if identical
gh api repos/Ray-lea/Argus/releases/tags/vX.Y.W --jq '.assets[] | "\(.id) \(.name)"'             # Look up asset IDs
gh api -X PATCH repos/Ray-lea/Argus/releases/assets/<beta.json-id> -f name=beta.json.previous
gh api -X PATCH repos/Ray-lea/Argus/releases/assets/<beta.json.next-id> -f name=beta.json
gh release delete-asset vX.Y.W beta.json.previous --yes
curl -sL https://github.com/Ray-lea/Argus/releases/latest/download/beta.json   # Confirm version has reverted to vX.Y.W
```

When `vX.Y.W` has `latest-v2.json`, repeat these commands with it as the source, replacing `latest.json` and `beta.json` with `latest-v2.json` and `beta-v2.json`.

[Already-Downloaded Updates](#already-downloaded-updates) and [Syncing Mirrors and Proxies](#syncing-mirrors-and-proxies) apply equally to the beta channel thereafter.

## Installer

Installation and uninstallation are defined by two NSIS files. [`installer-template.nsi`](../../packaging/windows/installer-template.nsi) defines install/uninstall flows, service refresh, and data cleanup, with `scripts/bundle.mjs` injecting metadata from `resources/app.json` and build paths. `packaging/windows/installer-ui.nsh` defines the UI pages; see [Pages and Appearance](#pages-and-appearance).

### Pages and Appearance

The installer has three pages—**Install or Upgrade**, **Progress**, and **Finish**; the uninstaller has **Confirm**, **Progress**, and **Finish**, with an option on **Confirm** to delete application data.

Pages follow Windows app color mode using Argus's light or dark palette. Fonts come from `ArgusFace` in each language's `installer.json`: Microsoft YaHei UI and Microsoft JhengHei UI for Simplified and Traditional Chinese, Yu Gothic UI for Japanese, Malgun Gothic for Korean, and Segoe UI for all others. Window size is uniform across languages and scales with display DPI.

Copy is maintained in `locales/<locale>/installer.json`, from which `scripts/bundle.mjs` generates `LangString` definitions in `installer-locales.nsh`.

Because NSIS `SetCtlColors` accepts only compile-time colors, the installer uses Argus's default accent color rather than tracking the Windows accent color.

Primary buttons and secondary actions support Tab / Shift+Tab navigation; primary buttons show focus rings, hover, and pressed states and activate with Space or Enter. Disabled downgrade buttons are excluded from keyboard navigation.

### Upgrade and Install Modes

When an older version is installed, the install page shows "Upgrading from version X to Y" and installs in place without uninstalling first, matching in-app updates. If a newer version is installed, the button is disabled and the user must uninstall first.

Passive mode (in-app updates) shows only the Progress page, and silent mode (`/S`) shows no UI. The installer preserves the `/P`, `/UPDATE`, `/R`, `/ARGS`, and `/S` flags.

### Install Location Permissions

Before writing, the installer checks permissions on the target directory and its ancestors (including Program Files subdirectories) via `argus_service::folder`. Newly created folders and missing parent folders are owned by Administrators with a non-inheriting DACL (writable only by SYSTEM/Administrators, read/execute for Users and application packages). Folders containing only an older `argus.exe` and `uninstall.exe` are moved aside and recreated, or hardened in place with junction-safe deletion.

Volumes other than local fixed NTFS drives, directories with uncontrolled ancestor ownership or permissions, or directories already containing other files with unsafe permissions cannot be hardened automatically: fresh installs prompt with the reason and an option to change location, while upgrade, passive, and silent modes proceed and record the finding in [Installer Check Logs](#installer-check-logs) without altering ancestor permissions.

### Overwriting the Binary and File Locks

After extracting the new binary, the installer runs it in internal mode to exit existing instances in the target directory verified by path and creation time; when folder permissions need no resetting, it writes `argus.exe.partial` first and replaces atomically, preserving the existing binary on failure or cancellation. If locked by another process (such as an antivirus scan), it retries for up to 1 second before prompting with locking processes and the error code to retry or cancel (exiting non-zero in silent mode).

### Installer Check Logs

Installer check logs are written to `%TEMP%\Argus-installer-<random-id>.log` (path shown in the prompt), recording target path, failing API, error codes, locking process paths, and retry outcomes while omitting command lines and window titles; during cross-account elevation, read-only access on the file is granted to the original signed-in desktop account.

## Publishing to WinGet

`scripts/lib/packages.mjs` and `scripts/packages.mjs` generate WinGet 1.28.0 multi-file manifests (`PackageIdentifier` `Ray-lea.Argus`, default locale `en-US` plus `zh-CN` locale manifest and bilingual release notes, covering both x64 and ARM64 NSIS installers). Website builds reuse the same generator; see [Website and Release Mirror](website.md#email-and-package-manifests).

On some runners, WinGet simultaneously emits schema URL format warnings on all four manifest files. Only when the exit code is `0x8A150028` and output contains solely the validation-succeeded notice plus those four known warnings, the script verifies each manifest's header schema URL, manifest type, and manifest version—passing only if all three match across every file. Any other warning or error still aborts submission.

Local generation and validation commands:

```powershell
node scripts/packages.mjs generate <version> --from-github --out target/packages/v<version>
node scripts/packages.mjs validate target/packages/v<version>/manifests/r/Ray-lea/Argus/<version>
```

Automated submission requires the following one-time setup and repository configuration:

1. Sign the Microsoft CLA once using a dedicated bot account that holds only a fork of `microsoft/winget-pkgs` and has no write access to `Ray-lea/Argus`.
2. Create a Classic PAT for that bot account with `public_repo` scope (plus `workflow` when syncing upstream workflow changes) and store it as the repository Secret `WINGET_GITHUB_TOKEN`.
3. Optionally set the repository variable `ARGUS_WINGET_FORK_OWNER` (defaults to the token owner's login) and set `ARGUS_WINGET_PUBLISH` to `true`.
4. Once enabled, disable third-party automated submission tasks (such as `Tasks/Ray-lea.Argus` in `SpecterShell/Dumplings`) to avoid duplicate pull requests for the same release.

## Publishing to Scoop

Scoop distributes the dual-architecture portable single-file executables (`Argus_<version>_x64.exe` and `Argus_<version>_arm64.exe`) primarily through the official community bucket `ScoopInstaller/Extras`. Following Scoop community conventions, repository workflows do not open version-bump-only pull requests against `ScoopInstaller/Extras`; instead, the manifest's `checkver` and `autoupdate` fields (pointing to GitHub Releases and `SHA256SUMS.txt`) allow upstream Excavator to update automatically on schedule.

`scripts/packages.mjs generate` also produces the reference manifest `scoop/argus.json` conforming to `ScoopInstaller/Extras` conventions (4-space indentation, standard field ordering, SPDX license, and permission `notes`). `scripts/tests/packages.test.mjs` verifies release asset naming and `SHA256SUMS.txt` formatting so changes never break upstream auto-updates.
