import assert from "node:assert/strict";
import { test } from "node:test";
import { readFileSync, readdirSync } from "node:fs";
import { join } from "node:path";
import { PORTABLE_PACKAGES, RUST_PACKAGE_PATHS, STEP_RULES, changedPaths, dependentsOf, plan, stepFilesFor } from "../lib/verify.mjs";

const root = join(import.meta.dirname, "..", "..");
const stepFiles = readdirSync(join(root, "tools/window-probe/steps"))
  .filter((f) => f.endsWith(".json") && f !== "known-failures.json")
  .map((f) => f.replace(/\.json$/, ""));
const names = (result) => result.checks.map((check) => check.name);
const find = (result, name) => result.checks.find((check) => check.name === name);

test("every step file is called for by some source, and every rule names real step files", () => {
  const named = new Set(STEP_RULES.flatMap(([, list]) => list));
  for (const name of named) assert(stepFiles.includes(name), `a rule names ${name}, which is not a step file`);
  for (const name of stepFiles) assert(named.has(name), `no rule in scripts/lib/verify.mjs runs ${name}.json: add it to the sources it checks`);
});

test("the package folders are the workspace's members", () => {
  const manifest = readFileSync(join(root, "Cargo.toml"), "utf8");
  const members = JSON.parse(/^members\s*=\s*(\[[^\]]*\])/m.exec(manifest)[1]);
  assert.deepEqual(Object.keys(RUST_PACKAGE_PATHS).sort(), [...members].sort());
  for (const [folder, name] of Object.entries(RUST_PACKAGE_PATHS)) {
    const own = readFileSync(join(root, folder, "Cargo.toml"), "utf8");
    assert.equal(/^name\s*=\s*"([^"]+)"/m.exec(own)[1], name, `${folder}/Cargo.toml`);
  }
});

test("locale texts are linted, checked for translations, and seen on every page", () => {
  const result = plan(["locales/zh-CN/app.json"]);
  assert.deepEqual(names(result), ["biome", "translations", "development build", "step files"]);
  assert.deepEqual(find(result, "step files").args, ["scripts/ui-steps.mjs", "localization"]);
  assert.deepEqual(names(plan(["locales/zh-CN/app.json"], { ui: false })), ["biome", "translations"]);
  assert.deepEqual(names(plan(["resources/terminology.json"], { ui: false })), ["biome", "translations"]);
  assert.deepEqual(names(plan(["website/src/locales/de.json"], { ui: false })), ["translations", "website"]);
});

test("a script or scenario gets a syntax check and the script tests", () => {
  const result = plan(["scripts/lib/ui-shots.mjs"]);
  assert.deepEqual(names(result), ["syntax scripts/lib/ui-shots.mjs", "script tests"]);
  assert.deepEqual(find(result, "syntax scripts/lib/ui-shots.mjs").args, ["--check", "scripts/lib/ui-shots.mjs"]);
  const scenarioGen = plan(["tools/window-probe/scenarios/chart-memory.mjs"]);
  assert.deepEqual(names(scenarioGen), ["syntax tools/window-probe/scenarios/chart-memory.mjs", "script tests"]);
  assert.deepEqual(names(plan(["tools/window-probe/scenarios/high-speed-scroll.json"])), ["script tests"]);
  assert.deepEqual(names(plan(["scripts/lib/ui-audit.mjs"])), ["syntax scripts/lib/ui-audit.mjs", "script tests"]);
  assert.deepEqual(names(plan(["tools/window-probe/audit-allow.json"])), ["script tests"]);
  assert.deepEqual(names(plan(["tools/build-cache/scan.rs"])), ["script tests"]);
});

