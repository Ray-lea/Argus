import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { automaticAllowed, claimSweep, options, withWorker } from "../lib/build-cache.mjs";

test("the cache command defaults to preview and accepts only the four fixed locations", () => {
  assert.equal(options([], {}).apply, false);
  assert.deepEqual(options(["--apply", "--profile", "check"], { ARGUS_CACHE_CHECK_GIB: "5" }), { apply: true, profiles: [{ name: "check", bytes: 5 * 1024 ** 3 }] });
  for (const name of ["..", "native-dev", "worktrees", "debug/../../", "constructor"]) assert.throws(() => options(["--profile", name]));
  for (const value of ["0", "NaN", "2.5", "-1"]) assert.throws(() => options([], { ARGUS_CACHE_DEBUG_GIB: value }));
  assert.throws(() => options(["--purge"]));
});

test("automatic sweeps are local, optional and rate limited", () => {
  for (const env of [{ CI: "1" }, { ARGUS_CACHE_AUTO: "0" }, { CARGO_TARGET_DIR: "elsewhere" }, { CARGO_BUILD_BUILD_DIR: "elsewhere" }]) assert(!automaticAllowed(env));
  assert(automaticAllowed({}));
  const temp = mkdtempSync(join(tmpdir(), "argus-cache-stamp-"));
  try {
    assert(claimSweep(temp));
    assert(!claimSweep(temp));
    assert(claimSweep(temp, Date.now() + 25 * 3600000));
  } finally {
    rmSync(temp, { recursive: true, force: true });
  }
});

test("the native cache worker respects locks, budgets and protected paths", () => {
  withWorker(true, (exe) => {
    const run = spawnSync(exe, [], { encoding: "utf8", windowsHide: true });
    assert.equal(run.status, 0, run.error?.message ?? run.stdout + run.stderr);
  });
});
