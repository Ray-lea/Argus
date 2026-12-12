import assert from "node:assert/strict";
import { test } from "node:test";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, statSync, utimesSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { profilePath, seedEntries, seedPackages, seedProfile } from "../lib/worktree.mjs";

test("a worktree is seeded with compiled dependencies only", () => {
  const current = ["argus.exe", "argus.pdb", "build", "examples", "incremental", ".cargo-lock"];
  assert.deepEqual(seedEntries("target/quick", () => current), ["build"]);
  const older = ["deps", ".fingerprint", "build", "incremental", "argus.exe", "argus.d"];
  assert.deepEqual(seedEntries("target/release", () => older), [".fingerprint", "build", "deps"]);
  assert.deepEqual(seedEntries("target/empty", () => []), []);
});

test("seeding follows the destination lockfile and preserves times on independent copies", () => {
  const root = mkdtempSync(join(tmpdir(), "argus-seed-"));
  const tree = join(root, "checkout");
  const lock = ['name = "external-lib"\nsource = "registry+demo"', 'name = "another"\nsource = "git+demo"', 'name = "patched"\nsource = "registry+demo"', 'name = "patched"', 'name = "local"']
    .map((value) => `[[package]]\n${value}\n`).join("\n").replaceAll("\n", "\r\n");
  const write = (path, data) => {
    mkdirSync(dirname(path), { recursive: true });
    writeFileSync(path, data);
    utimesSync(path, 1600000000, 1600000000);
  };
  const hash = "0123456789abcdef";
  const kept = ["CACHEDIR.TAG", "debug/build/external-lib/hash/out/data", `debug/deps/libexternal_lib-${hash}.rlib`, `debug/.fingerprint/another-${hash}/data`, `debug/build/another-${hash}/data`];
  const skipped = ["debug/build/local/hash/out/data", "debug/build/patched/hash/out/data", "debug/build/dropped/hash/out/data", "debug/argus.exe", "debug/incremental/old/data", `debug/deps/local-${hash}.exe`];
  try {
    write(join(tree, "Cargo.lock"), lock);
    for (const path of [...kept, ...skipped]) write(join(root, "target", path), path);
    assert.deepEqual([...seedPackages(lock)], ["external-lib", "another"]);
    assert.equal(seedProfile(root, tree, "debug"), 4);
    for (const path of kept) {
      const dest = join(tree, "target", path);
      assert.equal(readFileSync(dest, "utf8"), path);
      assert.equal(statSync(dest).mtimeMs, 1600000000000);
      writeFileSync(dest, "independent");
      assert.equal(readFileSync(join(root, "target", path), "utf8"), path);
    }
    for (const path of skipped) assert(!existsSync(join(tree, "target", path)), path);
    for (const p of ["", "..", "../outside", "debug/../../outside", "/absolute", "C:\\root"]) assert.throws(() => profilePath(root, p));
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});