test("a Rust change formats and tests its package and lints what depends on it", () => {
  const dependents = { "argus-core": ["argus", "argus-app", "argus-service"] };
  const result = plan(["crates/argus-core/src/util.rs"], { dependents });
  assert.deepEqual(names(result), ["module cycles", "rustfmt", "clippy", "portable clippy", "rust tests"]);
  assert.deepEqual(find(result, "rustfmt").args, ["fmt", "--check", "-p", "argus-core"]);
  const clippy = find(result, "clippy").args;
  for (const p of ["argus-core", "argus", "argus-app", "argus-service"]) assert(clippy.includes(p), p);
  const tests = find(result, "rust tests");
  assert.deepEqual(tests.args.slice(0, 4), ["test", "--locked", "-p", "argus-core"]);
  assert.equal(tests.env.ARGUS_LOCALE, "en-US", "as on CI's English Windows");
});

test("a change to a package held to compile off Windows lints all of them for a macOS target", () => {
  const args = ["clippy", "--locked", "--target", "aarch64-apple-darwin", ...PORTABLE_PACKAGES.flatMap((p) => ["-p", p])];
  for (const file of ["crates/argus-core/src/units.rs", "crates/argus-view-logic/src/model.rs", "crates/argus-app/src/commands.rs", "crates/argus-app/Cargo.toml"]) {
    const check = find(plan([file], { ui: false }), "portable clippy");
    assert.deepEqual(check.args.slice(0, args.length), args, file);
    assert.deepEqual(check.args.slice(-2), ["-D", "warnings"], file);
    assert.deepEqual(check.why, [file]);
  }
  // The host, the service and the tools are Windows code throughout.
  for (const file of ["src-gpui/src/shell.rs", "crates/argus-service/src/pipe.rs", "tools/window-probe/src/main.rs"])
    assert(!names(plan([file], { ui: false })).includes("portable clippy"), file);
  // `pnpm check:portable` and the workflow's step lint the same packages for the same target.
  const script = JSON.parse(readFileSync(join(root, "package.json"), "utf8")).scripts["check:portable"];
  const workflow = readFileSync(join(root, ".github/workflows/check.yml"), "utf8");
  const step = /^ +run: (cargo clippy --target aarch64-apple-darwin .*)$/m.exec(workflow)?.[1];
  assert(step, "check.yml has no step for the macOS target");
  for (const command of [script, step])
    for (const part of ["--target aarch64-apple-darwin", "-- -D warnings", ...PORTABLE_PACKAGES.map((p) => `-p ${p}`)]) assert(command.includes(part), `${part}: ${command}`);
  assert.match(workflow, /--target aarch64-pc-windows-msvc,aarch64-apple-darwin/, "the runner installs the target");
});

test("a source file of a crate held to the cycle baseline runs the cycle check first", () => {
  for (const file of ["crates/argus-service/src/pipe.rs", "src-gpui/src/shell.rs", "crates/argus-view-logic/src/model.rs"]) {
    const result = plan([file], { ui: false });
    assert.equal(names(result)[0], "module cycles", file);
    assert.deepEqual(find(result, "module cycles").args, ["scripts/module-cycles.mjs"]);
  }
  for (const file of ["tools/window-probe/src/main.rs", "vendor/gpui/src/window.rs", "crates/argus-core/examples/dump.rs", "Cargo.lock"])
    assert(!names(plan([file], { ui: false })).includes("module cycles"), file);
  // The baseline and the script are checked by the script tests, which hold the repository to it.
  assert.deepEqual(names(plan(["scripts/module-cycles.json"])), ["script tests"]);
  assert.deepEqual(names(plan(["deny.toml"])), ["script tests"]);
  assert.deepEqual(names(plan(["scripts/smu-upstream.json"])), ["script tests"]);
  assert.deepEqual(names(plan(["scripts/drivedb-upstream.json"])), ["script tests"]);
  assert.deepEqual(names(plan(["scripts/module-cycles.mjs"])), ["syntax scripts/module-cycles.mjs", "script tests"]);
});

test("vendored GPUI is checked through Argus and the step files that cover it", () => {
  const result = plan(["vendor/gpui/src/window.rs", "vendor/gpui_platform_windows/src/window.rs", "vendor/gpui_renderer_d3d11/src/directx_renderer.rs"]);
  assert(!names(result).includes("rustfmt"), "vendored code keeps upstream's formatting");
  assert(find(result, "clippy").args.includes("argus"));
  assert(find(result, "rust tests").args.includes("argus"));
  assert(find(result, "gpui_platform_windows tests"));
  assert(find(result, "gpui_renderer_d3d11 tests"));
  assert(find(result, "step files").args.includes("table-rows"));
});

