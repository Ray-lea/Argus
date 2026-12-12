// What a new worktree takes over from the main checkout's Cargo output.
import { cpSync, existsSync, lstatSync, mkdirSync, readFileSync, readdirSync } from "node:fs";
import { join, resolve } from "node:path";
import assert from "node:assert/strict";
import { t } from "./console-language.mjs";

// Where Cargo keeps compiled crates and their freshness records: `build`
// alone in the layout of current Cargo (one folder per package and hash, with
// its fingerprint beside its output), `deps` and `.fingerprint` as well in the
// older one. The rest is left behind: `incremental` belongs to the
// workspace's own crates, which are compiled again under the worktree's path
// anyway, and the executables are what the worktree is there to build.
const SEEDED = new Set([".fingerprint", "build", "deps"]);

/** The entries of a profile folder (`target/<profile>`) worth copying into a new worktree. */
export function seedEntries(profileDirectory, list = readdirSync) {
  return list(profileDirectory).filter((entry) => SEEDED.has(entry)).sort();
}

// Use the destination revision's lockfile. Path packages (including crates.io
// patches) have no source. A package present as both kinds is left to Cargo.
export function seedPackages(lock) {
  const external = new Set();
  const local = new Set();
  for (const block of lock.split(/^\[\[package\]\]\s*$/m).slice(1)) {
    const name = /^name = "([\w-]+)"/m.exec(block)?.[1];
    if (name) (/^source = "(?:registry|git)\+/m.test(block) ? external : local).add(name);
  }
  for (const name of local) external.delete(name);
  return external;
}

export function profilePath(root, profile) {
  assert(profile && profile.split(/[\\/]/).every((p) => /^[\w-]+$/.test(p)), t("预复制配置名称无效。", "Invalid seed profile."));
  const path = resolve(root, "target", profile);
  assert(existsSync(path) && lstatSync(path).isDirectory(), t(`主工作区缺少 target/${profile}。`, `--seed ${profile}: no target/${profile}`));
  return path;
}

export function seedProfile(root, checkout, profile) {
  const from = profilePath(root, profile);
  const to = resolve(checkout, "target", profile);
  const lock = join(checkout, "Cargo.lock");
  if (!existsSync(lock)) return 0;
  const packages = seedPackages(readFileSync(lock, "utf8"));
  const libraries = new Set([...packages].map((name) => name.replaceAll("-", "_")));
  let copied = 0;
  for (const entry of seedEntries(from)) {
    const source = join(from, entry);
    if (!lstatSync(source).isDirectory()) continue;
    for (const item of readdirSync(source, { withFileTypes: true })) {
      const name = item.name;
      // Cargo 1.100 groups units by package. Older layouts use the
      // package name or library name followed by a 16-digit unit hash.
      const hash = /^([\w-]+)-[a-f0-9]{16}(?:\..*)?$/.exec(name)?.[1];
      if (entry === "deps") {
        if (!hash || !item.isFile() || !(libraries.has(hash) || libraries.has(hash.replace(/^lib/, "")))) continue;
      } else if (!item.isDirectory() || !(packages.has(name) || packages.has(hash))) continue;
      // Independent copies: rustc may overwrite a file in either checkout.
      cpSync(join(source, name), join(to, entry, name), { recursive: true, preserveTimestamps: true });
      copied++;
    }
  }
  // Cargo only writes the standard marker when creating the target itself.
  const parts = profile.split(/[\\/]/);
  for (let n = 0; n < parts.length; n++) {
    const parent = join("target", ...parts.slice(0, n));
    const marker = join(root, parent, "CACHEDIR.TAG");
    const dest = join(checkout, parent);
    if (existsSync(marker) && !existsSync(join(dest, "CACHEDIR.TAG"))) {
      mkdirSync(dest, { recursive: true });
      cpSync(marker, join(dest, "CACHEDIR.TAG"));
    }
  }
  return copied;
}
