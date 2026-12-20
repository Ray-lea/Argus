// Build the native host after its embedded task manager helpers.
//
//   node scripts/build.mjs [--arch x64|arm64] [--installer | --bundle-only] [--skip-helpers]
//   node scripts/build.mjs [--arch x64|arm64] --quick   target/[<triple>/]quick/argus.exe
//
// Pre-checks before any cargo invocation:
//   1. free disk space >= budget + safety margin
//   2. `cargo check --locked` passes (catches syntax/type errors fast, no codegen)
// Post-build: schedules a background cache sweep that keeps each profile within
// its budget (see scripts/lib/build-cache.mjs budgets).
import { spawnSync } from "node:child_process";
import { statSync } from "node:fs";
import { resolve } from "node:path";
import { automaticAllowed, budgets, scheduleSweep } from "./lib/build-cache.mjs";
import { t } from "./lib/console-language.mjs";
import { parseArchFlag, resolveWindowsTarget } from "./lib/windows-target.mjs";

const root = resolve(import.meta.dirname, "..");
const { arch: requestedArch, rest } = parseArchFlag(process.argv.slice(2));
const target = resolveWindowsTarget(requestedArch);
const args = new Set(rest);

const run = (program, argv, { checkEmpty = false } = {}) => {
  const result = spawnSync(program, argv, { cwd: root, stdio: "inherit", windowsHide: true });
  if (result.error) throw result.error;
  if (result.status !== 0) process.exit(result.status ?? 1);
};

const quick = args.has("--quick");
if (quick && (args.has("--installer") || args.has("--bundle-only")))
  throw new Error("a quick build is not packaged");

const profileName = quick ? "quick" : "release";
const budgetGiB = budgets[profileName];
const safetyGiB = 2; // keep this free after the build on top of the profile budget

// ---- Pre-check 1: disk space ----
// Node does not expose a portable `df`, so we stat a known file and trust the
// platform-specific Free value is a good enough signal. On Windows `statSync`
// returns size=0 for directories; instead look at an existing file we know.
function diskFreeGiB() {
  try {
    const cwdStat = statSync(root);
    // Windows drives expose .blksize/.blocks via stat on some builds but
    // Node 26+ has no portable .free. Use spawn one-liner.
    return diskFreeGiBWindows();
  } catch {
    return Infinity;
  }
}
function diskFreeGiBWindows() {
  try {
    const result = spawnSync("wmic", [
      "logicaldisk",
      `where DeviceID="${root.slice(0, 2)}"`,
      "get",
      "FreeSpace",
      "/value",
    ], { encoding: "utf8", windowsHide: true });
    if (result.status !== 0 || result.error) return Infinity;
    const m = result.stdout.match(/FreeSpace=(\d+)/);
    if (!m) return Infinity;
    return Number(m[1]) / 1024 ** 3;
  } catch {
    return Infinity;
  }
}

const freeGiB = diskFreeGiB();
const needGiB = budgetGiB + safetyGiB;
if (freeGiB < needGiB) {
  throw new Error(
    t(
      `磁盘剩余 ${freeGiB.toFixed(1)} GB 不足，需要 ${needGiB.toFixed(1)} GB（${profileName} 预算 ${budgetGiB} + 安全余量 ${safetyGiB}）。运行 \`node scripts/build-cache.mjs\` 预览可清理的缓存，或 --apply 立即清理。`,
      `Free disk ${freeGiB.toFixed(1)} GB is less than the required ${needGiB.toFixed(1)} GB (${profileName} budget ${budgetGiB} + ${safetyGiB} safety margin). Run \`node scripts/build-cache.mjs\` to preview candidates or --apply to reclaim space.`
    )
  );
}

// ---- Pre-check 2: cargo check before full build ----
// `cargo check --locked` runs the same type-checks as `cargo build` but skips
// codegen, so it is ~10× faster than a full rebuild. Any syntax/type error
// surfaces here first, avoiding a long release build that only fails at the end.
if (!args.has("--skip-helpers")) {
  console.log(t("[预检查] cargo check argus-service", "[pre-check] cargo check argus-service"));
  run("cargo", ["check", "--locked", ...(target.cross ? ["--target", target.rustTarget] : []), "-p", "argus-service"]);
}
console.log(t("[预检查] cargo check argus", "[pre-check] cargo check argus"));
run("cargo", ["check", "--locked", ...(target.cross ? ["--target", target.rustTarget] : []), "-p", "argus"]);

// ---- Build ----
const profile = quick ? ["--profile", "quick"] : ["--release"];
const targetArgs = target.cross ? ["--target", target.rustTarget] : [];
if (!args.has("--bundle-only")) {
  if (!args.has("--skip-helpers"))
    run("cargo", ["build", "--locked", ...targetArgs, ...profile, "-p", "argus-service", "--bins"]);
  run("cargo", ["build", "--locked", ...targetArgs, ...profile, "-p", "argus", "--bin", "argus"]);
}
if (args.has("--installer") || args.has("--bundle-only"))
  run(process.execPath, ["scripts/bundle.mjs", "--arch", target.arch]);

// ---- Post-build: schedule background cache sweep ----
// Only runs outside CI when no CARGO_TARGET_DIR override is in effect
// (see scripts/lib/build-cache.mjs automaticAllowed).
if (automaticAllowed(process.env)) {
  try {
    scheduleSweep();
    console.log(t(
      `[构建后] 已在后台调度缓存清理（预算 debug ${budgets.debug}GB / check ${budgets.check}GB / quick ${budgets.quick}GB / release ${budgets.release}GB）`,
      `[post-build] Background cache sweep scheduled (budgets debug ${budgets.debug}GB / check ${budgets.check}GB / quick ${budgets.quick}GB / release ${budgets.release}GB)`
    ));
  } catch (error) {
    // A busy or unwritable target must not fail a successful build.
    console.warn(t(
      "[构建后] 调度缓存清理失败（可忽略）",
      "[post-build] scheduleSweep failed (non-fatal)"
    ), error.message);
  }
}