test("changes to cross-page navigation check both settings links", () => {
  for (const path of ["frontend.rs", "frontend/backend.rs", "frontend/pages.rs", "frontend/pages/section_rail.rs", "frontend/pages/settings/cards.rs", "frontend/pages/settings/mod.rs"]) {
    const steps = stepFilesFor(`src-gpui/src/${path}`);
    assert.ok(steps.includes("history-setting-links") && steps.includes("leak-alerts"), path);
  }
});

test("a frontend file runs its step files; one no rule names runs localization", () => {
  assert.deepEqual(stepFilesFor("src-gpui/src/frontend/star.rs"), ["star-reminder"]);
  assert.deepEqual(stepFilesFor("src-gpui/src/frontend/something_new.rs"), ["localization"]);
  // Every file of a page split into a folder runs that page's step files.
  assert.deepEqual(stepFilesFor("src-gpui/src/frontend/pages/settings/hotkey.rs"), ["section-rail", "setting-folds", "service-damaged", "hardware-acceleration", "history-settings"]);
  assert.deepEqual(stepFilesFor("src-gpui/src/frontend/welcome/update_reader.rs"), ["update-reader", "about-update-check"]);
  // Its notes under a failed step link to the guide as the settings cards do.
  assert.deepEqual(stepFilesFor("src-gpui/src/frontend/welcome/onboarding.rs"), ["error-help", "portable-notice", "onboarding-steps"]);
  // The onboarding's steps and texts run the walk through every step.
  assert.deepEqual(stepFilesFor("resources/desktop.json"), ["onboarding-steps"]);
  assert.deepEqual(stepFilesFor("src-gpui/src/frontend/dialogs/frame.rs"), ["localization", "toast-over-dialog"]);
  assert.deepEqual(stepFilesFor("src-gpui/src/frontend/dialogs/toasts.rs"), ["localization", "toast-over-dialog", "restore-notice"]);
  assert.deepEqual(stepFilesFor("src-gpui/src/frontend/charts/sprites.rs"), ["performance-menus", "cpu-cores", "gpu-low-power", "desk-live"]);
  assert.deepEqual(stepFilesFor("src-gpui/src/frontend/pages/performance/cpu.rs"), ["performance-menus", "cpu-cores", "cpu-numa", "device-order", "device-drag-scroll", "gpu-low-power"]);
  for (const file of ["pages/performance/app_card", "pages/performance/rail_view", "tray/detail"]) {
    assert(stepFilesFor(`src-gpui/src/frontend/${file}.rs`).includes("device-apps"));
  }
  assert(stepFilesFor("crates/argus-view-logic/src/reading_card.rs").includes("device-apps"));
  assert(stepFilesFor("src-gpui/src/frontend/pages/performance/app_card.rs").includes("touch-input"));
  assert.deepEqual(stepFilesFor("src-gpui/src/frontend/state.rs"), ["localization", "status-rate", "nav-icons", "window-picker"]);
  assert.deepEqual(stepFilesFor("src-gpui/src/frontend/layout/status.rs"), ["status-rate"]);
  assert.deepEqual(stepFilesFor("crates/argus-view-logic/src/status.rs"), ["status-rate"]);
  assert.deepEqual(stepFilesFor("src-gpui/src/frontend/command_backend.rs"), ["localization", "process-order-held", "nav-icons"]);
  assert.deepEqual(stepFilesFor("src-gpui/src/frontend/flip.rs"), ["device-order", "device-drag-scroll", "monitor-order", "column-drag"]);
  assert.deepEqual(stepFilesFor("src-gpui/src/frontend/test_control/memory.rs"), ["localization"]);
  assert.deepEqual(stepFilesFor("src-gpui/src/shell.rs"), ["tray-flyouts", "tray-reopen", "tray-page", "tray-icon"]);
  assert.deepEqual(stepFilesFor("src-gpui/src/shell/foreground.rs"), ["tray-flyouts", "tray-reopen", "tray-page", "tray-icon"]);
  assert(stepFilesFor("src-gpui/src/shell/gdi_icon.rs").includes("tray-icon"));
  assert(stepFilesFor("src-gpui/src/shell/gdi_icon.rs").includes("monitor-metrics"));
  assert.deepEqual(stepFilesFor("src-gpui/src/frontend/tray.rs"), ["npu", "tray-flyouts", "tray-reopen", "tray-page", "tray-icon", "tray-card-hints", "taskbar-overflow", "taskbar-detail", "desk-detail"]);
  // The desktop monitor's hover, beside the files it shares with the rest of the monitor.
  assert.deepEqual(stepFilesFor("src-gpui/src/shell/desk/hover.rs"), ["desk-detail"]);
  assert(stepFilesFor("src-gpui/src/shell/desk.rs").includes("desk-looks"));
  assert(stepFilesFor("src-gpui/src/shell/desk.rs").includes("desk-detail"));
  assert(stepFilesFor("src-gpui/src/frontend/monitors/desk/tiles.rs").includes("desk-detail"));
  assert(stepFilesFor("crates/argus-view-logic/src/desk_blocks.rs").includes("desk-tiles"));
  assert.deepEqual(stepFilesFor("src-gpui/src/frontend/monitor_editor/look.rs"), ["monitor-editor", "monitor-spacing", "desk-looks", "desk-color-upgrade", "desk-tiles-settings"]);
  assert.deepEqual(stepFilesFor("src-gpui/src/frontend/monitor_editor/card.rs"), ["monitor-stage", "monitor-groups"]);
  assert.deepEqual(stepFilesFor("src-gpui/src/frontend/monitor_editor/looks.rs"), ["monitor-looks", "desk-tiles-settings", "monitor-spacing"]);
  assert.deepEqual(stepFilesFor("src-gpui/src/frontend/monitor_editor/board.rs"), ["monitor-groups", "monitor-order", "monitor-stage"]);
  assert.deepEqual(stepFilesFor("crates/argus-core/src/monitors/groups.rs"), ["monitor-groups", "monitor-order", "monitor-stage"]);
  assert(stepFilesFor("src-gpui/src/shell/taskbar/parts.rs").includes("taskbar-overflow"));
  assert(stepFilesFor("src-gpui/src/shell/taskbar/input.rs").includes("taskbar-detail"));
  assert(stepFilesFor("src-gpui/src/shell/taskbar/flags.rs").includes("monitors"));
  // What the taskbar monitor and the tray icon both draw with.
  assert(stepFilesFor("src-gpui/src/shell/pixels.rs").includes("taskbar-format"));
  assert(stepFilesFor("src-gpui/src/shell/pixels.rs").includes("tray-icon"));
  assert.deepEqual(stepFilesFor("src-gpui/src/shell/taskbar/geometry.rs"), stepFilesFor("src-gpui/src/shell/taskbar.rs"));
  assert(stepFilesFor("src-gpui/src/shell/taskbar_draw/masks.rs").includes("taskbar-format"));
  assert.deepEqual(stepFilesFor("src-gpui/src/frontend/monitor_editor/color_picker.rs"), ["monitors", "monitor-looks", "desk-looks", "taskbar-font"]);
  assert.deepEqual(stepFilesFor("src-gpui/src/frontend/sensor_hint.rs"), ["cpu-cores", "sensor-metrics", "taskbar-detail", "taskbar-format"]);
  assert.deepEqual(stepFilesFor("crates/argus-view-logic/src/sensor_gap.rs"), ["cpu-cores", "sensor-metrics", "taskbar-detail", "taskbar-format"]);
  assert.deepEqual(stepFilesFor("src-gpui/src/errors.rs"), ["service-damaged", "criticality-unknown", "file-lock-layout", "error-help"]);
  assert.deepEqual(stepFilesFor("src-gpui/src/disk_reads.rs"), ["disk-details-held"]);
  assert.deepEqual(stepFilesFor("crates/argus-app/src/read_marker.rs"), ["disk-details-held"]);
  // The byte unit setting is a card of the data section.
  assert.deepEqual(stepFilesFor("src-gpui/src/frontend/pages/settings/data.rs"), ["section-rail", "setting-folds", "service-damaged", "hardware-acceleration", "history-settings", "byte-units"]);
  assert.deepEqual(stepFilesFor("tools/window-probe/steps/header-menu.json"), ["header-menu"]);
  assert.deepEqual(stepFilesFor("tools/window-probe/steps/known-failures.json"), []);
  assert.deepEqual(stepFilesFor("crates/argus-core/src/util.rs"), []);
});

