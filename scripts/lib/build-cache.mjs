import { spawn, spawnSync } from "node:child_process";
import { lstatSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { t } from "./console-language.mjs";

export const root = resolve(import.meta.dirname, "../..");
export const budgets = { debug: 40, check: 48, quick: 12, release: 16 };
const day = 24 * 60 * 60 * 1000;

export function options(argv, env = process.env) {
  const args = [...argv];
  let apply = false;
  let profile;
  while (args.length) {
    const arg = args.shift();
    if (arg === "--apply" && !apply) apply = true;
    else if (arg === "--profile" && !profile && Object.hasOwn(budgets, args[0])) profile = args.shift();
    else throw new Error("node scripts/build-cache.mjs [--profile debug|check|quick|release] [--apply]");
  }
  const profiles = (profile ? [profile] : Object.keys(budgets)).map((name) => {
    const key = `ARGUS_CACHE_${name.toUpperCase()}_GIB`;
    const gib = Number(env[key] ?? budgets[name]);
    if (!Number.isSafeInteger(gib) || gib < 1 || gib > 8192) throw new Error(t(`${key} 须为 1 到 8192 的整数。`, `${key} must be an integer from 1 to 8192.`));
    return { name, bytes: gib * 1024 ** 3 };
  });
  return { apply, profiles };
}

// Compile the lock-aware worker outside Cargo. This must never build into
// the same directories as the caches we inspect, or depend on a warm target.
export function withWorker(test, run) {
  const dir = mkdtempSync(join(tmpdir(), "argus-build-cache-"));
  try {
    const worker = join(dir, process.platform === "win32" ? "cache.exe" : "cache");
    const result = spawnSync("rustc", ["--edition=2024", ...(test ? ["--test"] : []), "--crate-name", "argus_build_cache", "tools/build-cache/main.rs", "-o", worker], {
      cwd: root, encoding: "utf8", windowsHide: true,
    });
    if (result.error || result.status !== 0) throw result.error ?? new Error(result.stderr);
    return run(worker);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}

export function automaticAllowed(env) {
  return !env.CI && env.ARGUS_CACHE_AUTO !== "0" && !env.CARGO_TARGET_DIR && !env.CARGO_BUILD_BUILD_DIR && !env.CARGO_BUILD_TARGET_DIR;
}

// An exclusive, expiring stamp coalesces simultaneous verification jobs.
export function claimSweep(target, now = Date.now()) {
  if (!lstatSync(target, { throwIfNoEntry: false })?.isDirectory()) return false;
  const date = Math.floor(now / day);
  const path = join(target, `.argus-cache-check-${date}`);
  try {
    writeFileSync(path, "", { flag: "wx" });
    rmSync(join(target, `.argus-cache-check-${date - 1}`), { force: true });
    return true;
  } catch (error) {
    if (error.code === "EEXIST") return false;
    throw error;
  }
}

/** Maintenance never runs on the application startup path or inside CI. */
export function scheduleSweep() {
  if (!automaticAllowed(process.env)) return;
  try {
    if (!claimSweep(join(root, "target"))) return;
    const child = spawn(process.execPath, [join(root, "scripts/build-cache.mjs"), "--auto"], {
      cwd: root, detached: true, windowsHide: true, stdio: "ignore",
    });
    child.on("error", () => {});
    child.unref();
  } catch {
    // An unwritable or busy cache must not fail a successful build.
  }
}