test("the interface's logic outside GPUI runs the step files of the module that re-exports it", () => {
  for (const [moved, old] of [
    ["crates/argus-view-logic/src/columns.rs", "src-gpui/src/frontend/columns.rs"],
    ["crates/argus-view-logic/src/collation.rs", "src-gpui/src/frontend/collation.rs"],
    ["crates/argus-view-logic/src/gpu_usage.rs", "src-gpui/src/frontend/gpu_usage.rs"],
    ["crates/argus-view-logic/src/rate_scale.rs", "src-gpui/src/frontend/charts/rate.rs"],
    ["crates/argus-view-logic/src/visibility.rs", "src-gpui/src/frontend/visibility.rs"],
    ["crates/argus-view-logic/src/history_series.rs", "src-gpui/src/frontend/pages/history/series.rs"],
    ["crates/argus-view-logic/src/taskbar_layout.rs", "src-gpui/src/shell/taskbar_draw.rs"],
    ["crates/argus-view-logic/src/model.rs", "src-gpui/src/frontend/model.rs"],
    ["crates/argus-view-logic/src/prefs.rs", "src-gpui/src/frontend/prefs.rs"],
    ["crates/argus-view-logic/src/catalog.rs", "src-gpui/src/catalog.rs"],
    ["crates/argus-view-logic/src/regional.rs", "src-gpui/src/regional.rs"],
    ["crates/argus-view-logic/src/update_notice.rs", "src-gpui/src/frontend/release_notes.rs"],
    ["crates/argus-view-logic/src/monitor_projection.rs", "src-gpui/src/frontend/monitors.rs"],
    ["crates/argus-view-logic/src/units.rs", "src-gpui/src/frontend/units.rs"],
  ])
    assert.deepEqual(stepFilesFor(moved), stepFilesFor(old), moved);
  assert.deepEqual(stepFilesFor("crates/argus-view-logic/src/model/core_grid.rs"), ["cpu-cores"]);
  for (const file of ["cores.rs", "cores/reading.rs"])
    assert.deepEqual(stepFilesFor(`crates/argus-view-logic/src/${file}`), ["process-cores", "process-priority", "process-cores-column"]);
  assert.deepEqual(stepFilesFor("crates/argus-view-logic/src/held_order.rs"), ["history-order-held"]);
  assert.deepEqual(stepFilesFor("crates/argus-view-logic/src/model/process_tree.rs"), ["process-tree"]);
  assert.deepEqual(stepFilesFor("crates/argus-view-logic/src/model/user_groups.rs"), ["process-users"]);
  assert.deepEqual(stepFilesFor("crates/argus-view-logic/src/model/type_grouping.rs"), ["process-type-groups"]);
  assert.deepEqual(stepFilesFor("src-gpui/src/frontend/process_types.rs"), ["process-type-groups"]);
  assert.deepEqual(
    stepFilesFor("crates/argus-view-logic/src/model/process_rows.rs"),
    ["process-groups", "process-facts", "process-counters", "power-columns", "process-window-rows", "process-search-command-line", "process-type-groups", "process-app-marker", "structured-search"],
  );
  assert.deepEqual(stepFilesFor("crates/argus-view-logic/src/model.rs"), ["localization", "process-app-marker"]);
  assert.deepEqual(stepFilesFor("crates/argus-view-logic/src/model/sensor_layout.rs"), ["performance-menus", "cpu-cores", "cpu-sensors"]);
  assert.deepEqual(stepFilesFor("crates/argus-view-logic/src/model/timeline.rs"), ["performance-menus", "desk-live"]);
  assert.deepEqual(stepFilesFor("crates/argus-view-logic/src/future_logic.rs"), ["localization"]);
  assert.deepEqual(stepFilesFor("crates/argus-gpui/src/lib.rs"), ["localization", "table-rows"]);
  assert.deepEqual(
    stepFilesFor("crates/argus-view-logic/src/disk_health_sheet.rs"),
    ["disk-details-layout", "disk-details-held", "disk-counters-unavailable"],
  );
});

test("a helper that several build scripts share, the linker and the compiler check the whole workspace", () => {
  for (const file of ["build-support/packed-text.rs", ".cargo/config.toml", ".rust-version"]) {
    const checks = plan([file]).checks;
    assert.deepEqual(checks.map((check) => check.name), ["rustfmt", "clippy", "portable clippy", "rust tests"], file);
    assert.ok(checks.find((check) => check.name === "rust tests").args.includes("--workspace"), file);
  }
});

test("the lock file checks the whole workspace and the notices", () => {
  const result = plan(["Cargo.lock"]);
  assert.deepEqual(names(result), ["feature sharing", "rustfmt", "clippy", "portable clippy", "rust tests", "third-party notices"]);
  assert(names(plan(["tools/window-probe/Cargo.toml"])).includes("feature sharing"));
  assert(find(result, "clippy").args.includes("--workspace"));
  assert(names(plan(["resources/tray/runner/manifest.json"])).includes("third-party notices"));
});

test("changed documents get the docs lint for those files; AGENTS.md, the changelog and workflows only a look", () => {
  const result = plan(["docs/development/gpui.md", "AGENTS.md", "changelog/zh-CN.md", "README.md"]);
  assert.deepEqual(names(result), ["docs lint"]);
  assert.deepEqual(find(result, "docs lint").args, ["docs:lint", "docs/development/gpui.md", "README.md"]);
  assert.match(result.notes.join("\n"), /documents/);
  const agents = plan(["AGENTS.md", "crates/argus-core/AGENTS.md"]);
  assert.deepEqual(agents.checks, []);
  assert.match(agents.notes.join("\n"), /documents/);
  const workflow = plan([".github/workflows/nightly.yml"]);
  assert.deepEqual(names(workflow), ["script tests"]);
  assert.match(workflow.notes.join("\n"), /workflows/);
});

test("a change to the docs lint itself lints every document and runs the script tests", () => {
  const result = plan(["scripts/lib/docs-lint/rules/lead.mjs", "docs/guide/settings.md"]);
  assert.deepEqual(names(result), ["docs lint", "syntax scripts/lib/docs-lint/rules/lead.mjs", "script tests"]);
  assert.deepEqual(find(result, "docs lint").args, ["docs:lint"]);
  for (const config of [".markdownlint-cli2.jsonc", ".autocorrectrc", ".autocorrectignore"]) {
    const own = plan([config]);
    assert.deepEqual(names(own), ["docs lint", "script tests"], config);
    assert.deepEqual(find(own, "docs lint").args, ["docs:lint"], config);
  }
});

test("changed paths come from git status, renamed files by their new name", () => {
  const porcelain = [" M scripts/a.mjs", "?? scripts/new.mjs", "R  docs/new.md", "docs/old.md", "A  src-gpui/src/x.rs", ""].join("\0");
  assert.deepEqual(changedPaths(porcelain), ["scripts/a.mjs", "scripts/new.mjs", "docs/new.md", "src-gpui/src/x.rs"]);
});

test("dependents reach through more than one package", () => {
  const metadata = {
    packages: [
      { name: "core", dependencies: [{ name: "serde" }] },
      { name: "app", dependencies: [{ name: "core" }] },
      { name: "ui", dependencies: [{ name: "app" }, { name: "core" }] },
    ],
  };
  assert.deepEqual(dependentsOf(metadata), { core: ["app", "ui"], app: ["ui"] });
});
